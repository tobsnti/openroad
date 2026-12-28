//! What comes back from a fuse: the `0xB150`/`0xB151` acks, the lines the
//! player reads, and the item the server sends back.
//!
//! Idea: this is the client half of the original's *result presenter* — the
//! routine that decides which lines you see after a fuse. Two things about it
//! shape this module:
//!
//! 1. **The ack carries no deltas.** It says *what* happened (success /
//!    breakdown / failure, off two discriminator bytes) and re-sends the mutated
//!    item. What became of its plus, its durability and its white values exists
//!    only as a diff against the item that was in the slot, which is why the
//!    handler below reads the old item out of [`Inventory`] **before** it stores
//!    the new one.
//! 2. **Every line here is the archive's own**, keyed exactly as the archive
//!    keys it. A code that the archive has no line for is shown as its number
//!    instead of an invented sentence.
//!
//! The visual half of the presenter (the window animation and its sounds) is not
//! built here.

use std::fmt::Display;

use bevy::prelude::*;

use packets::agent::alchemy::{
    AlchemyOutcome, AlchemyReinforceResponse, AlchemyStoneResponse, ALCHEMY_ACTION_CANCEL_ACK,
    ALCHEMY_ERROR_STONE_FAILED,
};
use packets::agent::character_data::{EquipmentData, InventoryItem, ItemTypeData, MagicParam};

use crate::assets::textdata::itemdata::ItemDataRow;
use crate::assets::textdata::magicoption::{mattr_display, MagicOptionRow, ASSIMILATION_GUARD};
use crate::plugins::hud::alchemy::model::{AlchemyState, STONE_SLOTS};
use crate::plugins::hud::alchemy::probability::{is_attribute_stone, is_magic_stone};
use crate::plugins::hud::inventory::white_values::{white_texts, WhiteText};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::{item_name, ClientUiStrings, Tables};

/// A key of `textuisystem.txt` and its English text.
pub type Row = (&'static str, &'static str);

/// The original fills the hole with the new plus, whatever the English says
/// `[F OpenVSRO, 3fd41c714]`.
const MSG_SUCCESS: Row = (
    "UIIT_MSG_REINFORCERR_SUCCESS",
    "Success! Endurability has been changed to [%d].",
);
/// The plain failure.
const MSG_FAIL: Row = (
    "UIIT_MSG_REINFORCERR_FAIL",
    "The alchemy enhancement has failed.",
);
/// A failure that took the last enhancement level.
const MSG_FAIL_OPTLV_ZERO: Row = (
    "UIIT_MSG_REINFORCERR_FAIL_RESULT_OPTLV_ZERO",
    "The enhancement level on the equipment is gone, because the alchemy enhancement failed.",
);
/// `%d` = the new level, `%d` = how far it dropped.
const MSG_FAIL_OPTLV_DOWN: Row = (
    "UIIT_MSG_REINFORCERR_FAIL_RESULT_OPTLV_DOWN",
    "The enhanced level on the equipment has changed to [%d]because the alchemy enhancement failed.(enhanced level %d decreased)",
);
/// `%d` = the new durability, `%d` = how much was lost.
const MSG_FAIL_DURABILITY: Row = (
    "UIIT_MSG_REINFORCERR_FAILDOWN_DURABILITY",
    "The endurability has been changed to [%d]because the alchemy enhancement failed. (Endurability %d reduced)",
);
/// The item is gone.
const MSG_BREAKDOWN: Row = (
    "UIIT_MSG_REINFORCERR_BREAKDOWN",
    "The item has been destroyed because the alchemy enhancement failed.",
);
/// The cancel ack's own line.
pub(super) const MSG_CANCELLED: Row = (
    "UIIT_MSG_ALCHEMY_CANCELED_COMPOUND",
    "Fusing has been cancelled.",
);
/// What a stone changed: the value, the item, and what it was and is. The
/// original names the item first, which the English does not fit.
const MSG_CHANGED: Row = (
    "UIIT_MSG_ALCHEMY_CHANGE_CATTR",
    "[%s]attribute of %s has been changed to [%s].",
);
/// A blue value that a stone gave: the value and the item, in the order that fits the
/// English like [`MSG_CHANGED`].
const MSG_GRANTED: Row = (
    "UIIT_MSG_ALCHEMY_APPEND_ATTR",
    "[%s]attribute has been granted on %s.",
);
/// What a stone changed that it is not for, filled like [`MSG_CHANGED`].
const MSG_ASSIMILATED: Row = (
    "UIIT_MSG_ALCHEMY_ATTR_ASSIMILATION",
    "[Attribute Assimilation][%s]attribute of %s has been changed to [%s].",
);
/// A stone would have done so, but for a blue value that guards against it.
const MSG_GUARDED: Row = (
    "UIIT_MSG_ALCHEMY_ASSIMILATION_PREVENTION_SUCCESS",
    "Property Assimilation has been prevented.",
);
/// A stone that took and changed nothing that can be read.
const MSG_FUSED: Row = ("UIIT_MSG_ENCHANT_SUCCEED", "Fusing is successful.");
/// A stone that did not take.
pub(super) const MSG_NOT_FUSED: Row = ("UIIT_MSG_ENCHANT_FAILED", "Fusing has failed.");

/// The original's line for a code that a fuse is refused with, or `None` for one
/// it has none for `[F OpenVSRO, 3fd41c714]`.
pub fn refusal(code: u16) -> Option<Row> {
    let row = match code {
        // The item can have no more blue values. The original says nothing; this is
        // its line for an avatar that is full.
        2 => (
            "UIIT_MSG_AVATAR_MAGICOPTION_ADD_ERORR",
            "Additional magic options cannot be granted.",
        ),
        0x5406 => (
            "UIIT_MSG_REINFORCERR_TARGET_EQUIP_NOT_LOADED",
            "Cannot reinforce because an equipment item is missing.",
        ),
        0x5407 => (
            "UIIT_MSG_REINFORCERR_RECIPE_NOT_LOADED",
            "Cannot reinforce without Elixir.",
        ),
        0x5408 => (
            "UIIT_MSG_REINFORCERR_ONLY_EQUIPITEM_CAN_BE_REINFORCED",
            "Items that are not equipments can not be reinforced.",
        ),
        0x5409 => (
            "UIIT_MSG_REINFORCERR_RECIPE_MISMATCH",
            "Cannot use a Elixir that is different from equipment's type.",
        ),
        0x540A => (
            "UIIT_MSG_REINFORCERR_EQUIPCLASS_MISMATCH_PROB_UP",
            "The level of the powder of luck and the equipment is different.",
        ),
        0x540F => (
            "UIIT_MSG_REINFORCERR_TARGETEQUIP_CANT_BE_REINFORCED",
            "The selected equiptment cannot be reinforced.",
        ),
        0x5410 => (
            "UIIT_MSG_REINFORCERR_IS_NOT_REINFORCE_STUFF",
            "The selected item is not usable for equipment enhancement.",
        ),
        0x5412 => (
            "UIIT_MSG_REINFORCERR_STUFF_CANT_BE_LOADED_MULTIPLE_TIME",
            "Cannot put the item because the same one already exsists.",
        ),
        0x5413 => (
            "UIIT_MSG_REINFORCERR_NO_ITEM_LOADED",
            "Cannot reinforce without the specified item.",
        ),
        0x5414 => (
            "UIIT_MSG_REINFORCERR_INVALID_ITEM_SLOT",
            "Cannot reinforce because the item is wrong.",
        ),
        0x5421 => (
            "UIIT_MSG_ENCHANT_EQUIPCLASS_MISMATCH",
            "The degree does not match the corresponding item.",
        ),
        0x5422 => (
            "UIIT_MSG_STRGERR_MAGICSTONE2_MAX",
            "The maximum value that this stat can increase to is 6.",
        ),
        0x5424 => (
            "UIIT_MSG_STRGERR_ASTRAL",
            "Can only be used when number of astral is lower than immortal.",
        ),
        0x5425 => (
            "UIIT_MSG_TC_ERROR_ENCHANT_HONOR_ITEM",
            "This is not an honor item. Available Repair Frequency magic option can only be \
             enchanted on an honor item.",
        ),
        ALCHEMY_ERROR_STONE_FAILED => MSG_NOT_FUSED,
        _ => return None,
    };
    Some(row)
}

fn equipment(item: &InventoryItem) -> Option<&EquipmentData> {
    match &item.data {
        ItemTypeData::Equipment(equipment) => Some(equipment),
        _ => None,
    }
}

/// A shipped template with its holes, all `%d` or all `%s`, filled left to right.
pub fn fill(ui_strings: &ClientUiStrings, (key, fallback): Row, values: &[&dyn Display]) -> String {
    let template = ui_strings.get_or(key, fallback).to_string();
    values.iter().fold(template, |line, value| {
        let hole = if line.contains("%s") { "%s" } else { "%d" };
        line.replacen(hole, &value.to_string(), 1)
    })
}

/// What an elixir did, from the outcome on the wire and from what the equipment
/// was and is. A failure can take of its plus and of its durability at once.
fn elixir_lines(
    ui_strings: &ClientUiStrings,
    outcome: AlchemyOutcome,
    before: Option<&EquipmentData>,
    after: Option<&EquipmentData>,
) -> Vec<String> {
    let line = |row: Row, values: &[&dyn Display]| fill(ui_strings, row, values);
    match (outcome, before, after) {
        (AlchemyOutcome::Breakdown, ..) => vec![line(MSG_BREAKDOWN, &[])],
        (AlchemyOutcome::Success, _, Some(after)) => vec![line(MSG_SUCCESS, &[&after.opt_level])],
        // the record did not parse: say the outcome, not a made-up number
        (AlchemyOutcome::Success, _, None) => vec![line(MSG_SUCCESS, &[&"?"])],
        (AlchemyOutcome::Failure, Some(before), Some(after)) => {
            let mut lines = Vec::new();
            if after.opt_level < before.opt_level {
                let lost = before.opt_level - after.opt_level;
                lines.push(match after.opt_level {
                    0 => line(MSG_FAIL_OPTLV_ZERO, &[]),
                    plus => line(MSG_FAIL_OPTLV_DOWN, &[&plus, &lost]),
                });
            }
            if after.durability < before.durability {
                let lost = before.durability - after.durability;
                lines.push(line(MSG_FAIL_DURABILITY, &[&after.durability, &lost]));
            }
            if lines.is_empty() {
                lines.push(line(MSG_FAIL, &[]));
            }
            lines
        }
        (AlchemyOutcome::Failure, ..) => vec![line(MSG_FAIL, &[])],
    }
}

/// The blue values that differ, each with its amount before and after, 0 for one that is
/// not there: first those that were there, then the new ones.
fn blue_changes<'a>(
    tables: &'a Tables,
    before: Option<&EquipmentData>,
    after: Option<&EquipmentData>,
) -> Vec<(&'a MagicOptionRow, u32, u32)> {
    let blue = |of: Option<&EquipmentData>| of.map_or(vec![], |of| of.mag_params.clone());
    let (had, has) = (blue(before), blue(after));
    let amount = |values: &[MagicParam], kind| {
        let value = values.iter().find(|value| value.kind == kind);
        value.map_or(0, |value| value.value)
    };
    let new = has.iter().filter(|value| amount(&had, value.kind) == 0);
    let kinds = had.iter().chain(new).map(|value| value.kind);
    kinds
        .map(|kind| (kind, amount(&had, kind), amount(&has, kind)))
        .filter(|(_, old, new)| old != new)
        .filter_map(|(kind, old, new)| Some((tables.magic_options.get(kind)?, old, new)))
        .collect()
}

/// What the `stone` that took did to the item `ref_id`: each value that it changed or
/// gave, or that it took if there is none. What it is not for was assimilated
/// [F OpenVSRO, e404152d5].
fn stone_lines(
    tables: &Tables,
    stone: Option<&ItemDataRow>,
    ref_id: u32,
    before: Option<&EquipmentData>,
    after: Option<&EquipmentData>,
) -> Vec<String> {
    let ui_strings = &tables.ui_strings;
    let texts = |equipment: Option<&EquipmentData>| -> Vec<WhiteText> {
        let kind = tables.item_data.get(&(ref_id as i32)).zip(equipment);
        kind.map_or_else(Vec::new, |(row, equipment)| {
            white_texts(row, equipment.variance, equipment.opt_level, ui_strings)
        })
    };
    let name = item_name(&tables.item_data, &tables.text_names, ref_id);
    // an attribute stone names the white value that it is for, a magic stone the blue one
    let named = stone.and_then(|stone| stone.param_desc(1));
    let changed = |is_named: bool, label: &str, change: &str| {
        let row = if is_named {
            MSG_CHANGED
        } else {
            MSG_ASSIMILATED
        };
        fill(ui_strings, row, &[&label, &name, &change])
    };
    let mut lines: Vec<String> = texts(before)
        .into_iter()
        .zip(texts(after))
        .filter(|(before, after)| before.value != after.value)
        .map(|(before, after)| {
            let change = format!("{} -> {}", before.value, after.value);
            let is_named = named.is_none_or(|named| after.stone == named);
            changed(is_named, &after.label, &change)
        })
        .collect();
    for (option, old, new) in blue_changes(tables, before, after) {
        lines.push(if old == 0 {
            fill(ui_strings, MSG_GRANTED, &[&option.format(new), &name])
        } else if option.is(ASSIMILATION_GUARD) && new < old {
            fill(ui_strings, MSG_GUARDED, &[])
        } else {
            // that of a set, too
            let is_named = named.is_none_or(|named| option.codename.starts_with(named));
            let label = mattr_display(&option.codename);
            changed(is_named, &label, &amounts(option, old, new))
        });
    }
    if lines.is_empty() {
        lines.push(fill(ui_strings, MSG_FUSED, &[]));
    }
    lines
}

/// How much there was of a blue value and is now.
fn amounts(option: &MagicOptionRow, old: u32, new: u32) -> String {
    let unit = if option.is_percent() { "%" } else { "" };
    format!("{old}{unit} -> {new}{unit}")
}

/// What an elixir used up of the blue values that help it. The original does not tell.
fn help_lines(
    tables: &Tables,
    ref_id: u32,
    before: Option<&EquipmentData>,
    after: &EquipmentData,
) -> Vec<String> {
    let name = item_name(&tables.item_data, &tables.text_names, ref_id);
    let changes = blue_changes(tables, before, Some(after)).into_iter();
    changes
        .filter(|(_, old, new)| new < old)
        .map(|(option, old, new)| {
            let label = mattr_display(&option.codename);
            let change = amounts(option, old, new);
            fill(&tables.ui_strings, MSG_CHANGED, &[&label, &name, &change])
        })
        .collect()
}

/// Apply one decoded fuse ack: say what happened and store the item the server
/// sent. The page keeps what lies on it: what is used up leaves the bag, and with
/// it the page (`model::release_what_left`).
fn apply_ack(
    ack: &AlchemyReinforceResponse,
    by_stone: bool,
    state: &mut AlchemyState,
    inventory: &mut Inventory,
    tables: &Tables,
    log: &mut SystemMessageLog,
) {
    let ui_strings = &tables.ui_strings;
    state.pending = false;
    if let Some(code) = ack.error_code {
        let line = refusal(code).map(|row| fill(ui_strings, row, &[]));
        log.tell(line.unwrap_or_else(|| {
            warn!("alchemy: fuse refused with {code:#06x}, which has no text");
            format!("{} (code {code:#06x})", fill(ui_strings, MSG_FAIL, &[]))
        }));
        return;
    }
    let Some((outcome, slot)) = ack.outcome else {
        if ack.action == Some(ALCHEMY_ACTION_CANCEL_ACK) {
            log.tell(fill(ui_strings, MSG_CANCELLED, &[]));
        }
        return;
    };
    // the old item must be read before the new one replaces it
    let old = inventory.get(slot).cloned();
    let before = old.as_ref().and_then(equipment);
    let item = ack.item(&tables.item_data);
    let after = item.as_ref().and_then(equipment);
    let ref_id = item.as_ref().map_or(0, |item| item.ref_id);
    let lines = match (by_stone, outcome) {
        (false, _) => {
            let mut lines = elixir_lines(ui_strings, outcome, before, after);
            lines.extend(after.map_or(vec![], |after| help_lines(tables, ref_id, before, after)));
            lines
        }
        (true, AlchemyOutcome::Success) => {
            // the stone leaves the bag after this
            let on_page = (1..=STONE_SLOTS).filter_map(|index| {
                let item = inventory.get(state.slot(index)?)?;
                tables.item_data.get(&(item.ref_id as i32))
            });
            let mut stones = on_page.filter(|row| is_magic_stone(row) || is_attribute_stone(row));
            stone_lines(tables, stones.next(), ref_id, before, after)
        }
        (true, _) => vec![fill(ui_strings, MSG_NOT_FUSED, &[])],
    };
    for line in lines {
        log.tell(line);
    }
    match (outcome, item) {
        (AlchemyOutcome::Breakdown, _) => {
            inventory.take_slot(slot);
        }
        // the server's copy is authoritative, which is the reason nothing is
        // predicted before the ack arrives
        (_, Some(item)) => inventory.gain_item(item),
        (_, None) => {
            warn!("alchemy: the item record did not parse, inventory slot {slot} is stale")
        }
    }
}

/// `0xB150` (Equip Enhance) and `0xB151` (Att.Grant) in one system: the bodies
/// differ by one byte.
pub fn apply_fuse_response(
    mut reinforce: MessageReader<AlchemyReinforceResponse>,
    mut stone: MessageReader<AlchemyStoneResponse>,
    mut state: ResMut<AlchemyState>,
    mut inventories: Query<&mut Inventory, With<Player>>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
) {
    // The bag is a component on the player entity, not a resource; before the
    // world scene has one there is nothing to fuse into either.
    let Ok(mut inventory) = inventories.single_mut() else {
        return;
    };
    let elixirs = reinforce.read().map(|ack| (ack, false));
    let stones = stone.read().map(|ack| (&ack.0, true));
    for (ack, by_stone) in elixirs.chain(stones) {
        apply_ack(ack, by_stone, &mut state, &mut inventory, &tables, &mut log);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::itemdata::with_roll;
    use crate::plugins::hud::alchemy::model::{release_what_left, EQUIP_SLOT};
    use crate::plugins::hud::alchemy::ui::test::fixture;
    use crate::plugins::hud::inventory::white_values::test::armour;
    use crate::plugins::textdata::{ClientItemData, ClientMagicOptions};
    use packets::agent::character_data::RentInfo;

    fn piece(opt_level: u8, durability: u32) -> Option<EquipmentData> {
        let armour = armour().1;
        Some(EquipmentData {
            opt_level,
            durability,
            ..armour
        })
    }

    fn lines(
        outcome: AlchemyOutcome,
        before: Option<EquipmentData>,
        after: Option<EquipmentData>,
    ) -> Vec<String> {
        let strings = ClientUiStrings::default();
        elixir_lines(&strings, outcome, before.as_ref(), after.as_ref())
    }

    /// Success reports the new plus, off the item that came back.
    #[test]
    fn success_reports_the_new_plus() {
        let success = AlchemyOutcome::Success;
        assert_eq!(
            lines(success, piece(3, 40), piece(4, 55)),
            ["Success! Endurability has been changed to [4]."]
        );
        // no parsable record: the outcome still reads, the number does not lie
        assert_eq!(
            lines(success, piece(3, 40), None),
            ["Success! Endurability has been changed to [?]."]
        );
    }

    /// Which failure lines show is decided by the item diff, because the ack
    /// states no deltas.
    #[test]
    fn a_failure_tells_all_that_it_took() {
        let failure = AlchemyOutcome::Failure;
        let gone = "The enhancement level on the equipment is gone, because the alchemy \
                    enhancement failed.";
        let down = "The enhanced level on the equipment has changed to [3]because the alchemy \
                    enhancement failed.(enhanced level 2 decreased)";
        let worn = "The endurability has been changed to [31]because the alchemy enhancement \
                    failed. (Endurability 9 reduced)";
        assert_eq!(lines(failure, piece(1, 40), piece(0, 40)), [gone]);
        assert_eq!(lines(failure, piece(5, 40), piece(3, 40)), [down]);
        assert_eq!(lines(failure, piece(5, 40), piece(5, 31)), [worn]);
        assert_eq!(lines(failure, piece(5, 40), piece(3, 31)), [down, worn]);
        // nothing measurable changed, or the item did not parse
        for (before, after) in [
            (piece(5, 40), piece(5, 40)),
            (piece(5, 40), None),
            (None, piece(5, 40)),
        ] {
            assert_eq!(
                lines(failure, before, after),
                ["The alchemy enhancement has failed."]
            );
        }
    }

    /// A breakdown needs no item at all — the record is absent by layout, so the
    /// line must not depend on it.
    #[test]
    fn breakdown_needs_no_item() {
        let expected = ["The item has been destroyed because the alchemy enhancement failed."];
        let breakdown = AlchemyOutcome::Breakdown;
        assert_eq!(lines(breakdown, piece(5, 40), None), expected);
        assert_eq!(lines(breakdown, None, None), expected);
    }

    /// An app with armour in slot 13 of the bag and a stone in 14, both on the page,
    /// and a fuse that is out.
    fn app_with_a_fuse() -> App {
        let (items, armour) = armour();
        let mut slots = vec![None; 45];
        slots[13] = Some(InventoryItem {
            slot: 13,
            rent: RentInfo::default(),
            ref_id: 1403,
            data: ItemTypeData::Equipment(armour),
        });
        slots[14] = Some(InventoryItem {
            slot: 14,
            rent: RentInfo::default(),
            ref_id: 5,
            data: ItemTypeData::Expendable {
                stack_count: 1,
                assimilation_prob: None,
                mag_params: vec![],
            },
        });
        let mut state = AlchemyState::default();
        state.pending = true;
        state.place(EQUIP_SLOT, 13);
        state.place(1, 14);
        let mut app = App::new();
        app.add_message::<AlchemyReinforceResponse>()
            .add_message::<AlchemyStoneResponse>()
            .init_resource::<SystemMessageLog>()
            .insert_resource(state)
            .insert_resource(Tables {
                item_data: ClientItemData::from_data(items),
                magic_options: fixture::magic_options(),
                ..default()
            })
            .add_systems(Update, (apply_fuse_response, release_what_left).chain());
        app.world_mut().spawn((
            Player,
            Inventory {
                slots,
                avatar_slots: vec![None; 5],
                gold: 0,
            },
        ));
        app
    }

    fn told(app: &App) -> Vec<&str> {
        let log = app.world().resource::<SystemMessageLog>();
        log.iter().map(|line| line.text.as_str()).collect()
    }

    fn page(app: &App) -> [Option<u8>; 2] {
        let state = app.world().resource::<AlchemyState>();
        [EQUIP_SLOT, 1].map(|index| state.slot(index))
    }

    /// A stone took, and the armour is now what `change` makes of it.
    fn a_stone_took(app: &mut App, change: impl FnOnce(&mut EquipmentData)) -> InventoryItem {
        let mut made = bag(app).get(13).unwrap().clone();
        let ItemTypeData::Equipment(equipment) = &mut made.data else {
            unreachable!("armour is equipment");
        };
        change(equipment);
        let item_data = &app.world().resource::<Tables>().item_data;
        let ack = AlchemyReinforceResponse::fused(true, &made, item_data).unwrap();
        app.world_mut().write_message(AlchemyStoneResponse(ack));
        app.update();
        made
    }

    fn bag(app: &mut App) -> Mut<'_, Inventory> {
        let world = app.world_mut();
        let mut hers = world.query_filtered::<Entity, With<Player>>();
        let hers = hers.single(world).unwrap();
        world.get_mut(hers).unwrap()
    }

    /// The player reads which value the stone changed, the bag has the item it made,
    /// and what is still in the bag stays on the page for the next fuse.
    #[test]
    fn a_stone_tells_which_value_it_changed() {
        let mut app = app_with_a_fuse();
        let made = a_stone_took(&mut app, |armour| {
            armour.variance = with_roll(armour.variance, 3, 31);
        });
        assert_eq!(
            told(&app),
            ["[Phy. def. pwr.]attribute of #1403 has been changed to [2.6 -> 3.1]."]
        );
        assert_eq!(bag(&mut app).get(13), Some(&made));
        assert!(!app.world().resource::<AlchemyState>().pending);
        assert_eq!(page(&app), [Some(13), Some(14)]);

        // the stone was the last of its stack
        bag(&mut app).take_slot(14);
        app.update();
        assert_eq!(page(&app), [Some(13), None]);
    }

    /// A blue value is granted once, and then a stone changes how much of it there is.
    #[test]
    fn a_magic_stone_tells_which_value_it_gave() {
        let mut app = app_with_a_fuse();
        for value in [2, 3, 3] {
            a_stone_took(&mut app, |armour| {
                armour.mag_params = vec![MagicParam { kind: 11, value }];
            });
        }
        assert_eq!(
            told(&app),
            [
                "[STR +2]attribute has been granted on #1403.",
                "[STR]attribute of #1403 has been changed to [2 -> 3].",
                "Fusing is successful."
            ]
        );
    }

    /// [`app_with_a_fuse`] of a stone for STR, whose armour has these blue values.
    fn app_with_blue(values: &[(u32, u32)]) -> App {
        let mut app = app_with_a_fuse();
        let (mut items, _) = armour();
        items.0.insert(5, fixture::magic_stone());
        let mut tables = app.world_mut().resource_mut::<Tables>();
        tables.item_data = ClientItemData::from_data(items);
        tables.magic_options = ClientMagicOptions::of(&[
            (11, "MATTR_STR", *b"\0str"),
            (12, "MATTR_INT", *b"\0int"),
            (59, "MATTR_LUCK", *b"luck"),
            (377, "MATTR_APE", *b"\0ape"),
        ]);
        let mut armour = bag(&mut app).get(13).unwrap().clone();
        let ItemTypeData::Equipment(equipment) = &mut armour.data else {
            unreachable!("armour is equipment");
        };
        equipment.mag_params = blue(values);
        bag(&mut app).gain_item(armour);
        app
    }

    fn blue(values: &[(u32, u32)]) -> Vec<MagicParam> {
        let values = values.iter().copied();
        let values = values.map(|(kind, value)| MagicParam { kind, value });
        values.collect()
    }

    /// What the stone is not for is told apart, and so is what kept it from changing more.
    #[test]
    fn a_stone_tells_what_it_assimilated() {
        let mut app = app_with_blue(&[(11, 2), (12, 3), (377, 1)]);
        a_stone_took(&mut app, |armour| {
            armour.variance = with_roll(armour.variance, 3, 31);
            armour.mag_params = blue(&[(11, 4), (12, 1), (377, 1)]);
        });
        a_stone_took(&mut app, |armour| {
            armour.mag_params = blue(&[(11, 5), (12, 1)]);
        });
        let expected = [
            "[Attribute Assimilation][Phy. def. pwr.]attribute of #1403 has been changed to \
             [2.6 -> 3.1].",
            "[STR]attribute of #1403 has been changed to [2 -> 4].",
            "[Attribute Assimilation][INT]attribute of #1403 has been changed to [3 -> 1].",
            "[STR]attribute of #1403 has been changed to [4 -> 5].",
            "Property Assimilation has been prevented.",
        ];
        assert_eq!(told(&app), expected);
    }

    #[test]
    fn an_elixir_tells_what_it_used_up() {
        let mut app = app_with_blue(&[(11, 2), (59, 1)]);
        let mut made = bag(&mut app).get(13).unwrap().clone();
        let ItemTypeData::Equipment(equipment) = &mut made.data else {
            unreachable!("armour is equipment");
        };
        (equipment.opt_level, equipment.mag_params) = (2, blue(&[(11, 2)]));
        let item_data = &app.world().resource::<Tables>().item_data;
        let ack = AlchemyReinforceResponse::fused(true, &made, item_data).unwrap();
        app.world_mut().write_message(ack);
        app.update();
        let expected = [
            "Success! Endurability has been changed to [2].",
            "[Lucky]attribute of #1403 has been changed to [1 -> 0].",
        ];
        assert_eq!(told(&app), expected);
    }

    /// A refusal is told with the original's line for its code, one without a line
    /// with the number, and the page can be fused again at once.
    #[test]
    fn a_refusal_says_why() {
        let mut app = app_with_a_fuse();
        for code in [0x5421, 0x5499] {
            let refused = AlchemyReinforceResponse::refused(code);
            app.world_mut().write_message(AlchemyStoneResponse(refused));
        }
        app.update();
        assert_eq!(
            told(&app),
            [
                "The degree does not match the corresponding item.",
                "The alchemy enhancement has failed. (code 0x5499)"
            ]
        );
        assert!(!app.world().resource::<AlchemyState>().pending);
        assert_eq!(page(&app), [Some(13), Some(14)]);
    }

    /// The presenter is a HUD system: it writes system messages and reads the box's
    /// page state, so it belongs behind the world-scene gate like the rest of the
    /// module.
    ///
    /// The lines are counted **after** the comment lines are dropped. A plain
    /// `contains` is satisfied by a commented-out registration, which is exactly
    /// the shape a careless edit leaves behind.
    #[test]
    fn the_fuse_ack_system_is_gated_on_the_world_scene() {
        let live = |needle: &str| {
            include_str!("mod.rs")
                .lines()
                .map(str::trim)
                .filter(|line| !line.starts_with("//"))
                .filter(|line| line.contains(needle))
                .count()
        };
        assert_eq!(
            live("outcome::apply_fuse_response"),
            1,
            "the presenter is not registered on a live line"
        );
        assert_eq!(
            live("super::hud_scenes"),
            1,
            "the module's Update systems are not scene-gated"
        );
    }
}
