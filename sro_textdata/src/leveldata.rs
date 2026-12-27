//! `leveldata.txt`: one row per character level, the level first. Column 1 is
//! the EXP needed to advance from that level to the next, which is what the
//! character's EXP within the level fills: row "1 118" is 118 to go from 1 to
//! 2. Differencing consecutive rows instead ends the bar short of the real
//! threshold (level 3 needs 1058, the difference gives 822). Column 2 is the
//! SP cost of raising a mastery to that level (1, 1, 1, 2, 2, 4, ...). Column
//! 5 is the EXP of a monster of that level (24, 47, 71, ...)
//! [V Shard, _RefLevel.GUST_Mob_Exp]; the original server divides the SP of a
//! kill by the killer's row [V original server]. Columns 6 to 8 are the
//! experience to advance from that rank of a job, the same for the three jobs
//! in every row, and -1 from level 8 on: a job has seven ranks.

use std::collections::HashMap;

use crate::{LoadError, Row, Table};

/// One row of `leveldata.txt`, the columns the game uses so far.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["leveldata.txt"], columns = 9)]
pub struct Level {
    #[row(key)]
    pub level: u8,
    pub exp: u64,
    pub mastery_sp: u32,
    #[row(skip = 2)]
    pub mob_exp: Option<u32>,
    pub job_exp: Option<i32>,
}

#[derive(Debug, Clone, Default)]
pub struct LevelData {
    /// level → exp to advance from it.
    pub exp: HashMap<u8, u64>,
    /// mastery level → SP cost of the next one.
    pub mastery_sp: HashMap<u8, u32>,
    /// level → column 5, the EXP of a monster of that level.
    pub mob_exp: HashMap<u8, u32>,
    /// rank of a job → the experience to advance from it.
    pub job_exp: HashMap<u8, u32>,
}

impl LevelData {
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let mut data = LevelData::default();
        for row in Table::<Level>::parse(content)?.into_rows() {
            data.exp.insert(row.level, row.exp);
            data.mastery_sp.insert(row.level, row.mastery_sp);
            if let Some(exp) = row.mob_exp {
                data.mob_exp.insert(row.level, exp);
            }
            if let Some(exp) = row.job_exp.and_then(|exp| u32::try_from(exp).ok()) {
                data.job_exp.insert(row.level, exp);
            }
        }
        Ok(data)
    }

    /// Exp required to advance from `level` to `level + 1`.
    pub fn max_exp(&self, level: u8) -> Option<u64> {
        self.exp.get(&level).copied()
    }

    /// SP cost of raising a mastery from `level` to `level + 1`; the first level is free
    /// [F OpenVSRO, e404152d5: `CGCharSkillBlock::RaiseMastery`].
    pub fn mastery_sp_cost(&self, level: u8) -> Option<u32> {
        match level {
            0 => Some(0),
            _ => self.mastery_sp.get(&level).copied(),
        }
    }

    /// The EXP of a monster of `level` (column 5).
    pub fn mob_exp(&self, level: u8) -> Option<u32> {
        self.mob_exp.get(&level).copied()
    }
}

/// Max HP (from STR) or max MP (from INT) of a character at `level`: the stat
/// times 10, grown by 2 % for each level above the first and truncated. The
/// vSRO server's 0x303D carries exactly this in 363 of 388 captured bodies;
/// the others belong to two characters whose items or buffs add to it
/// [V capture, peer vSRO]. The server sends it in 0x303D, and the client's
/// character select shows it before any 0x303D has arrived.
pub fn max_hp_or_mp(level: u8, stat: u16) -> u32 {
    let growth = 1.02f64.powi(level.max(1) as i32 - 1);
    (growth * stat as f64 * 10.0) as u32
}

#[cfg(test)]
mod test {
    use super::*;

    /// Literal rows from the player's `leveldata.txt`; a row without a level
    /// is an error.
    #[test]
    fn reads_the_exp_and_the_mastery_cost_of_each_level() {
        let rows = "1\t118\t1\t0\t0\t24\t70875\t70875\t70875\t\r\n\
                    6\t5640\t4\t0\t0\t141\t240187500\t240187500\t240187500\t\r\n";
        let data = LevelData::parse(rows).unwrap();
        assert_eq!((data.max_exp(1), data.max_exp(6)), (Some(118), Some(5640)));
        let costs = [0, 1, 5, 6].map(|level| data.mastery_sp_cost(level));
        assert_eq!(costs, [Some(0), Some(1), None, Some(4)]);
        assert_eq!(data.exp.len(), 2);
        assert!(LevelData::parse("x\t1\t1\r\n").is_err());
    }

    /// Columns 5 and 6 of the same rows; a row that ends before them has none.
    #[test]
    fn reads_the_mob_exp_and_the_job_exp_of_each_level() {
        let rows = "1\t118\t1\t0\t0\t24\t70875\t70875\t70875\t\r\n\
                    8\t13160\t6\t0\t0\t188\t-1\t-1\t-1\t\r\n\
                    2\t470\t1\r\n";
        let data = LevelData::parse(rows).unwrap();
        let got = (data.mob_exp(1), data.mob_exp(8), data.mob_exp(2));
        assert_eq!(got, (Some(24), Some(188), None));
        assert_eq!(data.job_exp, HashMap::from([(1, 70875)]));
    }

    /// Captured pairs: the level from `packet_dump/0x3013.log`, the stats and
    /// maxima from the `packet_dump/0x303d.log` body of the same session.
    #[test]
    fn max_hp_or_mp_matches_the_captured_0x303d_bodies() {
        // 2026-08-10/11 session: 0x3013 ref 1907, level 17
        assert_eq!(max_hp_or_mp(17, 36), 494);
        assert_eq!(max_hp_or_mp(17, 84), 1153);
        // 2026-08-11T11:24 session: 0x3013 ref 1908, level 1, 20/20
        assert_eq!(max_hp_or_mp(1, 20), 200);
        // the same session after one stat point: 21 at level 1
        assert_eq!(max_hp_or_mp(1, 21), 210);
        // level 2 with 21: 1.02 · 210 = 214.2, captured as 214
        assert_eq!(max_hp_or_mp(2, 21), 214);
        // 2026-08-16T09:21 session: level 24 with INT 91 is 1434.98, captured
        // as 1434 — truncated, not rounded
        assert_eq!(max_hp_or_mp(24, 91), 1434);
    }

    #[test]
    fn max_hp_or_mp_treats_level_zero_as_level_one() {
        // char-select rows can arrive before a level is known
        assert_eq!(max_hp_or_mp(0, 20), 200);
    }
}
