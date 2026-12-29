//! A missing model cannot change the displayed chance.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Away {
    pub account: i64,
    pub ally: bool,
    pub from: i64,
    pub to: Option<i64>,
    pub back: bool,
}

impl Away {
    pub fn at(&self, sec: i64) -> bool {
        self.from <= sec && self.to.is_none_or(|end| sec < end)
    }
}

pub fn shift(_away: &[Away], _sec: i64) -> f64 {
    0.0
}

pub fn moved(p: f64, _d: f64) -> f64 {
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_disconnect_is_neutral() {
        let player = Away { account: 1, ally: true, from: 5, to: None, back: false };
        assert!(player.at(200));
        assert_eq!(shift(&[player], 200), 0.0);
        assert_eq!(moved(0.42, 0.3), 0.42);
    }
}
