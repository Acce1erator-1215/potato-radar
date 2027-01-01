//! Post-match calls into the pinned XP library. Only the checked, anonymous actions
//! cross the ABI. Actual scores and the choice of winning column remain here.
use super::{panel::Panel, Actions, Detail, Member, Source};
use radar_model_sys::XP_LIB_ID as MODEL;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// Contributions to the personal term before the cap and victory bonus.
/// Slots follow the verified roster, never the order of the target table.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PersonalXp {
    pub damage: f64,
    pub by_target: [f32; 24],
    pub spotting: f64,
    pub kills: f64,
    pub detected: f64,
    pub captured: f64,
    pub defended: f64,
    pub shot_down: f64,
    pub potential: f64,
    pub aa_damage: f64,
    pub pickups: f64,
    pub torpedoes: f64,
    pub squadrons: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Estimate {
    pub raw: u32,
    pub board: u32,
    pub won: bool,
    pub regular: f64,
    pub limit: f64,
    pub unrounded: f64,
    pub personal: f64,
    pub parts: Option<PersonalXp>,
    pub team: f64,
    pub fixed: f64,
    pub limited: bool,
    pub floor: bool,
    pub fallback: bool,
    pub without_spot: Option<u32>,
}

pub(super) fn fingerprint(arena: &Value, packet: &Value) -> Option<[u8; 32]> {
    Some(Sha256::digest(serde_json::to_vec(&(arena, packet)).ok()?).into())
}

pub struct Ship {
    pub tier: u8,
    pub kind: String,
}

/// Use the same replay search order as the history review. A retained label
/// alone cannot prove uniqueness of the XP columns.
pub fn calculate(
    dirs: &[PathBuf],
    id: &str,
    panel: &Panel,
    ships: &[Ship],
    account: i64,
    generation: u64,
) -> Option<Estimate> {
    let digest = panel.packet?;
    if panel.rows.len() != 24 || ships.len() != 24 || radar_model_sys::is_stub() {
        return None;
    }
    let file = crate::upload::find_replay(dirs, id)?;
    let (arena, stream) = crate::live::replay::read(&file).ok()?;
    let packet = crate::live::replay::results(&stream)?;
    if fingerprint(&arena, &packet)? != digest {
        return None;
    }
    let ours = packet["playersPublicInfo"][panel.viewer.to_string()][6]
        .as_u64()
        .filter(|&v| v <= 1)? as u8;
    let roster = panel
        .rows
        .iter()
        .zip(ships)
        .map(|(p, s)| {
            Some(Member {
                account: p.account,
                ship: p.ship.try_into().ok()?,
                team: if p.ally { ours } else { 1 - ours },
                viewer: p.account == panel.viewer,
                human: true,
                tier: s.tier,
                kind: &s.kind,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let src = Source {
        settled: true,
        session: generation,
        revision: 1,
        arena_id: packet["arenaUniqueID"].as_u64()?,
        arena: &arena,
        results: &packet,
        roster: &roster,
    };
    run(&src, panel.rows.iter().position(|p| p.account == account)?)
}

pub(super) fn run(src: &Source<'_>, slot: usize) -> Option<Estimate> {
    let won = src.results["commonList"][3].as_u64().filter(|&v| v <= 1)? as u8
        == src.roster.get(slot)?.team;
    let mut detail = Detail::open(Some(src.session));
    let (ticket, actions) = detail.request(src, Some(MODEL))?;
    let (values, mut row) = invoke(&actions, slot, won)?;
    if !detail.finish(ticket, MODEL, &actions, Some(values)) || detail.estimates()?[slot] != row.raw
    {
        return None;
    }
    row.parts = personal_xp(actions, slot, &mut row);
    Some(row)
}

/// Reuse the checked calculator for each step. Only the change in the personal
/// term counts here. Team credit, limits and rounding are applied once, outside
/// this breakdown. Remove spotting first so its shared coverage still sees all
/// of the damage. Keep the original estimate even if a step cannot be verified.
fn personal_xp(mut actions: Actions, slot: usize, row: &mut Estimate) -> Option<PersonalXp> {
    let player = actions.0["players"]
        .as_array()?
        .iter()
        .position(|p| p["slot"] == slot)?;
    let mut remaining = row.personal;
    let mut take = |actions: &Actions, spotting: bool| {
        let (_, next) = invoke(actions, slot, row.won)?;
        if spotting {
            // This separate what-if includes any change to the team term and cap.
            row.without_spot = Some(next.raw);
        }
        let delta = remaining - next.personal;
        remaining = next.personal;
        Some(delta)
    };
    let mut parts = PersonalXp::default();
    // Same directed counts as Source::actions. Decrement totals together with
    // the edges so even intermediate requests must balance at the ABI boundary.
    for (index, points) in [
        (1, &mut parts.spotting),
        (0, &mut parts.damage),
        (2, &mut parts.kills),
        (3, &mut parts.aa_damage),
        (4, &mut parts.detected),
        (5, &mut parts.shot_down),
    ] {
        let total = actions.0["players"][player]["totals"][index].as_u64()?;
        if total == 0 {
            continue;
        }
        let mut left = total;
        for i in 0..actions.0["edges"].as_array()?.len() {
            let edge = &mut actions.0["edges"][i];
            if edge["source"] != slot || edge["counts"][index] == 0 {
                continue;
            }
            left = left.checked_sub(edge["counts"][index].as_u64()?)?;
            let target = edge["target"].as_u64()? as usize;
            edge["counts"][index] = 0.into();
            if index == 0 {
                actions.0["players"][player]["totals"][index] = left.into();
                let xp = take(&actions, false)?;
                *parts.by_target.get_mut(target)? = xp as f32;
                *points += xp;
            }
        }
        if left != 0 {
            return None;
        }
        if index != 0 {
            actions.0["players"][player]["totals"][index] = 0.into();
            *points = take(&actions, index == 1)?;
        }
    }
    for (key, points) in [
        ("cap", &mut parts.captured),
        ("defend", &mut parts.defended),
        ("potential", &mut parts.potential),
        ("drops", &mut parts.pickups),
        ("torp", &mut parts.torpedoes),
        ("planes", &mut parts.squadrons),
    ] {
        let field = &mut actions.0["players"][player][key];
        if field.as_f64()? > 0. {
            *field = 0.into();
            *points = take(&actions, false)?;
        }
    }
    (remaining.abs() <= 1e-5).then_some(parts)
}

/// Little-endian words: six header fields, 24 seats (18 each), then directed
/// pairs (8 each). The sealed operation itself means settled WG random, full human roster.
fn encode(actions: &Actions) -> Option<Vec<u64>> {
    let a = actions.input();
    if a["stage"] != "settled"
        || a["mode"] != "RandomBattle/pvp"
        || a["service"] != "wg"
        || a["complete"] != true
        || a["all_human"] != true
    {
        return None;
    }
    let version = match a["version"].as_str()? {
        "15,11,0,13699633" => 13699633,
        "15,11,0,13699747" => 13699747,
        _ => return None,
    };
    let tag = |v: &Value, names: &[&str]| names.iter().position(|&n| v == n).map(|i| i as u64 + 1);
    let scenario = tag(
        &a["scenario"],
        &[
            "domination_2point",
            "armsrace",
            "domination_3point",
            "domination_4point",
            "domination_4point_alt",
            "domination_localweather_3point_Ocean",
            "domination_localweather_3point",
        ],
    )?;
    let players = a["players"].as_array()?;
    let edges = a["edges"].as_array()?;
    if players.len() != 24 || !(1..=288).contains(&edges.len()) {
        return None;
    }
    let mut data = Vec::with_capacity(438 + 8 * edges.len());
    data.extend([
        a["session"].as_u64()?,
        a["revision"].as_u64()?,
        version,
        scenario,
        a["duration"].as_u64()?,
        edges.len() as u64,
    ]);
    let counts = |data: &mut Vec<u64>, v: &Value| {
        let values = v.as_array()?;
        if values.len() != 6 {
            return None;
        }
        for n in values {
            data.push(n.as_u64()?);
        }
        Some(())
    };
    for p in players {
        for k in ["slot", "side", "ship", "hp", "tier"] {
            data.push(p[k].as_u64()?);
        }
        data.push(tag(
            &p["kind"],
            &[
                "Cruiser",
                "Destroyer",
                "Battleship",
                "AirCarrier",
                "Submarine",
            ],
        )?);
        counts(&mut data, &p["totals"])?;
        data.extend([
            p["cap"].as_u64()?,
            p["defend"].as_u64()?,
            p["potential"].as_f64()?.to_bits(),
            p["drops"].as_u64()?,
            p["torp"].as_u64()?,
            p["planes"].as_u64()?,
        ]);
    }
    for e in edges {
        data.extend([e["source"].as_u64()?, e["target"].as_u64()?]);
        counts(&mut data, &e["counts"])?;
    }
    Some(data)
}

fn invoke(actions: &Actions, slot: usize, won: bool) -> Option<([u32; 24], Estimate)> {
    let request = encode(actions)?;
    let output = radar_model_sys::settled_xp(&request)?;
    decode(&output, slot, won)
}

/// Check every seat before accepting any one. Never reconstruct an actual column
/// from an estimate, or round base experience again to obtain a winner's score.
fn decode(output: &[u64; 266], slot: usize, won: bool) -> Option<([u32; 24], Estimate)> {
    let mut selected = None;
    let mut values = [0; 24];
    for (i, p) in output[2..].as_chunks::<11>().0.iter().enumerate() {
        if p[0] != i as u64 || p[9] > 2 || p[10] > 2 {
            return None;
        }
        let raw = u32::try_from(p[1]).ok()?;
        let win = u32::try_from(p[2]).ok()?;
        let [fixed, personal, team, regular, limit, estimate] =
            <[u64; 6]>::try_from(&p[3..9]).ok()?.map(f64::from_bits);
        if ![fixed, personal, team, regular, limit, estimate]
            .iter()
            .all(|v| v.is_finite())
            || (personal + team + fixed - regular).abs() > 1e-5
            || estimate < 0.
            || (estimate - raw as f64).abs() > 0.500001
            || (estimate
                - match p[9] {
                    0 => regular,
                    1 => limit,
                    _ => 0.,
                })
            .abs()
                > 1e-5
            || win < raw
        {
            return None;
        }
        values[i] = raw;
        if i == slot {
            selected = Some(Estimate {
                raw,
                board: if won { win } else { raw },
                won,
                regular,
                limit,
                unrounded: estimate,
                personal,
                parts: None,
                team,
                fixed,
                limited: p[9] == 1,
                floor: p[9] == 2,
                fallback: p[10] != 0,
                without_spot: None,
            });
        }
    }
    Some((values, selected?))
}

#[cfg(test)]
pub(super) fn check_edges(src: &Source<'_>) {
    let actions = src.project().unwrap().actions.unwrap();
    let mut input = encode(&actions).unwrap();
    let mut reply = radar_model_sys::settled_xp(&input).unwrap();
    assert_eq!(reply[..2], [src.session, src.revision]);
    reply[2 + 11 * 23] = 0;
    assert!(decode(&reply, 0, true).is_none());
    input[438 + 1] = 1; // replace an enemy with a teammate
    assert!(radar_model_sys::settled_xp(&input).is_none());
    input[438 + 1] = 12;
    input[2] = 1;
    assert!(radar_model_sys::settled_xp(&input).is_none());
    assert!(radar_model_sys::settled_xp(&input[..438]).is_none());
}

#[cfg(test)]
pub(super) fn check_parts(src: &Source<'_>) {
    use serde_json::json;
    let mut actions = src.project().unwrap().actions.unwrap();
    let data = &mut actions.0;
    let players = data["players"].as_array_mut().unwrap();
    players.sort_by_key(|p| p["slot"].as_u64());
    players[12]["hp"] = json!(15000);
    players[13]["hp"] = json!(30000);
    let p = &mut players[0];
    p["totals"] = json!([15000, 3300, 1, 2000, 1, 2]);
    p["cap"] = json!(60);
    p["defend"] = json!(17);
    p["potential"] = json!(278001);
    p["drops"] = json!(1);
    p["torp"] = json!(4);
    p["planes"] = json!(3);
    // Seat 13 comes first. Both hits deal the same damage at the same tier.
    data["edges"] = json!([
        {"source":0,"target":13,"counts":[7500,2200,0,2000,0,2]},
        {"source":0,"target":12,"counts":[7500,1100,1,0,1,0]}
    ]);
    let (_, mut e) = invoke(&actions, 0, true).unwrap();
    let p = personal_xp(actions.clone(), 0, &mut e).unwrap();
    assert!((p.by_target[12] - 2. * p.by_target[13]).abs() < 0.001);
    assert!((p.damage - f64::from(p.by_target.iter().sum::<f32>())).abs() < 0.001);
    let items = [
        p.damage,
        p.spotting,
        p.kills,
        p.detected,
        p.captured,
        p.defended,
        p.shot_down,
        p.potential,
        p.aa_damage,
        p.pickups,
        p.torpedoes,
        p.squadrons,
    ];
    assert!(items.iter().all(|v| *v > 0.), "{p:?}");
    assert!((items.iter().sum::<f64>() - e.personal).abs() < 1e-5);
    assert!((e.regular - e.fixed - e.team - e.personal).abs() < 1e-5);
    assert_eq!(e.unrounded, e.regular.min(e.limit).max(0.));
    assert!(e.without_spot.is_some_and(|n| n < e.raw));
    // Reordering targets cannot change their credit, including when the
    // selected player has both damage and spotting on the same targets.
    let mut reversed = actions.clone();
    reversed.0["edges"].as_array_mut().unwrap().reverse();
    let (_, mut swapped) = invoke(&reversed, 0, false).unwrap();
    let again = personal_xp(reversed, 0, &mut swapped).unwrap();
    assert_eq!(again.by_target, p.by_target);
    assert!((again.spotting - p.spotting).abs() < 1e-5);
    assert_eq!(swapped.raw, e.raw);
    assert_eq!(swapped.board, e.raw);
    for kind in ["Cruiser", "Battleship", "Destroyer", "AirCarrier"] {
        let mut input = actions.clone();
        input.0["players"][0]["kind"] = json!(kind);
        let (_, mut estimate) = invoke(&input, 0, true).unwrap();
        let parts = personal_xp(input, 0, &mut estimate).unwrap();
        assert!(parts.damage > 0. && parts.captured > 0. && parts.spotting > 0.);
        assert!((parts.by_target[12] - 2. * parts.by_target[13]).abs() < 0.001);
    }
    let (_, mut other) = invoke(&actions, 12, false).unwrap();
    assert_eq!(
        personal_xp(actions, 12, &mut other),
        Some(PersonalXp::default())
    );
    assert_eq!(other.without_spot, None);
}
