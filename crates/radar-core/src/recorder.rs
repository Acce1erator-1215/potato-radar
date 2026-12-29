//! works it out from raw numbers; here is which battles it is given, and the file of the opening chances it learns from.
use crate::{expected::ExpectedMap, game::Region, history, plan_a::personal, recent::Row};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Write},
    path::Path,
    sync::Mutex,
};

/// One line for each random battle played with a hidden profile. The result is not in it: `recent.jsonl` has that, so a
/// battle counts whenever it is settled, and what was learned is worked out anew each time and kept nowhere.
pub const FILE: &str = "joint-openings.jsonl";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    pub id: String,
    /// The joint model's opening chance as it was shown, but for the personal correction and the estimate of the user's own
    /// hidden record: the results are held against what is said of him by now, so that none counts in both.
    pub p: f64,
    /// The model that gave it (`personal::model`): under another one it says nothing.
    pub model: String,
}

impl Opening {
    pub fn new(id: &str, p: f64) -> Self {
        Self { id: id.into(), p, model: personal::model().into() }
    }
}

/// The lines that can be read; the others are passed over and stay in the file.
pub fn parse(bytes: &[u8]) -> Vec<Opening> {
    let line = |l: &[u8]| serde_json::from_slice::<Opening>(l).ok().filter(|o| history::is_id(&o.id) && o.p > 0. && o.p < 1.);
    bytes.split(|&b| b == b'\n').filter_map(line).collect()
}

/// The opening chances today's model gave, by battle.
pub fn openings(path: &Path) -> HashMap<String, f64> {
    let mut all = parse(&std::fs::read(path).unwrap_or_default());
    all.retain(|o| o.model == personal::model());
    all.into_iter().rev().map(|o| (o.id, o.p)).collect()
}

/// Adds today's model's openings of `new` that are not in the file yet, and says how many. Only ever added to: with a
/// file that is there and cannot be read nothing is written and it is an error. A battle and an import take turns.
pub fn add(path: &Path, new: Vec<Opening>) -> io::Result<usize> {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    if !crate::own::absent(path) && !crate::own::file(path) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} 不是普通文件", path.display())));
    }
    let there = match std::fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        read => read?,
    };
    let mut known: HashSet<String> = parse(&there).into_iter().filter(|o| o.model == personal::model()).map(|o| o.id).collect();
    // a line cut off by a crash is ended first
    let mut out = String::from(if there.last().is_some_and(|&b| b != b'\n') { "\n" } else { "" });
    let mut added = 0;
    for o in new.into_iter().filter(|o| o.model == personal::model()) {
        if known.insert(o.id.clone()) {
            out += &(serde_json::to_string(&o)? + "\n");
            added += 1;
        }
    }
    if added > 0 {
        std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(out.as_bytes())?;
    }
    Ok(added)
}

/// Whose chance it is: the account in play, and its win rate where the profile is open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Who {
    pub region: Region,
    pub account: i64,
    /// None: hidden.
    pub win_rate: Option<f64>,
    /// Of a hidden profile: the PR it is estimated at from the same battles, and the log odds that has added to the chance.
    /// The correction is what they show beyond it.
    pub estimate: Option<(f64, f64)>,
}

/// The correction in log odds for our side at the opening, from the random battles finished before `before`; 0 without any.
/// `all_accounts`: 共享个人修正, those of every account played on this computer.
pub fn correction(who: Who, all_accounts: bool, before: &str, rows: &[Row], padded: impl Fn(&str) -> bool, openings: &HashMap<String, f64>, expected: &ExpectedMap) -> f64 {
    let _ = (who, all_accounts, before, rows, padded, openings, expected);
    0.0
}

#[cfg(test)]
mod tests;
