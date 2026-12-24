//! An account's storage, opened at a warehouse (0x703C) the way the vSRO
//! server opens it: the storage's gold (0x3047), its items as one item
//! section (0x3049) and the end (0x3048), once per session. Both captured
//! openings show these three frames and nothing else [V capture, peer vSRO].
//! A second request in the session is refused as the original expects: with
//! no answer when its byte is 1, otherwise with 0xB03C `02 0E1C` (A6)
//! [V original handler].

use bytes::Bytes;
use packets::agent::storage::{
    write_storage_items, StorageDataBegin, StorageDataChunk, StorageDataEnd, StorageDataRequest,
    StorageDataResponse,
};
use packets::Packet;

use crate::features::npc::api as npc;
use crate::held::{held_item, report_unknown, report_unwritable};
use crate::placed::options;
use crate::registrar::{Phases, Registrar};
use crate::store::STORAGE_SIZE;
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(open, Phases::GAME);
}

/// A warehouse's talk option, storage, as the vSRO server offers it at the
/// Jangan warehouses ([`options`]).
const STORAGE_OPTION: u8 = 0x03;

/// The original's code for a storage it has loaded already.
const ALREADY_LOADED: u16 = 0x1C0E;

/// 0x703C. At a warehouse the client was shown, the storage is sent once.
fn open(world: &mut World, session: SessionId, request: StorageDataRequest) -> Result<(), Reason> {
    let warehouse = npc::shown(world, session, request.npc_unique_id)
        .is_some_and(|ref_id| options(world.refdata(), ref_id).contains(&STORAGE_OPTION));
    if !warehouse {
        return Err(Reason::NotHandled);
    }
    let Some(storage) = world.storage_to_send(session) else {
        if request.unknown != 1 {
            let refused = StorageDataResponse {
                result: 2,
                error: Some(ALREADY_LOADED),
            };
            world.send(session, Packet::StorageDataResponse(refused));
        }
        return Ok(());
    };
    let refdata = world.refdata();
    let items: Vec<_> = storage
        .items
        .iter()
        .filter_map(|item| held_item(item, refdata))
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
