//! Read-only player observations, attached to one joint prediction packet.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub sequence: u64,
    pub second: i32,
    pub players: Vec<Player>,
    /// Optional, in the same team order. Each difference is signed from that seat's side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening: Option<Vec<Option<f64>>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub account: u64,
    pub ship: u64,
    pub ally: bool,
    pub cumulative: Rating,
    pub engagement: Engagement,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rating {
    pub score: Option<f64>,
    pub at: i32,
    pub quality: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Engagement {
    pub state: State,
    pub round_id: Option<u32>,
    pub start: Option<i32>,
    pub last_contact: Option<i32>,
    pub score: Option<f64>,
    pub at: i32,
    pub quality: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Idle,
    Active,
    Paused,
    Ended,
    Sunk,
    Gap,
}

impl Snapshot {
    /// Fail closed for future data and ambiguous identities, independently of the win forecast.
    pub fn valid(&self) -> bool {
        let time_ok = |s: i32| (0..=self.second).contains(&s);
        let score_ok = |v: Option<f64>| v.is_none_or(|p| (0.0..=100.0).contains(&p));
        self.sequence > 0
            && (0..1200).contains(&self.second)
            && self.players.len() == 24
            && self.opening.as_ref().is_none_or(|values| {
                values.len() == 24 && values.iter().flatten().all(|v| (-100.0..=100.0).contains(v))
            })
            && self.players.iter().enumerate().all(|(i, p)| {
                let e = &p.engagement;
                p.account > 0
                    && p.ship > 0
                    && p.ally == (i < 12)
                    && !self.players[..i].iter().any(|a| a.account == p.account)
                    && time_ok(p.cumulative.at)
                    && score_ok(p.cumulative.score)
                    && time_ok(e.at)
                    && score_ok(e.score)
                    && e.start.is_none_or(time_ok)
                    && e.last_contact.is_none_or(time_ok)
                    && e.start.zip(e.last_contact).is_none_or(|(a, b)| a <= b)
                    && (e.score.is_none()
                        || (e.state == State::Active
                            && e.round_id.is_some()
                            && e.start.is_some()
                            && e.last_contact.is_some()))
            })
    }
}
