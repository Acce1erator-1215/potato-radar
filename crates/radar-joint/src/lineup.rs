//! Per-player opening estimates. This is independent of the team forecast and the P13 card.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lineup {
    pub first: Option<Estimate>,
    pub latest: Option<Estimate>,
    pub locked: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    pub frame: u64,
    pub clock_ms: i64,
    pub players: Vec<Player>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub account: u64,
    pub ship: u64,
    pub ally: bool,
    pub probability: f64,
    pub rank: u8,
}

impl Estimate {
    fn valid(&self) -> bool {
        self.clock_ms > 0
            && self.players.len() == 24
            && self.players.iter().enumerate().all(|(i, p)| {
                p.account > 0
                    && p.ship > 0
                    && p.ally == (i < 12)
                    && (0.0..=1.0).contains(&p.probability)
                    && (1..=12).contains(&p.rank)
                    && !self.players[..i]
                        .iter()
                        .any(|q| q.account == p.account || (q.ally == p.ally && q.rank == p.rank))
            })
    }
}

impl Lineup {
    pub fn valid(&self) -> bool {
        if let (Some(first), Some(last)) = (&self.first, &self.latest) {
            if first.frame > last.frame
                || first.clock_ms > last.clock_ms
                || !first
                    .players
                    .iter()
                    .zip(&last.players)
                    .all(|(a, b)| (a.account, a.ship, a.ally) == (b.account, b.ship, b.ally))
            {
                return false;
            }
        }
        (self.first.is_some() || self.latest.is_some())
            && self.first.iter().chain(&self.latest).all(Estimate::valid)
    }

    /// A missing final estimate stays missing. Never promote a first-frame estimate to the last one.
    pub fn current(&self) -> Option<&Estimate> {
        if self.locked {
            return self.latest.as_ref();
        }
        match (&self.first, &self.latest) {
            (Some(a), Some(b)) if b.frame > a.frame => Some(b),
            (Some(a), _) => Some(a),
            _ => self.latest.as_ref(),
        }
    }
}
