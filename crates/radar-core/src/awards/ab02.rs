//! Post-battle evidence. A missing field invalidates the comparison that needs it, never the whole podium.
use super::{Award, Frame, Man};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Fact {
    Sunk(u32),
    Rank(usize),
    Spot(f64),
    Kills(f64),
    Cap(f64),
    Defend(f64),
    Damage(f64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub won: Option<bool>,
    /// 0: outcome only, 1: reversal, 2: large reversal.
    pub reversal: u8,
    pub facts: Vec<Fact>,
}

fn number(p: &Value, name: &str) -> Option<f64> {
    p[name].as_f64().filter(|n| *n >= 0.0)
}

fn early(p: &Value) -> Option<f64> {
    let t = number(p, "life_sec")?;
    (p["alive"] == false && t > 0.0 && t <= 300.0 && number(p, "damage")? < 10_000.0).then_some(t)
}

pub(super) fn facts(p: &Value, rank: Option<usize>, reliable_kills: bool) -> Vec<Fact> {
    let mut facts = Vec::new();
    if let Some(sec) = early(p) {
        facts.push(Fact::Sunk(sec as u32));
    }
    if let Some(n) = rank.filter(|&n| n <= 3) {
        facts.push(Fact::Rank(n));
    }
    let mut actions = Vec::new();
    if let Some(v) = number(p, "spotting").filter(|&v| v >= 10_000.0) {
        actions.push((v >= 70_000.0, v / 70_000.0, Fact::Spot(v)));
    }
    if let Some(v) = number(p, "kills").filter(|&v| reliable_kills && v > 0.0) {
        actions.push((v >= 2.0, v / 2.0, Fact::Kills(v)));
    }
    if let Some(v) = number(p, "cp_capture_points").filter(|&v| v > 0.0) {
        actions.push((v >= 60.0, v / 60.0, Fact::Cap(v)));
    }
    if let Some(v) = number(p, "cp_dropped_points").filter(|&v| v > 0.0) {
        actions.push((v >= 60.0, v / 60.0, Fact::Defend(v)));
    }
    if let Some(v) = number(p, "damage") {
        actions.push((false, v / 100_000.0, Fact::Damage(v)));
    }
    actions.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    facts.extend(actions.into_iter().take(3 - facts.len()).map(|a| a.2));
    facts
}

// Scores use the game's team numbers. Survivor counts use the same perspective as the ending.
fn sample(f: &Frame, crew: &HashMap<i64, bool>, won: bool) -> Option<(u32, u8)> {
    let sec = f.sec.filter(|s| !f.settled && *s >= 300.0 && *s <= 86400.0 && s.fract() == 0.0)?;
    let [Some(a), Some(b)] = f.score else { return None };
    if !(0..1000).contains(&a) || !(0..1000).contains(&b) || f.players.len() != crew.len() {
        return None;
    }
    let team = f.my_team.filter(|&t| t == 0 || t == 1)?;
    let deficit = if (team == 0) == won { b - a } else { a - b };
    let mut ships = [0i32; 2];
    let mut seen = std::collections::HashSet::with_capacity(crew.len());
    for ship in &f.players {
        let id = ship.account?;
        let ally = *crew.get(&id)?;
        if !seen.insert(id) {
            return None;
        }
        if ship.sunk.is_none() {
            ships[usize::from(ally == won)] += 1;
        }
    }
    if ships.contains(&0) {
        return None;
    }
    let down = ships[0] - ships[1];
    let behind = |n, score| (down >= n && deficit >= 0) || (deficit >= score && down >= 0);
    Some((sec as u32, if behind(3, 250) { 2 } else { u8::from(behind(2, 150)) }))
}

/// Eleven observed seconds cover ten elapsed seconds. Keep just the last observation of a second.
pub(super) fn reversal(frames: &[Frame], men: &[Man], won: bool) -> u8 {
    let crew = men.iter().map(|m| (m.account, m.ally)).collect();
    let mut starts = [None; 2];
    let mut last = None;
    let mut best = 0;
    for (i, f) in frames.iter().enumerate() {
        if frames.get(i + 1).is_some_and(|next| !next.settled && next.sec == f.sec) {
            continue;
        }
        let Some((sec, level)) = sample(f, &crew, won) else {
            last = None;
            continue;
        };
        if last != Some(sec - 1) {
            starts = [None; 2];
        }
        last = Some(sec);
        for (i, start) in starts.iter_mut().enumerate() {
            if i >= usize::from(level) {
                *start = None;
            } else if sec - *start.get_or_insert(sec) >= 10 {
                best = best.max(i as u8 + 1);
            }
        }
    }
    best
}

/// Require complete input for each whole-field comparison, independently of the other three.
pub(super) fn complete(kind: &str, players: &[Value], kills_checked: bool) -> bool {
    let valid = |p: &Value, fields: &[&str]| fields.iter().all(|name| number(p, name).is_some());
    let guns = |v: &Value| -> Option<u64> {
        let a = v.as_array().filter(|a| a.len() == 3)?;
        a.iter().try_fold(0u64, |acc, x| acc.checked_add(x.as_u64()?))
    };
    match kind {
        "sail" => players.iter().all(|p| valid(p, &["distance", "raw_exp"])),
        "tank" => players.iter().all(|p| valid(p, &["received_damage", "agro_art", "agro_tpd", "agro_air", "agro_dbomb"])),
        "miss" => players.iter().all(|p| guns(&p["shots_main"]).zip(guns(&p["hits_main"])).is_some_and(|(shots, hits)| hits <= shots)),
        "sudden" => kills_checked && players.iter().all(|p| p["alive"].is_boolean() &&
            valid(p, &["raw_exp", "damage", "life_sec", "spotting", "kills", "cp_capture_points", "cp_dropped_points"])),
        _ => true,
    }
}

/// Rank first, guard the longest voyage afterward. An exact tie has no account-ID tiebreaker.
pub(super) fn contenders(kind: &'static str, men: &[Man]) -> Vec<Award> {
    let key = |m: &Man| match kind {
        "sail" if m.distance >= 70.0 => Some((m.distance, 0.0)),
        "tank" if m.taken > 0.0 && m.potential >= 1_500_000.0 && m.potential / m.taken >= 40.0 => Some((m.potential / m.taken, m.potential)),
        "miss" if m.shots >= 200.0 && 10.0 * m.hits < m.shots => Some((-m.hits / m.shots, m.shots)),
        "sudden" if !m.alive && m.life > 0.0 && m.life <= 300.0 && m.damage < 10_000.0
            && m.spotting.is_some_and(|v| v < 10_000.0) && m.cap == 0.0 && m.defend == 0.0 && m.kills == 0.0 && m.team_rank > 9 => Some((-m.life, -m.damage)),
        _ => None,
    };
    let Some(best) = men.iter().filter_map(key).max_by(|a,b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))) else {
        return Vec::new();
    };
    men.iter().filter(|m| key(m) == Some(best)).filter_map(|m| {
        let figures = match kind {
            "sail" if m.xp < 700.0 && m.team_rank > 3 => vec![m.distance, m.xp, m.team_rank as f64],
            "tank" => vec![m.potential, m.taken, best.0],
            "miss" => vec![-best.0, m.shots, m.hits],
            "sudden" => vec![m.life, m.damage],
            _ => return None,
        };
        Some(Award { kind, account: m.account, ally: m.ally, figures, next: None })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::Seen;
    use serde_json::json;

    #[test]
    fn ab02_facts_keep_contributions_even_after_early_death() {
        let p = json!({"damage": 6985, "spotting": 251176, "cp_capture_points": 120, "kills": 0, "alive": true});
        assert_eq!(facts(&p, Some(1), true), [Fact::Rank(1), Fact::Spot(251176.0), Fact::Cap(120.0)]);
        let mut p = p;
        p["alive"] = false.into();
        p["life_sec"] = 288.into();
        assert_eq!(facts(&p, Some(2), true), [Fact::Sunk(288), Fact::Rank(2), Fact::Spot(251176.0)]);
        p["damage"] = 246488.into();
        p["kills"] = 4.into();
        p["spotting"] = Value::Null;
        p["cp_capture_points"] = Value::Null;
        assert_eq!(facts(&p, Some(1), true), [Fact::Rank(1), Fact::Kills(4.0), Fact::Damage(246488.0)]);
        assert!(facts(&json!({"kills": 4}), None, false).is_empty());
    }

    #[test]
    fn ab02_sudden_requires_a_checked_kill_ledger_and_no_unknown_contribution() {
        let mut rows = vec![json!({"raw_exp": 132, "damage": 8170, "life_sec": 223, "alive": false,
            "spotting": 6390, "kills": 0, "cp_capture_points": 0, "cp_dropped_points": 0})];
        assert!(!complete("sudden", &rows, false));
        assert!(complete("sudden", &rows, true));
        rows[0]["cp_dropped_points"] = Value::Null;
        assert!(!complete("sudden", &rows, true));
    }

    #[test]
    fn ab02_reversal_needs_ten_elapsed_seconds_of_same_side_evidence() {
        let men: Vec<_> = (0..4).map(|n| Man { account: n + 1, ally: n < 2, ..Default::default() }).collect();
        let mut frames: Vec<_> = (300..=310).map(|sec| Frame {
            sec: Some(sec as f64), p: Some(0.01), my_team: Some(1), score: [Some(500), Some(350)],
            players: men.iter().map(|m| Seen { account: Some(m.account), ..Default::default() }).collect(),
            ..Default::default()
        }).collect();
        assert_eq!(reversal(&frames, &men, true), 1);
        assert_eq!(reversal(&frames, &men, false), 0);
        assert_eq!(reversal(&frames[..10], &men, true), 0);
        for f in &mut frames {
            f.score = [Some(250), Some(500)];
        }
        assert_eq!(reversal(&frames, &men, false), 2);
        frames[4].players[0].sunk = Some(302.0);
        assert_eq!(reversal(&frames, &men, false), 0);
        frames.remove(4);
        assert_eq!(reversal(&frames, &men, false), 0);
    }
}
