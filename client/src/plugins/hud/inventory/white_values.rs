//! The white values of an item as its owner reads them: what they are called, what
//! its roll and its plus make of them, and how good the roll is.
//!
//! Idea: which roll moves which stat is said in the itemdata module, by which the
//! server reckons as well. This says how they look, for the tooltip and for what
//! alchemy changed.

use crate::assets::textdata::itemdata::ItemDataRow;
use crate::plugins::textdata::ClientUiStrings;

/// What a value is written like. As in the original client some are cut off
/// behind the comma and the others are not [F OpenVSRO, e404152d5].
#[derive(Clone, Copy)]
enum Look {
    Whole,
    Tenths,
    Percent,
    /// The itemdata has it in tenths of a percent.
    TenthsOfPercent,
}

impl Look {
    fn of(self, value: f32) -> String {
        match self {
            Look::Whole => format!("{:.0}", value.trunc()),
            Look::Tenths => format!("{value:.1}"),
            Look::Percent => format!("{value:.1} %"),
            Look::TenthsOfPercent => format!("{:.1} %", value / 10.0),
        }
    }
}

/// What the attribute stones call the durability.
pub const DURABILITY: &str = "NATTR_DUR";

/// The white values in the order of the tooltip: what the attribute stones call
/// them, the key and the English text of the label, and the look.
const ORDER: [(&str, &str, &str, Look); 15] = {
    use Look::*;
    [
        ("NATTR_PAR", "PARAM_PR", "Phy. absorption", Percent),
        ("NATTR_MAR", "PARAM_MR", "Mag. absorption", Percent),
        ("NATTR_PA", "PARAM_PA", "Phy. atk. pwr.", Whole),
        ("NATTR_MA", "PARAM_MA", "Mag. atk. pwr.", Whole),
        ("NATTR_PD", "PARAM_PD", "Phy. def. pwr.", Tenths),
        ("NATTR_MD", "PARAM_MD", "Mag. def. pwr.", Tenths),
        ("NATTR_ER", "PARAM_ER", "Parry rate", Whole),
        ("NATTR_BR", "PARAM_BLOCKING", "Blocking rate", Whole),
        (DURABILITY, "PARAM_DUR", "Durability", Whole),
        ("NATTR_HR", "PARAM_HR", "Attack rate", Whole),
        ("NATTR_CRITICAL", "PARAM_CRITICAL", "Critical", Whole),
        (
            "NATTR_PASTR",
            PHY_REINFORCE.0,
            PHY_REINFORCE.1,
            TenthsOfPercent,
        ),
        (
            "NATTR_PDSTR",
            PHY_REINFORCE.0,
            PHY_REINFORCE.1,
            TenthsOfPercent,
        ),
        (
            "NATTR_MAINT",
            MAG_REINFORCE.0,
            MAG_REINFORCE.1,
            TenthsOfPercent,
        ),
        (
            "NATTR_MDINT",
            MAG_REINFORCE.0,
            MAG_REINFORCE.1,
            TenthsOfPercent,
        ),
    ]
};
const PHY_REINFORCE: (&str, &str) = ("PARAM_PHYSICAL_SPECIALIZE", "Phy. reinforce");
const MAG_REINFORCE: (&str, &str) = ("PARAM_MAGICAL_SPECIALIZE", "Mag. reinforce");

pub struct WhiteText {
    /// What the attribute stones call the value.
    pub stone: &'static str,
    pub label: String,
    /// The value, or its least and its most: `12 ~ 14`.
    pub value: String,
    /// How good the roll is, from 0 to 1.
    pub roll: f32,
}

/// The white values of a piece of the kind `row` with `variance` and `plus`.
pub fn white_texts(
    row: &ItemDataRow,
    variance: u64,
    plus: u8,
    ui_strings: &ClientUiStrings,
) -> Vec<WhiteText> {
    let own = row.white_values();
    let texts = ORDER.iter().filter_map(|&(stone, key, fallback, look)| {
        let stats = own.iter().find(|value| value.stone == stone)?.stats;
        let values = stats.iter();
        let values = values.map(|&stat| Some(look.of(row.stat_value(stat, variance, plus)?)));
        let values: Vec<String> = values.collect::<Option<_>>()?;
        Some(WhiteText {
            stone,
            label: ui_strings.get_or(key, fallback).to_owned(),
            value: values.join(" ~ "),
            roll: row.roll(stats[0], variance)?,
        })
    });
    texts.collect()
}

#[cfg(test)]
pub(crate) mod test {
    use crate::assets::textdata::itemdata::ItemData;
    use packets::agent::character_data::EquipmentData;

    /// A piece of armour a vSRO server sent (`packet_dump/0x3013.log:73`, women's
    /// light armour of the first degree on +1, number 1403), and its row. Its values
    /// and those of the other seven worn items make the defence, 25 and 33, and the
    /// parry it sent after it.
    pub(crate) fn armour() -> (ItemData, EquipmentData) {
        let mut fields = vec!["0"; 161];
        let columns = [
            (0, "1"),
            (1, "1403"),
            (9, "3"),
            (10, "1"),
            (11, "2"),
            (12, "4"),
            (63, "44"),
            (64, "53"),
            (65, "2.2"),
            (66, "2.7"),
            (67, "0.4"),
            (68, "5"),
            (69, "7"),
            (76, "3.7"),
            (77, "4.6"),
            (78, "0.6"),
            (82, "46"),
            (83, "57"),
            (84, "78"),
            (85, "95"),
        ];
        for (column, value) in columns {
            fields[column] = value;
        }
        let items = ItemData::parse_shard(&fields.join("\t")).unwrap();
        let armour = EquipmentData {
            opt_level: 1,
            variance: 0x1081_bd42,
            durability: 44,
            mag_params: Vec::new(),
            socket_tag: 1,
            sockets: Vec::new(),
            elixir_tag: 2,
            adv_elixirs: Vec::new(),
        };
        (items, armour)
    }
}
