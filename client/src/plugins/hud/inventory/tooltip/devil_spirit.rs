//! What the tooltip says of a devil's spirit
//! `[F OpenVSRO, e404152d5: CIFSlotWithHelp::AppendSpecialEquipmentHelp]`.

use bevy::prelude::Color;
use packets::agent::character_data::{InventoryItem, ItemTypeData};

use super::{blue_line, blue_lines, HEADING_COLOR, MAGIC_COLOR, TEXT_COLOR};
use crate::assets::textdata::itemdata::ItemDataRow;
use crate::features::devil_spirit::DEVIL_SPIRIT;
use crate::plugins::hud::cos::info::rent_text;
use crate::plugins::net::inventory::awake_for;
use crate::plugins::textdata::{ClientTextNames, Tables};

const ADDED_COLOR: Color = Color::srgb_u8(0x6C, 0xE6, 0x75);

const MAGIC_HEADING: (&str, &str) = ("UIIT_STT_NASRUN_MAGIC_OPTION", "Magic option");

/// The heading of each tier of what a spirit gives, and the color of the lines under it.
const TIERS: [((&str, &str), Color); 3] = [
    (("UIIT_STT_NASRUN_BASIC_OPTION", "Basic option"), TEXT_COLOR),
    (
        ("UIIT_STT_NASRUN_ADD_OPTION", "Additional magic option"),
        ADDED_COLOR,
    ),
    (MAGIC_HEADING, MAGIC_COLOR),
];

/// The name of the spirit `row` with this `plus`: that of the highest grade up to it that has
/// one `[F OpenVSRO, e404152d5: CIFSlotWithHelp::AppendItemName]`. `None` for any other item.
pub fn name<'a>(row: &ItemDataRow, plus: u8, names: &'a ClientTextNames) -> Option<&'a str> {
    if row.type_ids() != Some(DEVIL_SPIRIT) {
        return None;
    }
    let key = row.name_key()?;
    let mut grades = (0..=plus).rev();
    grades.find_map(|grade| names.name(&format!("{key}_{grade}")))
}

/// What the spirit `ref_id` gives with its plus and by its own magic options, and how long it is
/// awake. Without an `item`, or for one that sleeps, that is how long it will be.
pub fn lines(
    ref_id: u32,
    row: &ItemDataRow,
    item: Option<&InventoryItem>,
    tables: &Tables,
) -> Vec<(String, Color)> {
    let texts = &tables.ui_strings;
    let options = &tables.magic_options;
    let heading = |(key, english)| (texts.get_or(key, english).to_string(), HEADING_COLOR);
    let blank = || (String::new(), TEXT_COLOR);
    let equipment = item.and_then(|item| match &item.data {
        ItemTypeData::Equipment(equipment) => Some(equipment),
        _ => None,
    });
    let plus = equipment.map_or(0, |equipment| equipment.opt_level);
    let mut lines = Vec::new();

    let gifts = tables.opt_levels.of(ref_id, plus);
    let gifts = gifts.map_or(&[][..], |gifts| gifts.options.as_slice());
    for (tier, (title, color)) in (0..).zip(TIERS) {
        let of_tier = gifts.iter().filter(|gift| gift.tier == tier);
        let of_tier = of_tier.filter_map(|gift| {
            let option = options.get(gift.option)?;
            Some((blue_line(option, gift.amount.into(), texts), color))
        });
        let mut of_tier = of_tier.peekable();
        if of_tier.peek().is_some() {
            lines.push(heading(title));
            lines.extend(of_tier);
            lines.push(blank());
        }
    }

    if let Some(own) = equipment.filter(|equipment| !equipment.mag_params.is_empty()) {
        lines.push(heading(MAGIC_HEADING));
        lines.extend(blue_lines(own, options, texts));
        lines.push(blank());
    }

    lines.push(heading(("UIIT_STT_NASRUN_AWAKE_TIME", "Awaken period.")));
    let time = match item.and_then(awake_for) {
        Some(0) => texts
            .get_or("UIIT_STT_NASRUN_AWAKE_TIMEOVER", "Awaken period is over.")
            .to_string(),
        Some(left) => rent_text(left, texts),
        None => {
            let days = row.param(1).unwrap_or(0) / (24 * 60 * 60);
            format!("{days}{}", texts.get_or("PARAM_DAY", "Day"))
        }
    };
    lines.push((time, TEXT_COLOR));
    lines
}

#[cfg(test)]
mod test {
    use sro_textdata::optlevel::OptLevelTable;

    use super::*;
    use crate::assets::textdata::names::TextdataNames;
    use crate::plugins::net::inventory::test::equipment;
    use crate::plugins::net::inventory::Inventory;
    use crate::plugins::textdata::ClientMagicOptions;

    /// The rows of the red spirit of the mall on +3 `[V PK2]`, which here is item 1.
    fn tables() -> Tables {
        let levels = "1\t4\t1\t3\n";
        let options = "4\t354\t18\t0\txxx\t\n4\t355\t18\t0\txxx\t\n4\t356\t1\t1\txxx\t\n";
        Tables {
            opt_levels: OptLevelTable::parse([levels, options, ""]).unwrap(),
            magic_options: ClientMagicOptions::of(&[
                (354, "MATTR_NASRUN_HPNA", *b"hpna"),
                (355, "MATTR_NASRUN_MPNA", *b"mpna"),
                (356, "MATTR_NASRUN_BLOCKRATE", *b"brna"),
            ]),
            ..Default::default()
        }
    }

    /// The row of a spirit that is awake for 28 days.
    fn spirit() -> ItemDataRow {
        let mut fields = vec![String::from("0"); 161];
        let (t1, t2, t3, t4) = DEVIL_SPIRIT;
        for (column, id) in (9..).zip([t1, t2, t3, t4]) {
            fields[column] = id.to_string();
        }
        (fields[5], fields[118]) = ("SN_SPIRIT".into(), "2419200".into());
        crate::assets::textdata::test_row(fields)
    }

    #[test]
    fn a_spirit_tells_what_it_gives_and_how_long_it_is_awake() {
        let mut bag = Inventory {
            slots: vec![None; 14],
            ..Default::default()
        };
        let mut item = equipment(13, 0);
        let ItemTypeData::Equipment(of_item) = &mut item.data else {
            unreachable!()
        };
        of_item.opt_level = 3;
        bag.slots[13] = Some(item);

        let (row, tables) = (spirit(), tables());
        let told = |bag: &Inventory| {
            let lines = lines(1, &row, bag.get(13), &tables).into_iter();
            lines.map(|(text, _)| text).collect::<Vec<_>>()
        };
        let gives = [
            "Basic option",
            "Max HP 18% increased",
            "Max MP 18% increased",
            "",
            "Additional magic option",
            "Blocking Rate 1% increased",
            "",
            "Awaken period.",
        ];
        let and = |time| gives.into_iter().chain([time]).collect::<Vec<_>>();
        assert_eq!(told(&bag), and("28Day"));
        for (seconds, time) in [
            (90_060, "1Day 1Hour 1Minute"),
            (0, "Awaken period is over."),
        ] {
            bag.set_awake(13, seconds);
            assert_eq!(told(&bag), and(time));
        }
    }

    #[test]
    fn a_spirit_has_the_name_of_its_grade() {
        let grades = ["", "_0", "_3", "_6"];
        let names = grades.map(|grade| (format!("SN_SPIRIT{grade}"), format!("Spirit{grade}")));
        let names = TextdataNames(names.into());
        let names = ClientTextNames::from_table(names);
        for (plus, told) in [
            (0, "Spirit_0"),
            (2, "Spirit_0"),
            (3, "Spirit_3"),
            (10, "Spirit_6"),
        ] {
            assert_eq!(name(&spirit(), plus, &names), Some(told));
        }
    }
}
