//! What alchemy is done with: the named slots of the bag, sorted by what lies in
//! them.

use std::ops::RangeInclusive;

use sro_textdata::itemdata::ItemDataRow;

use super::codes::{
    CANT_BE_REINFORCED, ELIXIR_NOT_LOADED, INVALID_SLOT, LOADED_TWICE, NOTHING_THERE, NO_BAG_SLOT,
    NO_ITEM_LOADED, NO_REINFORCE_STUFF, ONLY_EQUIPMENT,
};
use super::Kind;
use crate::features::inventory::api as inventory;
use crate::refdata::RefData;
use crate::store::{Item, BAG_START};

/// The slots alchemy takes its items from, whatever the size of the bag.
pub(super) const SLOTS: RangeInclusive<u8> = BAG_START..=111;

/// The highest plus there is.
const HIGHEST_PLUS: u8 = 250;

/// The items by their serial numbers. Which of them are missing shows when the
/// alchemy runs.
#[derive(Clone, Copy, Default)]
pub(super) struct Stuff {
    pub equipment: Option<u64>,
    pub elixir: Option<u64>,
    /// The powder adds to the chance of the elixir.
    pub powder: Option<u64>,
    pub stone: Option<u64>,
}

impl Stuff {
    /// With what lies in `slots` of `bag` for a `kind` of alchemy, or the code of
    /// the refusal. The equipment is named first, the rest in any order.
    pub fn with(
        mut self,
        kind: Kind,
        slots: &[u8],
        bag: &[Item],
        refdata: &RefData,
    ) -> Result<Stuff, u16> {
        if slots.is_empty() {
            return Err(NO_ITEM_LOADED);
        }
        for (at, slot) in slots.iter().enumerate() {
            if !SLOTS.contains(slot) {
                return Err(INVALID_SLOT);
            }
            let item = bag.iter().find(|item| item.slot == *slot);
            let item = item.ok_or(NOTHING_THERE)?;
            let row = refdata.item(item.ref_id).ok_or(NO_REINFORCE_STUFF)?;
            if at == 0 {
                takes_alchemy(row)?;
            }
            let place = match (kind, row.type_ids()) {
                (Kind::Elixir, Some((3, 1, _, _))) if item.plus >= HIGHEST_PLUS => {
                    return Err(CANT_BE_REINFORCED);
                }
                (_, Some((3, 1, _, _))) => &mut self.equipment,
                (Kind::Elixir, Some((3, 3, 10, 1))) => &mut self.elixir,
                (Kind::Elixir, Some((3, 3, 10, 2))) => &mut self.powder,
                // The magic cube, which holds elixirs: every one here is empty.
                (Kind::Elixir, Some((3, 2, 3, 1))) => return Err(ELIXIR_NOT_LOADED),
                (Kind::AttributeStone, Some((3, 3, 11, 2))) => &mut self.stone,
                (Kind::MagicStone, Some((3, 3, 11, 1 | 7))) => &mut self.stone,
                _ => return Err(NO_REINFORCE_STUFF),
            };
            if place.replace(item.serial).is_some() {
                return Err(LOADED_TWICE);
            }
        }
        Ok(self)
    }
}

/// What lies in `slot`, for all that is no fuse.
pub(super) fn in_bag(slot: u8, bag: &[Item]) -> Result<Item, u16> {
    if !SLOTS.contains(&slot) {
        return Err(NO_BAG_SLOT);
    }
    inventory::in_slot(bag, slot).ok_or(NOTHING_THERE)
}

/// The item `serial` of `bag` and its row.
pub(super) fn find<'a>(
    serial: Option<u64>,
    bag: &[Item],
    refdata: &'a RefData,
) -> Option<(Item, &'a ItemDataRow)> {
    let item = bag.iter().find(|item| Some(item.serial) == serial)?;
    Some((*item, refdata.item(item.ref_id)?))
}

/// Whether `row` is something alchemy changes: equipment, but for the suits of
/// the jobs, and of the Nasrun avatars those whose `Param2` says so.
fn takes_alchemy(row: &ItemDataRow) -> Result<(), u16> {
    match row.type_ids() {
        Some((3, 1, 14, _)) if row.param(2) != Some(1) => Err(CANT_BE_REINFORCED),
        Some((3, 1, tid3, _)) if tid3 != 7 => Ok(()),
        _ => Err(ONLY_EQUIPMENT),
    }
}
