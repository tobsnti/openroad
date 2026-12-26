//! What comes of a fuse when it runs.

use std::ops::RangeInclusive;

use packets::agent::alchemy::AlchemyReinforceResponse;
use packets::agent::inventory::{
    InventoryItemUpdate, InventoryOperationResponse, InventoryOperationResult,
};
use packets::Packet;
use sro_textdata::itemdata::ItemDataRow;

use super::answer;
use super::codes::{DEGREE_MISMATCH, ELIXIR_MISMATCH, ELIXIR_NOT_LOADED, EQUIPMENT_NOT_LOADED};
use super::stuff::Stuff;
use crate::durability::weaken;
use crate::held::held_item;
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{SessionId, World};

/// From this plus on, half of the failures destroy the item, and the other half
/// take [`WEAKER`] of its durability for good.
const RISKY: u8 = 5;

/// In percent. The original's upper end is 50 (MATTR_DEC_MAXDUR,
/// `magicoption.txt:3`), but it draws that once in 32768 times.
const WEAKER: RangeInclusive<u8> = 36..=49;

/// The kind of 0xB034 for what alchemy used up or destroyed.
const BY_ALCHEMY: u8 = 4;

/// Runs the fuse of `stuff` for the character `uid`. It raises the plus of the
/// equipment by one, or takes all of it. One elixir and one powder are used up
/// either way, but not if the items do not go together.
///
/// The client is told of a stack that is smaller now, then of the equipment, and
/// then of what is gone.
pub(super) fn run(world: &mut World, session: SessionId, uid: u32, stuff: Stuff) {
    let bag = &world.player(uid).expect("in the game").character.bag;
    let fuse = match Fuse::of(stuff, bag, world.refdata()) {
        Ok(fuse) => fuse,
        Err(code) => return answer(world, session, AlchemyReinforceResponse::refused(code)),
    };
    let dice = world.chance();
    let succeeded = dice.u8(..100) < fuse.chance;
    let risky = !succeeded && fuse.equipment.plus >= RISKY;
    let weaker = (risky && dice.bool()).then(|| dice.u8(WEAKER));
    let breaks = risky && weaker.is_none() && !fuse.spared;

    let mut gone = Vec::new();
    let broken = stuff.equipment.filter(|_| breaks);
    for used in [broken, stuff.elixir, stuff.powder].into_iter().flatten() {
        let Item { slot, count, .. } = take_one(world, uid, used);
        if count == 0 {
            gone.push(slot);
            continue;
        }
        let left = InventoryItemUpdate {
            slot,
            mask: InventoryItemUpdate::QUANTITY,
            quantity: Some(count),
            ..InventoryItemUpdate::default()
        };
        world.send(session, Packet::InventoryItemUpdate(left));
    }
    let ack = if breaks {
        AlchemyReinforceResponse::broken(fuse.equipment.slot)
    } else {
        let mut equipment = fuse.equipment;
        equipment.plus = if succeeded { equipment.plus + 1 } else { 0 };
        if let Some(percent) = weaker {
            weaken(&mut equipment, percent, world.refdata());
        }
        let bag = &mut world.player_mut(uid).expect("in the game").character.bag;
        let at = place_of(bag, equipment.serial);
        bag[at] = equipment;
        let shown = held_item(&equipment, world.refdata()).expect("it has a row");
        let ack = AlchemyReinforceResponse::fused(succeeded, &shown, world.refdata().items());
        ack.expect("its record is that of its class")
    };
    answer(world, session, ack);
    for slot in gone {
        let gone = InventoryOperationResponse {
            result: 1,
            operation: Some(InventoryOperationResult::Removed {
                slot,
                kind: BY_ALCHEMY,
            }),
            error: None,
        };
        world.send(session, Packet::InventoryOperationResponse(gone));
    }
}

/// A fuse whose items go together.
struct Fuse {
    equipment: Item,
    /// In a hundred.
    chance: u8,
    /// No failure destroys an item of the item mall.
    spared: bool,
}

impl Fuse {
    /// Of the items of `stuff` in `bag`, or the code of the refusal.
    fn of(stuff: Stuff, bag: &[Item], refdata: &RefData) -> Result<Fuse, u16> {
        let find = |serial: Option<u64>| {
            let item = bag.iter().find(|item| Some(item.serial) == serial)?;
            Some((*item, refdata.item(item.ref_id)?))
        };
        let (equipment, row) = find(stuff.equipment).ok_or(EQUIPMENT_NOT_LOADED)?;
        let (_, elixir) = find(stuff.elixir).ok_or(ELIXIR_NOT_LOADED)?;
        let powder = find(stuff.powder).map(|(_, powder)| powder);
        let kind = row.type_ids().map_or(0, |(_, _, tid3, _)| tid3);
        let mut kinds = [1, 5].into_iter().flat_map(|n| packed(elixir, n));
        if !kinds.any(|strengthened| u32::from(strengthened) == kind) {
            return Err(ELIXIR_MISMATCH);
        }
        if powder.is_some_and(|powder| powder.param(1) != row.degree().map(i64::from)) {
            return Err(DEGREE_MISMATCH);
        }
        Ok(Fuse {
            equipment,
            chance: chance(elixir, powder, equipment.plus),
            spared: row.is_cash(),
        })
    }
}

/// The chance in a hundred to strengthen an item at `plus`: what the elixir gives
/// there and what the powder adds, at least 10.
pub(super) fn chance(elixir: &ItemDataRow, powder: Option<&ItemDataRow>, plus: u8) -> u8 {
    let share = |row| u16::from(share(row, plus));
    let sum = share(elixir) + powder.map_or(0, share);
    sum.clamp(10, 100) as u8
}

/// What `row`, an elixir's or a powder's, gives at `plus`: `Param2` to `Param4`
/// hold twelve of these, the last of which stands for every higher plus too.
fn share(row: &ItemDataRow, plus: u8) -> u8 {
    let step = usize::from(plus.min(11));
    packed(row, 2 + step / 4)[step % 4]
}

/// The four bytes in `Param<n>` of `row`, the highest first.
fn packed(row: &ItemDataRow, n: usize) -> [u8; 4] {
    (row.param(n).unwrap_or(0) as u32).to_be_bytes()
}

/// Takes one piece off the item `serial` in the bag; what is left of it.
fn take_one(world: &mut World, uid: u32, serial: u64) -> Item {
    let bag = &mut world.player_mut(uid).expect("in the game").character.bag;
    let at = place_of(bag, serial);
    bag[at].count -= 1;
    let left = bag[at];
    if left.count == 0 {
        bag.remove(at);
    }
    left
}

fn place_of(bag: &[Item], serial: u64) -> usize {
    let mut serials = bag.iter().map(|item| item.serial);
    let at = serials.position(|own| own == serial);
    at.expect("it was found in the bag")
}
