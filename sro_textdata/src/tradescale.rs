//! How many stars the goods of a trader have [F OpenVSRO, e404152d5]. `maxtradescaledata.txt`
//! has a number per row: the most that goods count without a star, with one, with two and so on.
//! What they count goes by the gold that the monsters of the trader's level drop.

use std::collections::HashMap;

use crate::{LoadError, Row, Table};

#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["maxtradescaledata.txt"], columns = 1)]
pub struct TradeScaleStep {
    pub most: u32,
}

/// The least and the most gold of a monster, by its level.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["levelgold.txt"], columns = 3)]
pub struct LevelGold {
    #[row(key)]
    pub level: u8,
    pub least: u32,
}

#[derive(Debug, Clone, Default)]
pub struct TradeScale {
    steps: Vec<u32>,
    /// level → the least gold of its monsters.
    gold: HashMap<u8, u32>,
}

impl TradeScale {
    pub fn parse(steps: &str, gold: &str) -> Result<Self, LoadError> {
        let steps = Table::<TradeScaleStep>::parse(steps)?.into_rows();
        let gold = Table::<LevelGold>::parse(gold)?.into_rows();
        Ok(Self {
            steps: steps.into_iter().map(|step| step.most).collect(),
            gold: gold.into_iter().map(|row| (row.level, row.least)).collect(),
        })
    }

    /// The most pieces that have this many `stars`, for a trader whose highest level was
    /// `level`. A transport of a rare kind has a third more.
    pub fn pieces(&self, stars: usize, level: u8, is_rare: bool) -> Option<u64> {
        let most = self.steps.get(stars)?;
        let load = self.gold.get(&level)? * 10 / 8;
        let thirds = if is_rare { 4 } else { 3 };
        let above = u64::from(most + 1) * u64::from(load) * thirds;
        Some(above.saturating_sub(1) / (348 * 3))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// 367 pieces count 510 at level 50, and 489 on a rare transport: `348 * 367 / 250` and
    /// three quarters of `348 * 489 / 250`. One more piece counts 512 or 511.
    #[test]
    fn a_star_has_room_for_so_many_pieces() {
        let steps = "0\r\n510\r\n918\r\n";
        let scale = TradeScale::parse(steps, "50\t200\t400\r\n").unwrap();
        assert_eq!(scale.pieces(1, 50, false), Some(367));
        assert_eq!(scale.pieces(1, 50, true), Some(489));
        assert_eq!(scale.pieces(2, 50, false), Some(660));
        assert_eq!(scale.pieces(3, 50, false), None);
        assert_eq!(scale.pieces(1, 51, false), None);
    }
}
