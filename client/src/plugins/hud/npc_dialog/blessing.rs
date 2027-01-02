//! The blessings of a fortress: buffs that its manager sells to the guild that holds it and to the
//! union of that.
//!
//! Idea: a page of the NPC's window ([`DialogPage::Blessings`]), as [`super::staff`] is one. What
//! there is and what it costs is in the user's data, so the page opens without the server. A line
//! asks the player in its own words first, and a purchase leads back to what the manager offers
//! ([`super::staff::show_page`]) [F OpenVSRO, e404152d5].
//!
//! [`DialogPage::Blessings`]: super::model::DialogPage::Blessings

use packets::agent::siege_request::SiegeAsk;
use sro_textdata::siegefortress::FortressBlessing;

use super::staff::Hire;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::textdata::Tables;

type UiText = (&'static str, &'static str);

/// The line of the manager, and what he says on the page.
pub const BLESSING: UiText = ("UIIT_STT_FORTRESS_BUFF", "Fortress War Blessing Buff");
pub const WHICH: UiText = (
    "UIIT_MSG_FORTRESS_BUFF_SELECT",
    "Which blessing do you want?",
);

const PRICE: UiText = ("UIIT_STT_FORTRESS_BUFF_NAME", "%s (%d gold, %d GP)");

/// The lines of the page of this fortress, in the order of the file, each with what it asks for.
pub fn lines(tables: &Tables, fortress_id: u32) -> Vec<(String, Hire)> {
    let (key, fallback) = PRICE;
    let price = tables.ui_strings.get_or(key, fallback);
    let rows = tables.fortress_blessings.rows().iter();
    let line = |row: &FortressBlessing| {
        let (gold, points) = (format_thousands(row.gold), row.guild_points.to_string());
        let label = format_template(price, &[name(tables, row.skill)?, &gold, &points]);
        let ask = SiegeAsk::BuyBlessing {
            fortress_id,
            blessing: row.id,
        };
        Some((label.clone(), (ask, vec![label])))
    };
    rows.filter(|row| row.fortress_id == fortress_id)
        .filter_map(line)
        .collect()
}

/// A blessing is called like its skill.
fn name(tables: &Tables, skill: u32) -> Option<&str> {
    let skill = tables.skill_data.get(&(skill as i32))?;
    tables.text_names.name(skill.name_key()?)
}

#[cfg(test)]
pub(super) mod test {
    use sro_textdata::names::TextdataNames;
    use sro_textdata::skilldata::SkillData;
    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::{ClientSkillData, ClientTextNames};

    /// Two rows of the user's `refsiegeblessbuff.txt`, one of each of two fortresses, whose skills
    /// have names made up here.
    pub fn blessed(tables: &mut Tables) {
        let rows = "1\t2\t1\t32089\t700000\t1800\r\n1\t5\t6\t32091\t120000\t800\r\n";
        tables.fortress_blessings = Table::parse(rows).expect("rows of the file");
        let named = [(32089, "Wisdom"), (32091, "Haste")];
        let skill = |(id, name): (i32, &str)| {
            let mut skill = vec![String::from("0"); 119];
            skill[62] = format!("SN_{name}");
            (id, test_row(skill))
        };
        tables.skill_data = ClientSkillData::from_data(SkillData(named.map(skill).into()));
        let names = named.map(|(_, name)| (format!("SN_{name}"), name.to_owned()));
        tables.text_names = ClientTextNames::from_table(TextdataNames(names.into()));
    }

    #[test]
    fn a_fortress_sells_its_own_blessings() {
        let mut tables = Tables::default();
        blessed(&mut tables);
        let label = "Haste (120,000 gold, 800 GP)".to_owned();
        let ask = SiegeAsk::BuyBlessing {
            fortress_id: 6,
            blessing: 5,
        };
        let line = (label.clone(), (ask, vec![label]));
        assert_eq!(lines(&tables, 6), [line]);
        assert_eq!(lines(&tables, 3), []);
    }
}
