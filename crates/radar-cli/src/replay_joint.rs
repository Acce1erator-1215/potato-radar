//! 录像回放 by the joint models: a battle's log and its replay go through the live path's sessions once more, frame by
//! are the original model's, as logged. Nothing is written.
use crate::{capture::Capture, damage, feed::Plans, joint, opening};
use radar_core::{arena, battle, fetch::RawPlayer, game::Region, live, live::replay, ships::Catalog};
use serde_json::{json, Value};
use std::path::Path;

/// What the window is handed: a snapshot (`JointDisplay`) after each frame that changed it, by the frame's clock, its
/// curve only from where it differs from the snapshot before; the one after the battle, whole; and the swings along the
/// curve. None = the joint models have nothing to say of this battle. `tell` hears how much of the replay is through.
pub(crate) fn of_log(data: &Path, models: &Path, plans: Option<Plans>, log: &[u8], header: &Value, stream: &[u8], tell: impl Fn(f64)) -> Option<Value> {
    let mut lines = log.split(|b| *b == b'\n').filter(|l| !l.is_empty()).filter_map(|l| serde_json::from_slice::<Value>(l).ok());
    let mut head = lines.next()?;
    let arena = arena::parse_arena_bytes(&serde_json::to_vec(header).ok()?).ok()?;
    let region = Region::parse(head["battle"]["region"].as_str()?)?;
    let catalog = Catalog::load_for(Some(data.join("ships-extra.json")), arena.lesta());
    let mut capture = Capture::new(&arena, region, "live", None, false, &catalog, &Default::default());
    // a log from before the inputs were kept has nobody's record as of then
    capture.recall(&mut head)?;

    let defs = live::Defs::load_cached(&models.join("defs"), arena.client_version_from_xml.as_deref()?).ok()?;
    let mut follower = live::Follower::new(live::Decoder::new_shared(defs));
    follower.decoder.enable_research();
    let mut damage = damage::live::Live::new(arena.match_group.as_deref(), damage::live::strategy_from_env()).filter(|_| !arena.lesta());
    if damage.is_some() {
        follower.decoder.enable_ledger();
    }
    let start = arena.date_time.as_deref().and_then(|t| joint::parse_local_battle_time_utc(t, None));
    let mut runner = joint::JointRunner::new(joint::JointConfig::new(region, start, &capture.data["battle_meta"], &arena)).of(&arena);
    // the runner takes a view and reads nothing of it
    let view = battle::build(&arena, region, arena.vehicles.iter().map(|v| RawPlayer::new(&v.name)).collect(), &catalog, &Default::default());
    let seats: Option<radar_model_sys::PlanView> = serde_json::from_value(head["seats"].take()).ok();
    let mut parts = opening::Job::default();

    let (mut steps, mut frames, mut pos) = (Vec::new(), Vec::new(), 0);
    let (mut curve, mut explains) = (Vec::new(), true);
    for line in lines {
        let Some(clock) = line["clock"].as_f64().filter(|_| line["live"].is_object() && line["live"]["settled"] != true) else { continue };
        let from = pos;
        loop {
            let at = pos;
            // the log keeps the clock as the packet's own f32
            if replay::next_packet(stream, &mut pos).is_none_or(|p| p.time > clock as f32) {
                pos = at;
                break;
            }
        }
        follower.feed(&stream[from..pos]);
        tell(pos as f64 / stream.len() as f64);
        let rev = runner.display().rev;
        runner.on_time();
        runner.on_frame(&line, &follower.decoder, &catalog, &capture, &view);
        let live = &line["live"];
        if let Some((plans, seats)) = plans.zip(seats.as_ref()) {
            let key = (runner.lead().is_some(), 0, live["divisions"].as_array().map_or(0, Vec::len), live["stage"] == 0);
            parts.step(live, &follower.decoder, key, || opening::Ask { mode: plans.mode, view: seats.clone(), lead: runner.lead().cloned() });
            parts.wait();
            runner.show_parts(parts.done.as_ref());
        }
        if let Some(damage) = &mut damage {
            damage.tick(&mut follower.decoder, clock, runner.d19());
            if let Some(answer) = damage.wait() {
                runner.show_damage(answer, false);
            }
        }
        explains = explains && runner.explain_wait();
        let now = runner.display();
        if now.rev != rev {
            let same = now.curve.iter().zip(&curve).take_while(|(a, b)| a == b).count();
            curve.clone_from(&now.curve);
            steps.push(json!([clock, joint::JointDisplay { curve: curve[same..].to_vec(), ..now.clone() }]));
        }
        frames.extend(serde_json::from_value::<live::swings::Frame>(line["live"].clone()));
    }
    follower.feed(&stream[pos..]);
    let d19 = runner.d19().cloned();
    runner.finish();
    let second = follower.decoder.ended().and_then(|e| e.1).unwrap_or(0) as i32;
    if let Some(answer) = damage.and_then(|d| d.finish(&mut follower.decoder, follower.clock.into(), second, d19.as_ref())) {
        runner.show_damage(answer, true);
    }
    let over = runner.display();
    let swings = over.on_show().then(|| {
        let curve: Vec<_> = over.curve.iter().map(|c| (i64::from(c.0), c.3)).collect();
        live::swings::swings_along(&frames, &curve, &over.away)
    });
    (!steps.is_empty()).then(|| json!({ "steps": steps, "over": over, "swings": swings }))
}


