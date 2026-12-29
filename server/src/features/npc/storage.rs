//! An account's storage. It is opened at a warehouse (0x703C) the way the vSRO
//! server opens it: the storage's gold (0x3047), its items as one item
//! section (0x3049) and the end (0x3048), once per session. Both captured
//! openings show these three frames and nothing else [V capture, peer vSRO].
//! A second request in the session is refused as the original expects: with
//! no answer when its byte is 1, otherwise with 0xB03C `02 0E1C` (A6)
//! [V original handler].
//!
//! From then on items and gold go in and out (0x7034 ops 1, 2, 3, 11 and 12) by
//! the rules of every storage ([`Stored`]). The vSRO server's two refusals of an
//! item that may not be stored (0x1843) and its deposit of 11 gold agree with
//! them [V capture, peer vSRO].

use bytes::Bytes;
use packets::agent::inventory::{
    InventoryOperationResult, StorageGoldPutRequest, StorageGoldTakeRequest, StorageMoveRequest,
    StoragePutRequest, StorageTakeRequest,
};
use packets::agent::storage::{
    StorageDataBegin, StorageDataChunk, StorageDataEnd, StorageDataRequest, StorageDataResponse,
};
use packets::Packet;
use sro_textdata::itemdata::ItemDataRow;

use super::room;
use crate::features::inventory::api::{operation, stored_items, Stored};
use crate::placed::options;
use crate::registrar::{Phases, Registrar};
use crate::store::Storage;
use crate::talk::near;
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(open, Phases::GAME);
    operation(r, rearrange);
    operation(r, put);
    operation(r, take);
    operation(r, put_gold);
    operation(r, take_gold);
}

/// The storage of the account that plays a character.
struct OfAccount;

impl Stored for OfAccount {
    /// As the vSRO server offers it at the Jangan warehouses ([`options`]).
    const OPTION: u8 = 0x03;

    fn opened(world: &World, uid: u32) -> Option<&Storage> {
        let session = world.session_of(uid)?;
        world.storage(uid).filter(|_| world.storage_sent(session))
    }

    fn opened_mut(world: &mut World, uid: u32) -> Option<&mut Storage> {
        world.storage_mut(uid)
    }

    fn size(world: &World, uid: u32) -> u8 {
        room::slots(world, uid)
    }

    /// The KeepingFee of each piece.
    fn fee(item: &ItemDataRow, count: u16) -> Option<u64> {
        let fee = u64::from(count) * item.keeping_fee();
        item.can_be_stored().then_some(fee)
    }
}

/// The original's codes for a storage it has loaded already and for an NPC that
/// keeps none.
const ALREADY_LOADED: u16 = 0x1C0E;
const NO_WAREHOUSE: u16 = 0x1C0F;

/// 0x703C. A warehouse the character stands near sends the storage once. Any
/// other request is refused (0xB03C) [F OpenVSRO, e404152d5]; if the storage is
/// sent already and the request's byte is 1, in silence.
fn open(world: &mut World, session: SessionId, request: StorageDataRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let refused = match near(world, uid, request.npc_unique_id) {
        Err(code) => Some(code),
        Ok(npc) => {
            let offers = options(world.refdata(), npc.ref_id).contains(&OfAccount::OPTION);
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
    let slots = room::slots(world, uid);
    let Some(raw) = stored_items(world, session, "storage", &storage, slots) else {
        return Ok(());
    };
    let begin = StorageDataBegin {
        gold: storage.gold,
        tail: Bytes::new(),
    };
    world.send(session, Packet::StorageDataBegin(begin));
    world.send(session, Packet::StorageDataChunk(StorageDataChunk { raw }));
    world.send(session, Packet::StorageDataEnd(StorageDataEnd));
    Ok(())
}

fn rearrange(
    world: &mut World,
    uid: u32,
    request: StorageMoveRequest,
) -> Result<InventoryOperationResult, u16> {
    let amount = OfAccount::rearrange(world, uid, &request)?;
    let StorageMoveRequest { source, target, .. } = request;
    Ok(InventoryOperationResult::StorageToStorage {
        source,
        target,
        amount,
    })
}

fn put(
    world: &mut World,
    uid: u32,
    request: StoragePutRequest,
) -> Result<InventoryOperationResult, u16> {
    let target = OfAccount::put(world, uid, &request)?.slot;
    let source = request.source;
    Ok(InventoryOperationResult::InventoryToStorage { source, target })
}

fn take(
    world: &mut World,
    uid: u32,
    request: StorageTakeRequest,
) -> Result<InventoryOperationResult, u16> {
    let target = OfAccount::take(world, uid, &request)?.slot;
    let source = request.source;
    Ok(InventoryOperationResult::StorageToInventory { source, target })
}

fn put_gold(
    world: &mut World,
    uid: u32,
    request: StorageGoldPutRequest,
) -> Result<InventoryOperationResult, u16> {
    let amount = OfAccount::put_gold(world, uid, request.amount)?;
    Ok(InventoryOperationResult::InventoryGoldToStorage { amount })
}

fn take_gold(
    world: &mut World,
    uid: u32,
    request: StorageGoldTakeRequest,
) -> Result<InventoryOperationResult, u16> {
    let amount = OfAccount::take_gold(world, uid, request.amount)?;
    Ok(InventoryOperationResult::StorageGoldToInventory { amount })
}
