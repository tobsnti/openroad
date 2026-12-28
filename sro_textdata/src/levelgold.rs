//! `levelgold.txt`, the gold that the monsters of a level drop, and what a potion asks for by it
//! that takes a level of a skill or a mastery back [F OpenVSRO, e404152d5]: the server takes it,
//! and the client shows it before.

use crate::Row;

/// The least and the most gold of a monster, by its level.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["levelgold.txt"], columns = 3)]
pub struct LevelGold {
    #[row(key)]
    pub level: u8,
    pub least: u32,
}

/// The two kinds of a potion that takes levels back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restoration {
    /// Of the herb dealers: it takes gold as well and keeps a part of the skill points.
    Paid,
    /// Of the item mall and of a quest.
    Free,
}

/// The percent of the skill points that stay away where gold is taken as well.
const KEPT: u32 = 20;

impl Restoration {
    /// The code name of the potion that takes gold.
    pub const PAID: &str = "ITEM_QSP_ALL_POTION_1_01";

    /// The kind of the item `code_name`, if it is such a potion.
    pub fn of(code_name: &str) -> Option<Self> {
        match code_name {
            Self::PAID => Some(Self::Paid),
            "ITEM_MALL_SKILL_RESTORATION_POTION" | "ITEM_QNO_RM_OLDWOMAN_2_02" => Some(Self::Free),
            _ => None,
        }
    }

    /// The skill points that come back for levels that cost `cost`.
    pub fn points(self, cost: u32) -> u32 {
        match self {
            Self::Paid => cost - cost * KEPT / 100,
            Self::Free => cost,
        }
    }

    /// The gold for one level. Its `grade` is the mastery level that the skill asks for there,
    /// or the level that is left of the mastery. `least` is that of [`LevelGold`] for the highest
    /// level that the character had.
    pub fn gold(self, least: u32, grade: u32) -> u64 {
        let base = f64::from(least) / 0.8 * 80.0;
        match self {
            Self::Paid => ((f64::from(grade) / 10.0 + 1.0) * base + 0.5) as u64,
            Self::Free => 0,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// At level 10, where a monster drops 60 gold at least.
    #[test]
    fn a_potion_of_the_mall_takes_nothing_else() {
        let price = |potion: Restoration| (potion.points(7), potion.gold(60, 7));
        assert_eq!(price(Restoration::Paid), (6, 10_200));
        assert_eq!(price(Restoration::Free), (7, 0));
    }
}
