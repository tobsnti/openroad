//! What the tooltip says of the set that an item is a piece of
//! `[F OpenVSRO, e404152d5: CIFSlotWithHelp::AppendEquipmentSetHelp]`. The original has a second
//! window for it, beside the one of the item.

use std::ptr;

use bevy::prelude::Color;
use packets::agent::character_data::InventoryItem;
use sro_textdata::setitem::SetGift;

use super::TEXT_COLOR;
use crate::assets::textdata::itemdata::ItemDataRow;
use crate::plugins::net::inventory::{Inventory, EQUIP_SLOT_COUNT};
use crate::plugins::textdata::Tables;

/// The set is told of an item that is at least this rare `[F: CSOItem::IsHighRarity]`.
const RARE: u8 = 3;

const SET_COLOR: Color = Color::srgb_u8(0x6C, 0xE6, 0x75);
const GIVEN_COLOR: Color = Color::srgb_u8(0x00, 0xEE, 0xFF);
const NOT_GIVEN_COLOR: Color = Color::srgb_u8(0x80, 0x80, 0x80);
const NOT_WORN_COLOR: Color = Color::srgb_u8(0x88, 0x88, 0x88);

/// What raises the plus of all pieces of the set.
const PLUS: &str = "reis";

/// The values that sets give: what they are called, and what they are counted in.
const VALUES: [(&str, [(&str, &str); 2]); 2] = [
    (
        PLUS,
        [
            ("PARAM_REINFORCE_ITEM_SET", "Set enforcement"),
            ("PARAM_REINFORCE", "enhancement"),
        ],
    ),
    (
        "rals",
        [
            ("PARAM_RESIST_ALL_SET", "Increase all resistance"),
            ("PARAM_INCREASE", "Increase"),
        ],
    ),
];

/// The pieces of the set of the item `row`, and which of them its owner wears. Then what the set
/// gives for so many, between what it gives for the next fewer and the next more. `None` for an
/// item that is none of several pieces.
pub fn lines(row: &ItemDataRow, own: &Inventory, tables: &Tables) -> Option<Vec<(String, Color)>> {
    let id = row.set_id().filter(|_| row.rarity() >= RARE)?;
    let set = tables.item_sets.get(id)?;
    let slots = tables.item_sets.slots(id).filter(|slots| *slots > 1)?;
    let worn = worn(id, own, tables);
    let name = tables.text_names.name(&set.name).unwrap_or(&set.name);
    let blank = || (String::new(), TEXT_COLOR);
    let heading = format!("{name} ({}/{slots})", worn.len());
    let mut lines = vec![blank(), (heading, SET_COLOR)];

    // There is a set of each country with the same id, and one that is rarer.
    let sort = |row: &ItemDataRow| (row.country(), row.rarity());
    for (piece, slots) in tables.item_sets.pieces(id)? {
        let Some(piece) = tables.item_data.get(piece) else {
            continue;
        };
        if sort(piece) != sort(row) {
            continue;
        }
        let name = piece.name_key().and_then(|key| tables.text_names.name(key));
        let name = name.unwrap_or(piece.code_name());
        lines.extend(slots.iter().map(|slot| {
            let color = match worn.contains(slot) {
                true => TEXT_COLOR,
                false => NOT_WORN_COLOR,
            };
            (name.to_string(), color)
        }));
    }

    let is_given = |pieces: &u8| usize::from(*pieces) <= worn.len();
    let given = set.gifts.keys().filter(|pieces| is_given(pieces)).count();
    for (nth, (pieces, gifts)) in (1..).zip(&set.gifts) {
        if given.abs_diff(nth) > 1 {
            continue;
        }
        let (heading, color) = match nth == given {
            true => (SET_COLOR, GIVEN_COLOR),
            false => (NOT_GIVEN_COLOR, NOT_GIVEN_COLOR),
        };
        lines.extend([blank(), (format!("{name}({pieces})"), heading)]);
        let gifts = gifts.iter().filter_map(|gift| value_line(gift, tables));
        lines.extend(gifts.map(|line| (line, color)));
    }
    Some(lines)
}

fn value_line(gift: &SetGift, tables: &Tables) -> Option<String> {
    let option = tables.magic_options.get(gift.option)?;
    let &(_, texts) = VALUES.iter().find(|(tag, _)| option.is(tag))?;
    let [name, unit] = texts.map(|(key, english)| tables.ui_strings.get_or(key, english));
    Some(format!("{name} : {} {unit}", gift.amount))
}

/// The slots in which a piece of the `set` is worn.
fn worn(set: u32, own: &Inventory, tables: &Tables) -> Vec<u8> {
    let is_of_it = |slot: &u8| {
        let item = own.get(*slot);
        let row = item.and_then(|item| tables.item_data.get(&(item.ref_id as i32)));
        row.and_then(|row| row.set_id()) == Some(set)
    };
    (0..EQUIP_SLOT_COUNT).filter(is_of_it).collect()
}

/// By how much its set raises the plus of an item, which is only of one that its owner wears
/// `[F: CSOItem::UpdateSetBonus]`.
pub fn plus(item: &InventoryItem, row: &ItemDataRow, own: &Inventory, tables: &Tables) -> u8 {
    let mut worn_items = (0..EQUIP_SLOT_COUNT).filter_map(|slot| own.get(slot));
    let is_worn = worn_items.any(|worn| ptr::eq(worn, item));
    let Some(id) = row.set_id().filter(|_| is_worn) else {
        return 0;
    };
    let pieces = worn(id, own, tables).len() as u8;
    let gifts = tables.item_sets.get(id).map(|set| set.gives(pieces));
    let raises = |gift: &&SetGift| {
        let option = tables.magic_options.get(gift.option);
        option.is_some_and(|option| option.is(PLUS))
    };
    let raise = gifts.unwrap_or_default().iter().find(raises);
    raise.map_or(0, |gift| gift.amount as u8)
}

#[cfg(test)]
mod test {
    use sro_textdata::setitem::SetItems;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::names::TextdataNames;
    use crate::assets::textdata::test_row;
    use crate::features::item_sets::ItemSets;
    use crate::plugins::net::inventory::test::equipment;
    use crate::plugins::textdata::{ClientItemData, ClientMagicOptions, ClientTextNames};

    const RING: u32 = 1;
    const EARRING: u32 = 2;
    const NECKLACE: u32 = 3;
    const RARER_RING: u32 = 4;

    /// The jewels of the 11th degree, and what they give `[V PK2]`.
    fn tables() -> Tables {
        let sets =
            "1\t25\tITEM_11_SET_A_ACCESSORY\t\tSN_SET\txxx\t0\t5\t5\t0\t6\t0\t0\t0\t0\t0\t0\t0\t\n";
        let gifts = "1\t5\t2\tMAGIC_11_SET_A_ACCESSORY_2\t389\t1\t1\t0\txxx\t0\txxx\t\n\
             1\t6\t2\tMAGIC_11_SET_A_ACCESSORY_4\t389\t1\t2\t0\txxx\t0\txxx\t\n";
        let jewels = [
            (RING, 3, 3, "Ring"),
            (EARRING, 1, 3, "Earring"),
            (NECKLACE, 2, 3, "Necklace"),
            (RARER_RING, 3, 6, "Rarer ring"),
        ];
        let rows = jewels.map(|(id, sort, rarity, name)| {
            let mut fields = vec![String::from("0"); 161];
            let numbers = [(1, id), (9, 3), (10, 1), (11, 5), (12, sort), (62, 25)];
            for (field, number) in numbers {
                fields[field] = number.to_string();
            }
            (fields[5], fields[15]) = (name.to_uppercase(), rarity.to_string());
            (id as i32, test_row(fields))
        });
        let names = jewels.map(|(.., name)| (name.to_uppercase(), name.to_string()));
        let mut names = TextdataNames(names.into());
        names.0.insert("SN_SET".into(), "Myth".into());
        let items = ItemData(rows.into());
        Tables {
            item_sets: ItemSets::of(&items, SetItems::parse([sets, gifts]).unwrap()),
            item_data: ClientItemData::from_data(items),
            magic_options: ClientMagicOptions::of(&[(389, "MATTR_REINFORCE_ITEM_SET", *b"reis")]),
            text_names: ClientTextNames::from_table(names),
            ..Default::default()
        }
    }

    /// Somebody who wears `jewels` and has a ring in the bag.
    fn wearer(jewels: &[(u8, u32)]) -> Inventory {
        let mut own = Inventory {
            slots: vec![None; 14],
            ..Default::default()
        };
        for (slot, ref_id) in jewels.iter().copied().chain([(13, RING)]) {
            let mut item = equipment(slot, 0);
            item.ref_id = ref_id;
            own.slots[usize::from(slot)] = Some(item);
        }
        own
    }

    #[test]
    fn a_piece_tells_of_its_set_what_is_worn_and_what_it_gives() {
        let tables = tables();
        let ring = tables.item_data.get(&(RING as i32)).unwrap();
        let told = |jewels: &[(u8, u32)]| lines(ring, &wearer(jewels), &tables).unwrap();
        let line = |text: &str, color| (text.to_string(), color);
        let blank = || line("", TEXT_COLOR);

        let expected = [
            blank(),
            line("Myth (1/4)", SET_COLOR),
            line("Ring", NOT_WORN_COLOR),
            line("Ring", NOT_WORN_COLOR),
            line("Earring", NOT_WORN_COLOR),
            line("Necklace", TEXT_COLOR),
            blank(),
            line("Myth(2)", NOT_GIVEN_COLOR),
            line("Set enforcement : 1 enhancement", NOT_GIVEN_COLOR),
        ];
        assert_eq!(told(&[(10, NECKLACE)]), expected);

        let expected = [
            blank(),
            line("Myth (3/4)", SET_COLOR),
            line("Ring", NOT_WORN_COLOR),
            line("Ring", TEXT_COLOR),
            line("Earring", TEXT_COLOR),
            line("Necklace", TEXT_COLOR),
            blank(),
            line("Myth(2)", SET_COLOR),
            line("Set enforcement : 1 enhancement", GIVEN_COLOR),
            blank(),
            line("Myth(4)", NOT_GIVEN_COLOR),
            line("Set enforcement : 2 enhancement", NOT_GIVEN_COLOR),
        ];
        let worn = [(9, EARRING), (10, NECKLACE), (12, RARER_RING)];
        assert_eq!(told(&worn), expected);
    }

    #[test]
    fn a_set_raises_the_plus_of_what_is_worn() {
        let tables = tables();
        let raise = |jewels: &[(u8, u32)], slot| {
            let own = wearer(jewels);
            let item = own.get(slot).unwrap();
            let row = tables.item_data.get(&(item.ref_id as i32)).unwrap();
            plus(item, row, &own, &tables)
        };
        let all = [(9, EARRING), (10, NECKLACE), (11, RING), (12, RARER_RING)];
        assert_eq!(raise(&all[..1], 9), 0);
        assert_eq!(raise(&all[..3], 9), 1);
        assert_eq!(raise(&all, 12), 2);
        // The one in the bag.
        assert_eq!(raise(&all, 13), 0);
    }
}
