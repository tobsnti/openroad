//! How much of an item is worn down, and what that changes: a worn item that is
//! broken stays in its slot and counts for nothing [F OpenVSRO, e404152d5].
//!
//! Idea: an item keeps what is gone of its durability ([`Item::wear`]) and not
//! what is left, so a new item needs no itemdata. [`set_wear`] changes it, as the
//! values of the character who wears the item hang on it. Besides, [`weaken`]
//! takes a part of the durability for good, and breaks nothing by it.

use packets::agent::inventory::InventoryItemDurabilityUpdate;
use packets::Packet;

use crate::refdata::RefData;
use crate::store::{Item, BAG_START};
use crate::values;
use crate::world::World;

/// The durability of `item` when nothing wore it down: that of its kind without
/// what it lost for good. Reckoned in double as in the original, which cuts off
/// what is behind the comma of the loss [F OpenVSRO, 3fd41c714].
pub(crate) fn most(item: &Item, refdata: &RefData) -> u32 {
    let kind = refdata.max_durability(item.ref_id);
    let lost = f64::from(item.max_durability_cut) / 100.0 * f64::from(kind);
    kind - lost as u32
}

/// What is left of the durability of `item`.
pub(crate) fn left(item: &Item, refdata: &RefData) -> u32 {
    most(item, refdata).saturating_sub(item.wear)
}

/// `item` loses `percent` more of the durability of its kind for good, 99 at most
/// in all. What is left of it stays, but is no more than it can have now. An item
/// that never had a durability loses none [F OpenVSRO, 3fd41c714].
pub(crate) fn weaken(item: &mut Item, percent: u8, refdata: &RefData) {
    let before = most(item, refdata);
    if before > 0 {
        item.max_durability_cut = item.max_durability_cut.saturating_add(percent).min(99);
        let lost = before - most(item, refdata);
        item.wear = item.wear.saturating_sub(lost);
    }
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

    const BLADE: u32 = 107;
    const SPEAR: u32 = 71;
    const RING: u32 = 1799;

    fn refdata() -> RefData {
        let mut refdata = RefData::default();
        for (ref_id, tid3, durability) in [(BLADE, 6, 76), (SPEAR, 6, 150), (RING, 12, 0)] {
            let mut row = vec![String::from("0"); 161];
            let columns = [
                (1, ref_id),
                (9, 3),
                (10, 1),
                (11, tid3),
                (12, 1),
                (63, durability),
            ];
            for (column, value) in columns {
                row[column] = value.to_string();
            }
            refdata.add_items(&row.join("\t")).unwrap();
        }
        refdata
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

    #[test]
    fn an_item_without_durability_loses_none() {
        let mut ring = Item::one(13, RING);
        weaken(&mut ring, 40, &refdata());
        assert_eq!(ring, Item::one(13, RING));
    }
}
