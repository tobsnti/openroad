//! A storage that an NPC opens for a character: the one of its account, or the
//! one of its guild. Items go in and out and change places there, and gold goes
//! in and out.
//!
//! Idea: who may open a storage, and what it takes for which fee, is up to its
//! feature ([`Stored`]). The rest is here once: the checks of 0x7034, their order
//! and their codes, which are the original's [F OpenVSRO, e404152d5].

use std::ops::Range;

use bytes::Bytes;
use packets::agent::inventory::{StorageMoveRequest, StoragePutRequest, StorageTakeRequest};
use packets::agent::storage::write_storage_items;
use sro_textdata::itemdata::ItemDataRow;

use super::gold::tell_gold;
use super::moving::shift;
use super::operation::{
    NOTHING_THERE, NOT_ENOUGH_GOLD, NOT_POSSIBLE, NO_AMOUNT, NO_ROOM, NO_SUCH_SLOT,
};
use crate::held::{held_item, report_unknown, report_unwritable};
use crate::store::{Character, Item, Storage, BAG_START};
use crate::talk::{counter, occupation, MENU};
use crate::world::{SessionId, World};

/// The storage was not opened yet, or has no such slot.
const NO_STORAGE: u16 = 3;
/// The storage takes no such item.
const NOT_STORED: u16 = 0x1843;
const ITS_PET_IS_OUT: u16 = 0x18B2;
/// Gold goes in and out only while an NPC's menu is open.
const NO_MENU: u16 = 0x1834;

/// The most gold one request moves; the original cuts what is above.
const MOST_GOLD: u64 = 1_000_000_000;

/// The storage that a feature keeps for a character. What it says of it comes
/// first; what a client does with it is the same for all.
pub(crate) trait Stored: Sized {
    /// The talk option of the NPCs that open it.
    const OPTION: u8;

    /// The storage that the character `uid` has open: its client was sent it.
    fn opened(world: &World, uid: u32) -> Option<&Storage>;

    /// The same one, to change it.
    fn opened_mut(world: &mut World, uid: u32) -> Option<&mut Storage>;

    /// How many slots it has.
    fn size(world: &World, uid: u32) -> u8;

    /// What it costs to put `count` of an item in, before the bounds that all
    /// fees have; `None` for an item that it does not take.
    fn fee(item: &ItemDataRow, count: u16) -> Option<u64>;

    /// Moves an item inside the storage and returns how many went. A stack is not
    /// split there.
    fn rearrange(world: &mut World, uid: u32, request: &StorageMoveRequest) -> Result<u16, u16> {
        let &StorageMoveRequest {
            source,
            target,
            amount,
            npc_unique_id: npc,
        } = request;
        let items = &opened::<Self>(world, uid)?.items;
        counter(world, uid, npc, Self::OPTION)?;
        if source == target || source.max(target) >= Self::size(world, uid) {
            return Err(NO_SUCH_SLOT);
        }
        let held = in_slot(items, source).ok_or(NOTHING_THERE)?;
        if in_slot(items, target).is_none() && (1..held.count).contains(&amount) {
            return Err(NOT_POSSIBLE);
        }
        let most = world.refdata().max_stack(held.ref_id);
        let most = u16::try_from(most).unwrap_or(u16::MAX);
        let storage = Self::opened_mut(world, uid).expect("opened above");
        shift(&mut storage.items, source, target, amount, most)
    }

    /// An item of the bag goes in, for a fee of 1 to 10,000,000 gold. Returns it
    /// as it lies there.
    fn put(world: &mut World, uid: u32, request: &StoragePutRequest) -> Result<Item, u16> {
        let &StoragePutRequest {
            source,
            target,
            npc_unique_id: npc,
        } = request;
        let stored = &opened::<Self>(world, uid)?.items;
        if source < BAG_START {
            return Err(NOT_POSSIBLE);
        }
        counter(world, uid, npc, Self::OPTION)?;
        let c = character(world, uid);
        let item = in_slot(&c.bag, source).ok_or(NOTHING_THERE)?;
        let row = world.refdata().item(item.ref_id);
        let fee = row.and_then(|row| Self::fee(row, item.count));
        let fee = fee.ok_or(NOT_STORED)?.clamp(1, 10_000_000);
        if fee > c.gold {
            return Err(NOT_ENOUGH_GOLD);
        }
        if world.is_out(&item) {
            return Err(ITS_PET_IS_OUT);
        }
        let slot = landing(target, stored, 0..Self::size(world, uid))?;
        let item = Item { slot, ..item };
        let c = &mut world.player_mut(uid).expect("found above").character;
        c.bag.retain(|held| held.slot != source);
        c.gold -= fee;
        let storage = Self::opened_mut(world, uid).expect("opened above");
        storage.items.push(item);
        tell_gold(world, uid, 0);
        world.items_changed(uid, item.ref_id, -i32::from(item.count));
        Ok(item)
    }

    /// An item comes out into the bag. Returns it as it lies there.
    fn take(world: &mut World, uid: u32, request: &StorageTakeRequest) -> Result<Item, u16> {
        let &StorageTakeRequest {
            source,
            target,
            npc_unique_id: npc,
        } = request;
        let stored = &opened::<Self>(world, uid)?.items;
        if target < BAG_START {
            return Err(NOT_POSSIBLE);
        }
        counter(world, uid, npc, Self::OPTION)?;
        let item = in_slot(stored, source).ok_or(NOTHING_THERE)?;
        let c = character(world, uid);
        let slot = landing(target, &c.bag, BAG_START..c.inventory_size)?;
        let item = Item { slot, ..item };
        let storage = Self::opened_mut(world, uid).expect("opened above");
        storage.items.retain(|held| held.slot != source);
        let c = &mut world.player_mut(uid).expect("found above").character;
        c.bag.push(item);
        world.items_changed(uid, item.ref_id, item.count.into());
        Ok(item)
    }

    /// Gold of the character goes in, `asked` of it. Returns how much went.
    fn put_gold(world: &mut World, uid: u32, asked: u64) -> Result<u64, u16> {
        let amount = gold::<Self>(world, uid, asked, character(world, uid).gold)?;
        world.player_mut(uid).expect("found above").character.gold -= amount;
        Self::opened_mut(world, uid).expect("opened by now").gold += amount;
        tell_gold(world, uid, 0);
        Ok(amount)
    }

    /// Gold comes out to the character, `asked` of it. Returns how much went.
    fn take_gold(world: &mut World, uid: u32, asked: u64) -> Result<u64, u16> {
        let amount = gold::<Self>(world, uid, asked, opened::<Self>(world, uid)?.gold)?;
        Self::opened_mut(world, uid).expect("opened by now").gold -= amount;
        world.player_mut(uid).expect("found above").character.gold += amount;
        tell_gold(world, uid, 0);
        Ok(amount)
    }
}

/// The items of a `storage` of `size` slots as a client reads them. What of them
/// it could not read is reported, as is a `section` that cannot be written.
pub(crate) fn stored_items(
    world: &mut World,
    session: SessionId,
    section: &'static str,
    storage: &Storage,
    size: u8,
) -> Option<Bytes> {
    let items = storage.items.iter();
    let items: Vec<_> = items.filter_map(|item| held_item(item, world)).collect();
    let Some(raw) = write_storage_items(size, &items, world.refdata().items()) else {
        report_unwritable(world, session, section, items.iter());
        return None;
    };
    let stored = storage.items.iter().map(|item| item.ref_id);
    report_unknown(world, session, stored);
    Some(raw)
}

/// The gold that moves when `asked` is to go from where `there` is.
fn gold<S: Stored>(world: &World, uid: u32, asked: u64, there: u64) -> Result<u64, u16> {
    opened::<S>(world, uid)?;
    if occupation(world, uid) != MENU {
        return Err(NO_MENU);
    }
    match asked.min(MOST_GOLD) {
        0 => Err(NO_AMOUNT),
        amount if amount > there => Err(NOT_ENOUGH_GOLD),
        amount => Ok(amount),
    }
}

fn opened<S: Stored>(world: &World, uid: u32) -> Result<&Storage, u16> {
    S::opened(world, uid).ok_or(NO_STORAGE)
}

/// The character `uid`, which is in the game.
fn character(world: &World, uid: u32) -> &Character {
    let player = world.player(uid);
    &player
        .expect("a character in the game has a player")
        .character
}

/// Where an item lands that comes from the other container: in the slot asked
/// for, or in the first free one when something lies there.
fn landing(asked: u8, items: &[Item], mut slots: Range<u8>) -> Result<u8, u16> {
    if !slots.contains(&asked) {
        return Err(NO_STORAGE);
    }
    let is_free = |slot: &u8| in_slot(items, *slot).is_none();
    let first_free = slots.find(is_free);
    let slot = Some(asked).filter(is_free).or(first_free);
    slot.ok_or(NO_ROOM)
}

fn in_slot(items: &[Item], slot: u8) -> Option<Item> {
    items.iter().find(|item| item.slot == slot).copied()
}
