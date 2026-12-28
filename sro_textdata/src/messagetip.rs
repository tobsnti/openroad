//! The tips that the system window gives now and then (`messagetipdata.txt`).

use crate::Row;

/// The country of a tip that is for the characters of both.
const ANY_COUNTRY: u32 = 3;

/// `service \t id \t country \t from level \t to level \t group \t text`.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["messagetipdata.txt"], columns = 7, service)]
pub struct TipRow {
    #[row(skip = 1)]
    country: u32,
    from_level: u8,
    to_level: u8,
    /// Its key in `texthelp.txt`.
    #[row(skip = 1)]
    pub text: String,
}

impl TipRow {
    /// Whether it is for a character of `country` (0 China, 1 Europe) at `level`
    /// [F OpenVSRO, e404152d5].
    pub fn is_for(&self, country: u32, level: u8) -> bool {
        let levels = self.from_level..=self.to_level;
        (self.country == country || self.country == ANY_COUNTRY) && levels.contains(&level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Table;

    #[test]
    fn a_tip_is_for_a_country_and_some_levels() {
        let file = "1\t1\t3\t1\t40\t0\tBOTH\r\n\
                    1\t2\t0\t20\t90\t1\tCHINA\r\n\
                    0\t3\t3\t1\t90\t1\tNOBODY\r\n";
        let rows = Table::<TipRow>::parse(file).unwrap().into_rows();
        let tips = |country, level| -> Vec<&str> {
            let tips = rows.iter().filter(|tip| tip.is_for(country, level));
            tips.map(|tip| tip.text.as_str()).collect()
        };
        assert_eq!(tips(0, 20), ["BOTH", "CHINA"]);
        assert_eq!(tips(1, 20), ["BOTH"]);
        assert_eq!(tips(0, 41), ["CHINA"]);
    }
}
