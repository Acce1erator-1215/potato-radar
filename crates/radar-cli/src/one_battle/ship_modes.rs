//! Per-battle display cache. The relay never learns which of these ships is being played.
use radar_core::{battle::BattleView, fetch::{ShipModes, Status}, game::Region, relay::Answer};
use std::collections::HashMap;

type Totals = HashMap<String, ShipModes>;

/// An answer can arrive after the normal stats deadline. Refresh only the served view in that case.
#[derive(Default)]
pub(super) struct Snapshot {
    totals: Totals,
    pub(super) changed: bool,
}

impl Snapshot {
    pub(super) fn new(totals: Totals) -> Self {
        Self { totals, changed: false }
    }

    pub(super) fn receive(&mut self, region: Region, answer: &mut Answer) {
        if !answer.ship_modes.is_empty() {
            merge(&mut self.totals, region, answer);
            self.changed = true;
        }
    }

    pub(super) fn display(&mut self, view: &BattleView) -> Option<BattleView> {
        self.changed = false;
        with_totals(view, &self.totals)
    }
}

fn merge(modes: &mut Totals, region: Region, answer: &mut Answer) {
    for (id, rows) in std::mem::take(&mut answer.ship_modes) {
        for (ship, mode, battles, wins, damage) in rows {
            let m = modes.entry(format!("{}:{id}:{ship}", region.code())).or_default();
            let count = match mode {
                0 => &mut m.solo,
                1 => &mut m.div2,
                2 => &mut m.div3,
                _ => continue,
            };
            // A direct detail fetch wins ties. Older observations cannot roll its counters back.
            if battles > count.battles && wins >= count.wins && wins - count.wins <= battles - count.battles {
                *count = radar_core::fetch::Combat { battles, wins, damage, ..Default::default() };
            }
        }
    }
}

fn with_totals(view: &BattleView, modes: &Totals) -> Option<BattleView> {
    if modes.is_empty() || !matches!(view.mode.as_str(), "" | "pvp") { return None; }
    let mut ui = None;
    for (enemy, team) in [(false, &view.allies), (true, &view.enemies)] {
        for (index, p) in team.players.iter().enumerate() {
            if p.status != Status::Ready || p.ship.stand_in.is_some() { continue; }
            let Some(id) = p.account_id.as_deref() else { continue };
            let region = if view.region.is_wg() {
                id.parse().ok().and_then(Region::from_account).filter(|r| r.is_wg()).unwrap_or(view.region)
            } else { view.region };
            let Some(m) = modes.get(&format!("{}:{id}:{}", region.code(), p.ship.id)) else { continue };
            let copy = ui.get_or_insert_with(|| view.clone());
            let dest = if enemy { &mut copy.enemies } else { &mut copy.allies };
            dest.players[index].ship_modes = Some(m.clone());
        }
    }
    ui
}

#[cfg(test)]
mod tests {
    use super::*;
    use radar_core::{arena, battle, fetch::{Combat, RawPlayer}, ships};

    #[test]
    fn ship_modes_match_ship_realm_and_public_status_without_changing_the_saved_view() {
        if radar_model_sys::is_stub() { return; }
        let arena = arena::parse_arena_bytes(br#"{"vehicles":[{"id":1,"name":"Alpha","relation":2,"shipId":3248404240}],"matchGroup":"pvp"}"#).unwrap();
        let total = Combat { battles: 100, wins: 50, damage: 5_000_000, ..Default::default() };
        let mut row = RawPlayer::new("Alpha");
        row.account_id = Some("2000000042".into());
        row.status = Status::Ready;
        row.overall = total;
        row.ships.insert("3248404240".into(), total);
        let mut view = battle::build(&arena, Region::Asia, vec![row], &ships::Catalog::load(None), &Default::default());
        let mut answer = Answer::default();
        let id = 2_000_000_042;
        let ship = 3_248_404_240;
        let mut modes = Totals::new();
        answer.ship_modes.insert(id, vec![(ship, 0, 19, 7, 999)]);
        merge(&mut modes, Region::Ru, &mut answer);
        answer.ship_modes.insert(id, vec![(ship + 1, 0, 29, 15, 999)]);
        merge(&mut modes, Region::Asia, &mut answer);
        assert!(with_totals(&view, &modes).is_none());
        let local = ShipModes { solo: Combat { battles: 10, wins: 7, ..Default::default() }, ..Default::default() };
        modes.insert(format!("asia:{id}:{ship}"), local);
        answer.ship_modes.insert(id, vec![(ship, 0, 8, 4, 99), (ship, 1, 12, 0, 25), (ship, 2, 9, 6, 32)]);
        let mut snapshot = Snapshot::new(modes);
        snapshot.receive(Region::Asia, &mut answer);
        assert!(snapshot.changed);
        let ui = snapshot.display(&view).unwrap();
        assert!(!snapshot.changed);
        let p = &ui.enemies.players[0];
        let m = p.ship_modes.as_ref().unwrap();
        assert_eq!((m.solo.battles, m.solo.wins, m.div2.battles, m.div2.wins, m.div3.battles, m.div3.wins), (10, 7, 12, 0, 9, 6));
        assert_eq!(p.score, view.enemies.players[0].score);
        assert!(serde_json::to_value(&view).unwrap()["enemies"]["players"][0].get("ship_modes").is_none());
        view.mode = "ranked".into();
        assert!(snapshot.display(&view).is_none());
        view.mode = "pvp".into();
        view.enemies.players[0].status = Status::Hidden;
        assert!(snapshot.display(&view).is_none());
    }
}
