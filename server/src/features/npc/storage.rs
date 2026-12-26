//! An account's storage. It is opened at a warehouse (0x703C) the way the vSRO
//! server opens it: the storage's gold (0x3047), its items as one item
//! section (0x3049) and the end (0x3048), once per session. Both captured
//! openings show these three frames and nothing else [V capture, peer vSRO].
//! A second request in the session is refused as the original expects: with
//! no answer when its byte is 1, otherwise with 0xB03C `02 0E1C` (A6)
//! [V original handler].
//!
//! From then on items and gold go in and out (0x7034 ops 1, 2, 3, 11 and 12)
//! [F OpenVSRO, e404152d5]. The vSRO server's two refusals of an item that may
//! not be stored (0x1843) and its deposit of 11 gold agree with it
//! [V capture, peer vSRO].

use std::ops::Range;

use bytes::Bytes;
use packets::agent::inventory::{
    InventoryOperationResult, StorageGoldPutRequest, StorageGoldTakeRequest, StorageMoveRequest,
    StoragePutRequest, StorageTakeRequest,
};
use packets::agent::storage::{
    write_storage_items, StorageDataBegin, StorageDataChunk, StorageDataEnd, StorageDataRequest,
    StorageDataResponse,
};
use packets::Packet;

use super::character;
use super::shop::NOT_ENOUGH_GOLD;
use crate::features::inventory::api::{
    operation, shift, tell_gold, NOTHING_THERE, NOT_POSSIBLE, NO_AMOUNT, NO_ROOM, NO_SUCH_SLOT,
};
use crate::held::{held_item, report_unknown, report_unwritable};
use crate::placed::options;
use crate::registrar::{Phases, Registrar};
use crate::store::{Item, Storage, BAG_START, STORAGE_SIZE};
use crate::talk::{counter, near, occupation, MENU};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(open, Phases::GAME);
    operation(r, rearrange);
    operation(r, put);
    operation(r, take);
    operation(r, put_gold);
    operation(r, take_gold);
}

/// A warehouse's talk option, storage, as the vSRO server offers it at the
/// Jangan warehouses ([`options`]).
const STORAGE_OPTION: u8 = 0x03;

/// The original's codes for a storage it has loaded already and for an NPC that
/// keeps none.
const ALREADY_LOADED: u16 = 0x1C0E;
const NO_WAREHOUSE: u16 = 0x1C0F;

/// The storage was not opened yet, or has no such slot.
const NO_STORAGE: u16 = 3;
/// CanBorrow lacks the bit for it.
const NOT_STORED: u16 = 0x1843;
const ITS_PET_IS_OUT: u16 = 0x18B2;
/// Gold goes in and out only while an NPC's menu is open.
const NO_MENU: u16 = 0x1834;

/// The most gold one request moves; the original cuts what is above.
const MOST_GOLD: u64 = 1_000_000_000;

/// 0x703C. A warehouse the character stands near sends the storage once. Any
/// other request is refused (0xB03C) [F OpenVSRO, e404152d5]; if the storage is
/// sent already and the request's byte is 1, in silence.
fn open(world: &mut World, session: SessionId, request: StorageDataRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let refused = match near(world, uid, request.npc_unique_id) {
        Err(code) => Some(code),
        Ok(npc) => {
            let offers = options(world.refdata(), npc.ref_id).contains(&STORAGE_OPTION);
            (!offers).then_some(NO_WAREHOUSE)
        }
    };
    let storage = match refused {
        Some(code) => Err(code),
        None => world.storage_to_send(session).ok_or(ALREADY_LOADED),
    };
    let storage = match storage {
        Ok(storage) => storage,
        Err(ALREADY_LOADED) if request.unknown == 1 => return Ok(()),
        Err(code) => {
            let refused = StorageDataResponse {
                result: 2,
                error: Some(code),
            };
            world.send(session, Packet::StorageDataResponse(refused));
            return Ok(());
        }
    };
    let refdata = world.refdata();
    let items: Vec<_> = storage
        .items
        .iter()
        .filter_map(|item| held_item(item, world))
        .collect();
    let Some(raw) = write_storage_items(STORAGE_SIZE, &items, refdata.items()) else {
        report_unwritable(world, session, "storage", items.iter());
        return Ok(());
    };
    let stored = storage.items.iter().map(|item| item.ref_id);
    report_unknown(world, session, stored);
    let begin = StorageDataBegin {
        gold: storage.gold,
        tail: Bytes::new(),
    };
    world.send(session, Packet::StorageDataBegin(begin));
    world.send(session, Packet::StorageDataChunk(StorageDataChunk { raw }));
    world.send(session, Packet::StorageDataEnd(StorageDataEnd));
    Ok(())
}

/// Op 1: moves an item inside the storage. A stack is not split there.
fn rearrange(
    world: &mut World,
    uid: u32,
    request: StorageMoveRequest,
) -> Result<InventoryOperationResult, u16> {
    let StorageMoveRequest {
        source,
        target,
        amount,
        npc_unique_id: npc,
    } = request;
    let items = &opened(world, uid)?.items;
    counter(world, uid, npc, STORAGE_OPTION)?;
    if source == target || source.max(target) >= STORAGE_SIZE {
        return Err(NO_SUCH_SLOT);
    }
    let held = in_slot(items, source).ok_or(NOTHING_THERE)?;
    if in_slot(items, target).is_none() && (1..held.count).contains(&amount) {
        return Err(NOT_POSSIBLE);
    }
    let most = world.refdata().max_stack(held.ref_id);
    let most = u16::try_from(most).unwrap_or(u16::MAX);
    let storage = world.storage_mut(uid).expect("opened above");
    let amount = shift(&mut storage.items, source, target, amount, most)?;
    Ok(InventoryOperationResult::StorageToStorage {
        source,
        target,
        amount,
    })
}

/// Op 2: an item of the bag goes into the storage, for a fee per piece
/// (KeepingFee) of 1 to 10,000,000 gold.
fn put(
    world: &mut World,
    uid: u32,
    request: StoragePutRequest,
) -> Result<InventoryOperationResult, u16> {
    let StoragePutRequest {
        source,
        target,
        npc_unique_id: npc,
    } = request;
    let stored = &opened(world, uid)?.items;
    if source < BAG_START {
        return Err(NOT_POSSIBLE);
    }
    counter(world, uid, npc, STORAGE_OPTION)?;
    let c = character(world, uid);
    let item = in_slot(&c.bag, source).ok_or(NOTHING_THERE)?;
    let row = world.refdata().item(item.ref_id);
    let row = row.filter(|row| row.can_be_stored()).ok_or(NOT_STORED)?;
    let fee = u64::from(item.count) * row.keeping_fee();
    let fee = fee.clamp(1, 10_000_000);
    if fee > c.gold {
        return Err(NOT_ENOUGH_GOLD);
    }
    if world.is_out(&item) {
        return Err(ITS_PET_IS_OUT);
    }
    let slot = landing(target, stored, 0..STORAGE_SIZE)?;
    let c = &mut world.player_mut(uid).expect("found above").character;
    c.bag.retain(|held| held.slot != source);
    c.gold -= fee;
    let storage = world.storage_mut(uid).expect("opened above");
    storage.items.push(Item { slot, ..item });
    tell_gold(world, uid, 0);
    world.items_changed(uid, item.ref_id, -i32::from(item.count));
    Ok(InventoryOperationResult::InventoryToStorage {
        source,
        target: slot,
    })
}

/// Op 3: an item of the storage comes into the bag.
fn take(
    world: &mut World,
    uid: u32,
    request: StorageTakeRequest,
) -> Result<InventoryOperationResult, u16> {
    let StorageTakeRequest {
        source,
        target,
        npc_unique_id: npc,
    } = request;
    let stored = &opened(world, uid)?.items;
    if target < BAG_START {
        return Err(NOT_POSSIBLE);
    }
    counter(world, uid, npc, STORAGE_OPTION)?;
    let item = in_slot(stored, source).ok_or(NOTHING_THERE)?;
    let c = character(world, uid);
    let slot = landing(target, &c.bag, BAG_START..c.inventory_size)?;
    let storage = world.storage_mut(uid).expect("opened above");
    storage.items.retain(|held| held.slot != source);
    let c = &mut world.player_mut(uid).expect("found above").character;
    c.bag.push(Item { slot, ..item });
    world.items_changed(uid, item.ref_id, item.count.into());
    Ok(InventoryOperationResult::StorageToInventory {
        source,
        target: slot,
    })
}

/// Op 12.
fn put_gold(
    world: &mut World,
    uid: u32,
    request: StorageGoldPutRequest,
) -> Result<InventoryOperationResult, u16> {
    let amount = gold(world, uid, request.amount, character(world, uid).gold)?;
    world.player_mut(uid).expect("found above").character.gold -= amount;
    world.storage_mut(uid).expect("opened by now").gold += amount;
    tell_gold(world, uid, 0);
    Ok(InventoryOperationResult::InventoryGoldToStorage { amount })
}

/// Op 11.
fn take_gold(
    world: &mut World,
    uid: u32,
    request: StorageGoldTakeRequest,
) -> Result<InventoryOperationResult, u16> {
    let amount = gold(world, uid, request.amount, opened(world, uid)?.gold)?;
    world.storage_mut(uid).expect("opened by now").gold -= amount;
    world.player_mut(uid).expect("found above").character.gold += amount;
    tell_gold(world, uid, 0);
    Ok(InventoryOperationResult::StorageGoldToInventory { amount })
}

/// The gold that moves when `asked` is to go from where `there` is.
fn gold(world: &World, uid: u32, asked: u64, there: u64) -> Result<u64, u16> {
    opened(world, uid)?;
    if occupation(world, uid) != MENU {
        return Err(NO_MENU);
    }
    match asked.min(MOST_GOLD) {
        0 => Err(NO_AMOUNT),
        amount if amount > there => Err(NOT_ENOUGH_GOLD),
        amount => Ok(amount),
    }
}

/// The storage of the character `uid`, once its client was sent it.
fn opened(world: &World, uid: u32) -> Result<&Storage, u16> {
    let session = world.session_of(uid);
    let sent = session.is_some_and(|session| world.storage_sent(session));
    let storage = world.storage(uid).filter(|_| sent);
    storage.ok_or(NO_STORAGE)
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
