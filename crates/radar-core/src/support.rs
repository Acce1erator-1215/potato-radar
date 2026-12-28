//! Random-battle support from verified WG settlements. Per-target spotting is credited by
//! the game. It does not identify a consumable and must not be summed across observers.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

pub(crate) const DD: f64 = 1.0;
pub(crate) const DDSPOT: f64 = 0.5;
pub(crate) const CAP: f64 = 120.0;
pub(crate) const DEFEND: f64 = 80.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Support {
    pub ship: u64,
    #[serde(skip)]
    pub order: usize,
    pub dd: f64,
    pub ddspot: f64,
    pub dd_damage: f64,
    pub dd_spotting: f64,
    pub spot_hp: f64,
    pub cap: f64,
    pub defend: f64,
}

/// One figure per activity, in the order shown under the verdict.
pub enum Highlight {
    SpottedDestroyers(f64),
    SpottedFleet(f64),
    HitDestroyers(f64),
    Capture(f64),
    Defense(f64),
}

impl Support {
    pub fn highlights(&self) -> impl Iterator<Item = Highlight> {
        use Highlight::*;
        let sight = if self.spot_hp >= 2.25 && self.ddspot < DDSPOT {
            Some(SpottedFleet(self.spot_hp))
        } else if self.ddspot >= 0.25 {
            Some(SpottedDestroyers(self.dd_spotting))
        } else {
            (self.spot_hp >= 1.25).then_some(SpottedFleet(self.spot_hp))
        };
        [
            sight,
            (self.dd >= 0.5).then_some(HitDestroyers(self.dd_damage)),
            (self.cap >= 60.0).then_some(Capture(self.cap)),
            (self.defend >= 40.0).then_some(Defense(self.defend)),
        ].into_iter().flatten()
    }

    /// Either one exceptional result or two different kinds of support.
    pub fn notable(&self) -> bool {
        self.dd >= DD || self.ddspot >= DDSPOT || self.spot_hp >= 2.25 || self.cap >= CAP || self.defend >= DEFEND
            || self.highlights().nth(1).is_some()
    }
}

pub(crate) fn contributions(head: &Value, research: &Value) -> HashMap<i64, Support> {
    verified(&head["battle"], &research["quality"], research).unwrap_or_default()
}

/// The recent page already parsed the head and the settled frame. Don't decode every
/// position and health change again just to get the recorder's credit.
pub(crate) fn personal(battle: &Value, labels: &Value, account: i64) -> Option<Support> {
    if crate::history::battle_owner(battle).0 != Some(account) {
        return None;
    }
    let mut own = verified(battle, labels, labels)?.remove(&account)?;
    own.order = 0;
    own.notable().then_some(own)
}

fn verified(battle: &Value, quality: &Value, data: &Value) -> Option<HashMap<i64, Support>> {
    let results = &data["results"];
    if battle["mode"] != "pvp" || !quality["schema_layout"].as_str()?.starts_with("wg-")
        || results["result_source"] != "commonList"
        || !["attacker", "victim", "kills"].iter().all(|&k| quality["interaction_check"][k] == true)
    {
        return None;
    }
    let nonnegative = |v: &Value| v.as_f64().filter(|n| *n >= 0.0);
    let mut roster = HashMap::new();
    for side in ["allies", "enemies"] {
        for seat in battle[side]["players"].as_array()? {
            let id = seat["account_id"].as_str()?.parse::<i64>().ok()?;
            let ship = seat["ship"]["id"].as_str()?.parse::<u64>().ok()?;
            let kind = seat["ship"]["kind"].as_str()?;
            let order = roster.len();
            if id <= 0 || ship == 0 || kind.is_empty() || kind == "Unknown" || roster.insert(id, (side, ship, kind, order)).is_some() {
                return None;
            }
        }
    }
    let mut targets = HashMap::new();
    let mut scores = HashMap::new();
    let mut ally_team = None;
    for p in results["players"].as_array()? {
        let id = p["account_id"].as_i64()?;
        let &(side, ship, kind, order) = roster.get(&id)?;
        let team = p["team_id"].as_u64().filter(|t| *t <= 1)?;
        let ours = if side == "allies" { team } else { 1 - team };
        if *ally_team.get_or_insert(ours) != ours || p["ship_id"].as_u64()? != ship {
            return None;
        }
        nonnegative(&p["raw_exp"])?;
        nonnegative(&p["damage"])?;
        let hp = p["hp_max_result"].as_f64().filter(|n| *n > 0.0)?;
        let spotting = nonnegative(&p["spotting"])?;
        targets.insert(id, (team, hp, kind == "Destroyer", spotting));
        let score = Support { ship, order, cap: nonnegative(&p["cp_capture_points"])?, defend: nonnegative(&p["cp_dropped_points"])?, ..Support::default() };
        if scores.insert(id, score).is_some() {
            return None;
        }
    }
    let edges = data["interactions"].as_array()?;
    if scores.len() != roster.len() || edges.is_empty() {
        return None;
    }
    for e in edges {
        let from = e["source_account"].as_i64()?;
        let to = e["target_account"].as_i64()?;
        let &(team, hp, destroyer, _) = targets.get(&to)?;
        let (own_team, _, _, remaining) = targets.get_mut(&from)?;
        if *own_team == team {
            continue;
        }
        let damage = nonnegative(&e["damage_total"])?;
        let spotting = nonnegative(&e["spotting"])?;
        *remaining -= spotting;
        let s = scores.get_mut(&from)?;
        s.spot_hp += spotting / hp;
        if destroyer {
            s.dd += damage / hp;
            s.ddspot += spotting / hp;
            s.dd_damage += damage;
            s.dd_spotting += spotting;
        }
    }
    // Normalize accumulated ratios before threshold checks and ties: 0.2 + 0.7 + 0.1 can fall just short of 1.
    for s in scores.values_mut() {
        for value in [&mut s.dd, &mut s.ddspot, &mut s.spot_hp] {
            *value = (*value * 1e12).round() / 1e12;
        }
    }
    targets.values().all(|t| t.3 == 0.0).then_some(scores)
}
