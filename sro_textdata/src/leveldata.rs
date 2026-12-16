//! `leveldata.txt`: one row per character level, the level first. Column 1 is
//! the EXP needed to advance from that level to the next, which is what the
//! character's EXP within the level fills: row "1 118" is 118 to go from 1 to
//! 2. Differencing consecutive rows instead ends the bar short of the real
//! threshold (level 3 needs 1058, the difference gives 822). Column 2 is the
//! SP cost of raising a mastery to that level (1, 1, 1, 2, 2, 4, ...). Column
//! 5 is the EXP of a monster of that level (24, 47, 71, ...)
//! [V Shard, _RefLevel.GUST_Mob_Exp]; the original server divides the SP of a
//! kill by the killer's row [V original server]. The caller hands over the
//! file already decoded from UTF-16.

use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct LevelData {
    /// level → exp to advance from it.
    pub exp: HashMap<u8, u64>,
    /// target mastery level → SP cost of the raise.
    pub mastery_sp: HashMap<u8, u32>,
    /// level → column 5, the EXP of a monster of that level.
    pub mob_exp: HashMap<u8, u32>,
}

impl LevelData {
    /// The rows of the file; a line that does not read as one is skipped.
    pub fn parse(content: &str) -> Self {
        let mut data = LevelData::default();
        for line in content.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() < 3 {
                continue;
            }
            let Ok(level) = fields[0].trim_start_matches('\u{feff}').parse::<u8>() else {
                continue;
            };
            if let Ok(exp) = fields[1].parse::<u64>() {
                data.exp.insert(level, exp);
            }
            if let Ok(sp) = fields[2].parse::<u32>() {
                data.mastery_sp.insert(level, sp);
            }
            if let Some(Ok(exp)) = fields.get(5).map(|f| f.parse::<u32>()) {
                data.mob_exp.insert(level, exp);
            }
        }
        data
    }

    /// Exp required to advance from `level` to `level + 1`.
    pub fn max_exp(&self, level: u8) -> Option<u64> {
        self.exp.get(&level).copied()
    }

    /// SP cost of raising a mastery to `target_level`.
    pub fn mastery_sp_cost(&self, target_level: u8) -> Option<u32> {
        self.mastery_sp.get(&target_level).copied()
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

    /// Literal rows from the player's `leveldata.txt`, the first behind the
    /// file's byte-order mark.
    #[test]
    fn reads_the_exp_and_the_mastery_cost_of_each_level() {
        let rows = "\u{feff}1\t118\t1\t0\t0\t24\t70875\t70875\t70875\t\r\n\
                    6\t5640\t4\t0\t0\t141\t240187500\t240187500\t240187500\t\r\n\
                    x\t1\t1\r\n";
        let data = LevelData::parse(rows);
        assert_eq!((data.max_exp(1), data.max_exp(6)), (Some(118), Some(5640)));
        assert_eq!(data.mastery_sp_cost(6), Some(4));
        assert_eq!(data.exp.len(), 2);
    }

    /// Column 5 of the same rows; a row that ends before it has none.
    #[test]
    fn reads_the_mob_exp_of_each_level() {
        let rows = "1\t118\t1\t0\t0\t24\t70875\t70875\t70875\t\r\n\
                    6\t5640\t4\t0\t0\t141\t240187500\t240187500\t240187500\t\r\n\
                    2\t470\t1\r\n";
        let data = LevelData::parse(rows);
        let got = (data.mob_exp(1), data.mob_exp(6), data.mob_exp(2));
        assert_eq!(got, (Some(24), Some(141), None));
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
