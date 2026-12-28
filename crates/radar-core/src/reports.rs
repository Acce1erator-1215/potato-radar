//! A notice describes the recording player's rewards, not the team's base XP table.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub arena_id: u64,
    pub ship_id: u64,
    pub map_id: u64,
    pub game_mode: u32,
    pub battle_create_time: u64,
    /// None means a draw. Unfinished battles have no report.
    pub win: Option<bool>,
    pub damage: u64,
    pub kills: u32,
    pub alive: bool,
    pub killer_weapon: u32,
    pub credits: Option<u64>,
    pub exp: Option<u64>,
    pub elite_xp: Option<u64>,
    pub free_xp: Option<u64>,
    pub crew_xp: Option<u64>,
    pub achievements: Vec<(u64, u32)>,
    pub afk: bool,
    pub leaver: bool,
    pub team_shooter: bool,
    pub exp_penalty: i64,
    pub credits_penalty: i64,
    pub credits_compensation: i64,
}

const MAX_FILE: u64 = 32 << 20;
const MAX_LINE: u64 = 64 << 10;
const MAX_REPORTS: usize = 8192;
const PREFIX: &str = ": INFO: [Script] [SysMessagesFactory] Got message: ";

/// Keep only unambiguous results, even when the same line appears across log rotations.
pub fn read(profile: &Path) -> HashMap<u64, Option<Report>> {
    let mut entries: HashMap<u64, Option<Report>> = HashMap::new();
    let mut line = Vec::new();
    for n in 0..=8 {
        let path = profile.join(if n == 0 { "python.log".to_string() } else { format!("python_{n}.log") });
        if !crate::own::file(&path) {
            continue;
        }
        let Ok(file) = std::fs::File::open(path) else { continue };
        let Ok(meta) = file.metadata() else { continue };
        let mut reader = BufReader::new(file);
        if meta.len() > MAX_FILE && (reader.seek(SeekFrom::Start(meta.len() - MAX_FILE)).is_err() || reader.skip_until(b'\n').is_err()) {
            continue;
        }
        let mut reader = reader.take(MAX_FILE);
        loop {
            line.clear();
            match reader.by_ref().take(MAX_LINE).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(n) if n as u64 == MAX_LINE && !line.ends_with(b"\n") => {
                    if reader.skip_until(b'\n').is_err() {
                        break;
                    }
                    continue;
                }
                _ => {}
            }
            if !line.get(23..).is_some_and(|s| s.starts_with(PREFIX.as_bytes())) {
                continue;
            }
            let Some(report) = std::str::from_utf8(&line).ok().and_then(parse) else { continue };
            if entries.len() >= MAX_REPORTS && !entries.contains_key(&report.arena_id) {
                continue;
            }
            entries
                .entry(report.arena_id)
                .and_modify(|old| {
                    if old.as_ref() != Some(&report) {
                        *old = None;
                    }
                })
                .or_insert(Some(report));
        }
    }
    entries
}

#[derive(Deserialize)]
struct Message {
    #[serde(rename = "typeId")]
    kind: u32,
    data: Data,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    #[serde(rename = "arenaUniqueID")]
    arena_id: u64,
    team_id: u8,
    winner_team_id: i8,
    ship_id: u64,
    map_type_id: u64,
    game_mode: u32,
    battle_create_time: u64,
    damage: u64,
    ships_killed: u32,
    killer_weapon: u32,
    #[serde(rename = "isAFK")]
    is_afk: bool,
    is_leaver: bool,
    is_t_shooter: bool,
    exp_penalty: i64,
    credits_penalty: i64,
    credits_compensation: i64,
    achievements: Vec<(u64, u32)>,
    economic_currency: Vec<Reward>,
}

#[derive(Deserialize)]
struct Reward {
    r#type: String,
    subtype: String,
    amount: u64,
}

fn parse(line: &str) -> Option<Report> {
    let (body, builder) = line.get(23..)?.strip_prefix(PREFIX)?.split_once(", builder: ")?;
    if !builder.split_once(';')?.0.ends_with(".BattleResultsMessageBuilder") {
        return None;
    }
    let Message { kind, data: d } = serde_json::from_slice(&literal(body)?).ok()?;
    if kind != 5 || d.arena_id == 0 || d.ship_id == 0 || d.team_id > 1 {
        return None;
    }
    let win = match d.winner_team_id {
        -1 => None,
        0 | 1 => Some(d.winner_team_id == d.team_id as i8),
        _ => return None,
    };
    let mut report = Report {
        arena_id: d.arena_id,
        ship_id: d.ship_id,
        map_id: d.map_type_id,
        game_mode: d.game_mode,
        battle_create_time: d.battle_create_time,
        win,
        damage: d.damage,
        kills: d.ships_killed,
        alive: d.killer_weapon == 0,
        killer_weapon: d.killer_weapon,
        credits: None,
        exp: None,
        elite_xp: None,
        free_xp: None,
        crew_xp: None,
        achievements: d.achievements,
        afk: d.is_afk,
        leaver: d.is_leaver,
        team_shooter: d.is_t_shooter,
        exp_penalty: d.exp_penalty,
        credits_penalty: d.credits_penalty,
        credits_compensation: d.credits_compensation,
    };
    for reward in d.economic_currency.iter().filter(|r| r.r#type == "Resource") {
        let dest = match reward.subtype.as_str() {
            "credits" => &mut report.credits,
            "exp" => &mut report.exp,
            "eliteXP" => &mut report.elite_xp,
            "freeXP" => &mut report.free_xp,
            "crewXP" => &mut report.crew_xp,
            _ => continue,
        };
        if dest.replace(reward.amount).is_some() {
            return None;
        }
    }
    Some(report)
}

// this subset outside strings, leaving structure, types, duplicates and bounds to serde.
fn literal(body: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(body.len());
    let mut quoted = false;
    let mut bytes = body.as_bytes();
    while let Some((&b, rest)) = bytes.split_first() {
        bytes = rest;
        match b {
            b'\\' | b'"' => return None,
            b'\'' => {
                quoted = !quoted;
                out.push(b'"');
            }
            _ if quoted => out.push(b),
            b'(' => out.push(b'['),
            b')' => {
                if out.last() == Some(&b',') {
                    out.pop();
                }
                out.push(b']');
            }
            b'L' if out.last().is_some_and(u8::is_ascii_digit) && !bytes.first().is_some_and(u8::is_ascii_digit) => {}
            b'T' | b'F' => out.push(b.to_ascii_lowercase()),
            b'N' => {
                bytes = bytes.strip_prefix(b"one")?;
                out.extend_from_slice(b"null");
            }
            _ => out.push(b),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MESSAGE: &str = concat!(
        "2026-12-11 08:00:00.000: INFO: [Script] [SysMessagesFactory] Got message: ",
        "{'importance': 2, 'typeId': 5, 'dt': 1234567890.0, 'postponed': True, 'data': {",
        "'gameMode': 7, 'isLeaver': False, 'teamId': 1, 'sseTasksInfo': (3, 0), 'shipId': 4276041424L, ",
        "'mastery_sign': None, 'statist_achievements': ({'meta': {'damage': 111}},), 'isAFK': False, ",
        "'damage': 42001, 'mapTypeId': 13, 'killerWeapon': 1, 'teamLadderPlace': 2, 'winnerTeamId': 1, ",
        "'achievements': ((3000000001L, 1),), 'shipsKilled': 0, 'expPenalty': 0, 'arenaUniqueID': 123L, ",
        "'creditsPenalty': 0, 'creditsCompensation': 0, 'economicCurrency': (",
        "{'subtype': 'credits', 'amount': 120000, 'type': 'Resource'}, ",
        "{'subtype': 'exp', 'amount': 1800, 'type': 'Resource'}, ",
        "{'subtype': 'eliteXP', 'amount': 1900, 'type': 'Resource'}, ",
        "{'subtype': 'freeXP', 'amount': 250, 'type': 'Resource'}), 'isTShooter': False, 'battleCreateTime': 1234567800}}, ",
        "builder: client.SysMessagesSettings.BattleResultsMessageBuilder.BattleResultsMessageBuilder; (, 0, 135)"
    );

    #[test]
    fn reports_read_delayed_and_regular_results_once_and_drop_conflicts() {
        let dir = std::env::temp_dir().join(format!(
            "radar-reports-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let regular =
            MESSAGE.replace("True", "False").replace("123L", "456L").replace("winnerTeamId': 1", "winnerTeamId': 0").replace("killerWeapon': 1", "killerWeapon': 0");
        let conflict = MESSAGE.replace("123L", "789L");
        let long = "x".repeat(70_000);
        std::fs::write(dir.join("python.log"), format!("{long}{MESSAGE}\n{MESSAGE}\n{regular}\n{conflict}\n")).unwrap();
        let other = conflict.replace("42001", "999");
        std::fs::write(dir.join("python_3.log"), format!("{MESSAGE}\r\n{other}\n{conflict}")).unwrap();
        std::fs::write(dir.join("python_test.log"), MESSAGE.replace("123L", "999L")).unwrap();
        let by_id = read(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(by_id.len(), 3);
        assert!(by_id[&789].is_none());
        let r = by_id[&123].as_ref().unwrap();
        assert_eq!((r.win, r.damage, r.kills, r.alive, r.killer_weapon), (Some(true), 42001, 0, false, 1));
        assert_eq!((r.ship_id, r.map_id), (4276041424, 13));
        assert_eq!((r.credits, r.exp, r.elite_xp, r.free_xp, r.crew_xp), (Some(120000), Some(1800), Some(1900), Some(250), None));
        assert_eq!(r.achievements, [(3000000001, 1)]);
        let normal = by_id[&456].as_ref().unwrap();
        assert_eq!((normal.win, normal.alive), (Some(false), true));
    }

    #[test]
    fn reports_ignore_invalid_or_unfinished_results() {
        assert_eq!(parse(&MESSAGE.replace("winnerTeamId': 1", "winnerTeamId': -1")).unwrap().win, None);
        for bad in [
            MESSAGE.replace("winnerTeamId': 1", "winnerTeamId': -2"),
            MESSAGE.replace("typeId': 5", "typeId': 15"),
            MESSAGE.replace("42001", "-1"),
            MESSAGE.replace("42001", "42001, 'damage': 42"),
            MESSAGE.replace("42001", "1 + 2"),
            MESSAGE.replace("123L", "0L"),
            MESSAGE.replace("123L", "18446744073709551616L"),
            MESSAGE.replace("42001", "'42001'"),
            MESSAGE.replace("SysMessagesFactory", "Chat"),
            MESSAGE.split_once(", builder:").unwrap().0.to_string(),
        ] {
            assert!(parse(&bad).is_none());
        }
    }
}
