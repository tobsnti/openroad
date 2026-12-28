//! How much of an item is worn down, and what that changes: a worn item that is
//! broken stays in its slot and counts for nothing [F OpenVSRO, e404152d5].
//!
//! Idea: an item keeps what is gone of its durability ([`Item::wear`]) and not
//! what is left, so a new item needs no itemdata. [`set_wear`] changes it, as the
//! values of the character who wears the item hang on it. Besides, [`weaken`]
//! takes a part of the durability for good, and breaks nothing by it.

use packets::agent::inventory::InventoryItemDurabilityUpdate;
use packets::Packet;
use sro_textdata::itemdata::{ItemDataRow, StatRange};
use sro_textdata::magicoption::{most_durability, NOT_REPARABLE};

use crate::blue;
use crate::refdata::RefData;
use crate::store::{Item, BAG_START};
use crate::values;
use crate::world::World;

/// The durability of `item` when nothing wore it down: what its variance makes of
/// that of its kind, cut off behind the comma, as the vSRO server sent it (2205 of
/// 2358 worn items without a variance and 10 of 13 with one, the rest worn below
/// it) [V capture, peer vSRO]. Blue values raise it by some percent, and what it lost for
/// good lowers it by some.
pub(crate) fn most(item: &Item, refdata: &RefData) -> u32 {
    let row = refdata.item(item.ref_id);
    let whole = row.and_then(|row| row.stat_value(StatRange::Durability, item.variance, item.plus));
    let raised = blue::durability(item, refdata) - i64::from(item.max_durability_cut);
    most_durability(whole.unwrap_or(0.0), raised)
}

/// What is left of the durability of `item`.
pub(crate) fn left(item: &Item, refdata: &RefData) -> u32 {
    most(item, refdata).saturating_sub(item.wear)
}

/// `item` loses `percent` more of the durability of its kind for good, 99 at most
/// in all. An item that never had a durability loses none [F OpenVSRO, 3fd41c714].
pub(crate) fn weaken(item: &mut Item, percent: u8, refdata: &RefData) {
    if most(item, refdata) > 0 {
        keep_left(item, refdata, |item| {
            item.max_durability_cut = item.max_durability_cut.saturating_add(percent).min(99);
        });
    }
}

/// `change` changes how much durability `item` can have. What is left of it stays,
/// but is no more than it can have now [F OpenVSRO, 3fd41c714].
pub(crate) fn keep_left(item: &mut Item, refdata: &RefData, change: impl FnOnce(&mut Item)) {
    let left = left(item, refdata);
    change(item);
    item.wear = most(item, refdata).saturating_sub(left);
}

/// The row of `item` if it can be repaired: its kind and its blue values must let it be
/// [F OpenVSRO, e404152d5].
pub(crate) fn repairable<'a>(item: &Item, refdata: &'a RefData) -> Option<&'a ItemDataRow> {
    let row = refdata.item(item.ref_id)?;
    let can = row.can_repair() && !blue::has(item, NOT_REPARABLE, refdata);
    can.then_some(row)
}

/// Whether nothing is left. An item that never had a durability is not broken.
pub(crate) fn is_broken(item: &Item, refdata: &RefData) -> bool {
    item.wear > 0 && left(item, refdata) == 0
}

/// `wear` is gone of the item in `slot` of the character `uid`. Its client alone
/// is told what is left (0x3052), after the character's values (0x303D) if it
/// wears the item and that broke or is whole again [V capture, peer vSRO].
pub(crate) fn set_wear(world: &mut World, uid: u32, slot: u8, wear: u32) {
    let player = world.player_mut(uid).expect("whose item it is");
    let (session, c) = (player.session, &mut player.character);
    let mut items = c.equipment.iter_mut().chain(&mut c.bag);
    let item = items.find(|item| item.slot == slot).expect("it is there");
    let before = *item;
    item.wear = wear;
    let after = *item;
    let refdata = world.refdata();
    let told = InventoryItemDurabilityUpdate {
        slot,
        durability: left(&after, refdata),
    };
    if slot < BAG_START && is_broken(&before, refdata) != is_broken(&after, refdata) {
        values::tell(world, uid);
    }
    world.send(session, Packet::InventoryItemDurabilityUpdate(told));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blue::tests::{blue, with_rows};

    const BLADE: u32 = 107;
    const SPEAR: u32 = 71;
    const RING: u32 = 1799;

    fn refdata() -> RefData {
        let mut refdata = RefData::default();
        for (ref_id, tid3, lower, upper) in
            [(BLADE, 6, 76, 107), (SPEAR, 6, 150, 150), (RING, 12, 0, 0)]
        {
            let mut row = vec![String::from("0"); 161];
            let columns = [
                (1, ref_id),
                (9, 3),
                (10, 1),
                (11, tid3),
                (12, 1),
                (22, 1),
                (63, lower),
                (64, upper),
            ];
            for (column, value) in columns {
                row[column] = value.to_string();
            }
            refdata.add_items(&row.join("\t")).unwrap();
        }
        with_rows(refdata)
    }

    /// The loss counts from the durability of the kind and adds up; what is left
    /// stays as long as there is room for it.
    #[test]
    fn a_weakened_item_keeps_what_is_left_of_it() {
        let refdata = refdata();
        let mut blade = Item {
            wear: 20,
            ..Item::one(13, BLADE)
        };
        let mut weakened = |percent| {
            weaken(&mut blade, percent, &refdata);
            (most(&blade, &refdata), left(&blade, &refdata))
        };
        assert_eq!(weakened(20), (61, 56), "15.2 of 76 are gone");
        assert_eq!(weakened(20), (46, 46), "30.4");
        assert_eq!(weakened(49), (9, 9), "67.64");
        assert_eq!(weakened(49), (1, 1), "99 percent is the end");
        let mut broken = Item {
            wear: 76,
            ..Item::one(13, BLADE)
        };
        weaken(&mut broken, 40, &refdata);
        assert_eq!((most(&broken, &refdata), left(&broken, &refdata)), (46, 0));
        assert!(is_broken(&broken, &refdata));
    }

    /// 82 percent of 150 are 123, but 122.99 in double.
    #[test]
    fn the_loss_is_reckoned_in_double() {
        let spear = Item {
            max_durability_cut: 82,
            ..Item::one(13, SPEAR)
        };
        assert_eq!(most(&spear, &refdata()), 28);
    }

    /// A blue value raises only what the item can have. What it lost for good is taken off
    /// the percent, and not off the raised durability.
    #[test]
    fn a_blue_value_raises_the_durability() {
        let refdata = refdata();
        let mut spear = Item::one(13, SPEAR);
        let steady = blue(13, SPEAR, &[(11, 3), (80, 30)]).blue;
        keep_left(&mut spear, &refdata, |spear| spear.blue = steady);
        assert_eq!((most(&spear, &refdata), left(&spear, &refdata)), (195, 150));
        weaken(&mut spear, 20, &refdata);
        assert_eq!((most(&spear, &refdata), left(&spear, &refdata)), (165, 150));
    }

    /// Of 10 such pieces of the vSRO server each had five times the durability of its
    /// kind and what another blue value gave of that [V capture, peer vSRO].
    #[test]
    fn an_item_that_nobody_can_repair_lasts_longer() {
        let refdata = refdata();
        let spear = blue(13, SPEAR, &[(80, 30)]);
        let lasting = blue(13, SPEAR, &[(80, 30), (65, 0)]);
        assert_eq!(
            [&spear, &lasting].map(|item| most(item, &refdata)),
            [195, 795]
        );
        assert!(repairable(&spear, &refdata).is_some());
        assert!(repairable(&lasting, &refdata).is_none());
    }

    /// Each step of the roll is one more for this blade.
    #[test]
    fn another_variance_keeps_what_is_left_as_long_as_there_is_room() {
        let refdata = refdata();
        let mut blade = Item {
            variance: 31,
            ..Item::one(13, BLADE)
        };
        let mut rolled = |roll| {
            keep_left(&mut blade, &refdata, |blade| blade.variance = roll);
            (most(&blade, &refdata), left(&blade, &refdata))
        };
        assert_eq!(rolled(31), (107, 107));
        assert_eq!(rolled(10), (86, 86));
        assert_eq!(rolled(20), (96, 86));
    }

    #[test]
    fn an_item_without_durability_loses_none() {
        let mut ring = Item::one(13, RING);
        weaken(&mut ring, 40, &refdata());
        assert_eq!(ring, Item::one(13, RING));
    }
}
