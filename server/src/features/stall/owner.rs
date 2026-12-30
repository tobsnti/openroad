//! What the owner of a stall does: it opens it (0x70B1), changes what it sells
//! and how (0x70BA), and closes it (0x70B2) [F OpenVSRO, 3fd41c714].

use packets::agent::stall::{
    EntityStallCreate, EntityStallDestroy, EntityStallTitleUpdate, StallCreateRequest,
    StallCreateResponse, StallDestroyRequest, StallDestroyResponse, StallUpdateAck,
    StallUpdateRequest, StallUpdateResponse,
};
use packets::agent::stall_network::stall_network_entry;
use packets::Packet;

use super::network::in_town;
use super::state::{NewWare, Stall, Stalls, NOT_TRADABLE};
use super::{decoration, is_busy, listing, tell_everyone_at, BUSY};
use crate::features::combat::api::break_off;
use crate::features::movement::api::rise;
use crate::held::held_item;
use crate::outfit::in_suit;
use crate::registrar::{Phases, Registrar};
use crate::spirit;
use crate::store::{Item, BAG_START};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(open, Phases::GAME);
    r.handle(change, Phases::GAME);
    r.handle(shut, Phases::GAME);
}

/// Who rides opens no stall. It may enter another's [F OpenVSRO, 3fd41c714].
const IN_THE_SADDLE: u16 = 0x3C34;
/// A murderer has no stall [F OpenVSRO, e404152d5].
const MURDERER: u16 = 0x3C39;
/// Nor does who wears the suit of a job. It may enter another's
/// [F OpenVSRO, e404152d5: CGObjPC::OnFMarketOpenReq].
const IN_A_JOB: u16 = 0x3C3B;
/// The character has no stall.
const NO_STALL: u16 = 0x3C2A;
/// The original's client has no text for it [F OpenVSRO, 3fd41c714].
const ITS_PET_IS_OUT: u16 = 0x3C3A;
/// It is a devil's spirit, and awake [F OpenVSRO, e404152d5].
const AWAKE: u16 = 0x3C55;
/// Why a stall closes: its owner closed it.
const CLOSED: u16 = 0x3C17;

/// 0x70B1: the character gets up if it sits, whoever sees it is shown the stall,
/// and then its owner is answered. The stall is empty and not on sale yet.
fn open(world: &mut World, session: SessionId, request: StallCreateRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let stall = if is_busy(world, uid) {
        Err(BUSY)
    } else if world.rides(uid) {
        Err(IN_THE_SADDLE)
    } else if world.is_murderer(uid) {
        Err(MURDERER)
    } else if in_job(world, uid) {
        Err(IN_A_JOB)
    } else {
        Stall::new(request.title).and_then(|stall| match world.silenced(uid) {
            Some(told) => {
                world.send(session, told);
                Stall::new(plain_title(world, uid))
            }
            None => Ok(stall),
        })
    };
    let opened = stall.map(|stall| {
        rise(world, uid);
        break_off(world, uid);
        let shown = EntityStallCreate {
            unique_id: uid,
            title: stall.title().to_owned(),
            decoration_id: decoration::of(world, uid),
        };
        world.state_mut::<Stalls>().open(uid, stall);
        let observers = world.observers(uid);
        world.broadcast(&observers, Packet::EntityStallCreate(shown));
    });
    let answer = StallCreateResponse {
        result: if opened.is_ok() { 1 } else { 2 },
        error_code: opened.err(),
    };
    world.send(session, Packet::StallCreateResponse(answer));
    Ok(())
}

fn in_job(world: &World, uid: u32) -> bool {
    let player = world.player(uid);
    player.is_some_and(|player| in_suit(&player.character))
}

/// The title of who may not write one. The original adds one of eleven endings to the name, by
/// chance [F OpenVSRO, e404152d5]; most of them are faces, so this server takes the one in words.
fn plain_title(world: &World, uid: u32) -> String {
    let owner = world.player(uid);
    let owner = owner.expect("a character in the game has a player");
    format!("{}'s Shop", owner.character.name)
}

/// 0x70B2.
fn shut(world: &mut World, session: SessionId, _: StallDestroyRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let closed = close(world, uid, CLOSED);
    let answer = StallDestroyResponse {
        result: if closed { 1 } else { 2 },
        error_code: (!closed).then_some(NO_STALL),
    };
    world.send(session, Packet::StallDestroyResponse(answer));
    Ok(())
}

/// Closes the stall of the character `uid`, if it has one, and tells whoever
/// sees it `why`. The visitors hear nothing else. Whether there was a stall.
pub(super) fn close(world: &mut World, uid: u32, why: u16) -> bool {
    let closed = world.state_mut::<Stalls>().close(uid).is_some();
    if closed {
        let observers = world.observers(uid);
        let gone = EntityStallDestroy {
            unique_id: uid,
            error_code: why,
        };
        world.broadcast(&observers, Packet::EntityStallDestroy(gone));
    }
    closed
}

/// 0x70BA: everyone at the stall hears a change, and its owner alone why one
/// was refused.
fn change(
    world: &mut World,
    session: SessionId,
    request: StallUpdateRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    match changed(world, uid, request) {
        Ok(ack) => {
            let answer = StallUpdateResponse::Success(ack);
            tell_everyone_at(world, uid, Packet::StallUpdateResponse(answer));
        }
        Err(code) => {
            let answer = StallUpdateResponse::Failure {
                result: 2,
                error_code: Some(code),
            };
            world.send(session, Packet::StallUpdateResponse(answer));
        }
    }
    Ok(())
}

/// Does what `request` asks for with the stall of the character `uid`; what is
/// told of it. The 0 behind most kinds is what the original always sends. A stall that is in
/// no town goes on sale all the same, but not into the network [F OpenVSRO, e404152d5].
fn changed(
    world: &mut World,
    uid: u32,
    request: StallUpdateRequest,
) -> Result<StallUpdateAck, u16> {
    let held = match request {
        StallUpdateRequest::ItemAdded { inventory_slot, .. } => in_bag(world, uid, inventory_slot),
        _ => None,
    };
    let sells = held.map_or(Ok(()), |item| sells(world, item));
    let in_town = in_town(world, uid);
    let stall = world.state_mut::<Stalls>().of_mut(uid).ok_or(NO_STALL)?;
    Ok(match request {
        StallUpdateRequest::ItemUpdate {
            stall_slot,
            quantity,
            price,
            ..
        } => {
            stall.reprice(stall_slot, quantity, price)?;
            StallUpdateAck::ItemUpdate {
                stall_slot,
                quantity,
                price,
                error_code: 0,
            }
        }
        StallUpdateRequest::ItemAdded {
            stall_slot,
            quantity,
            price,
            flea_market_tid_group: group,
            ..
        } => {
            stall.put(NewWare {
                slot: stall_slot,
                item: held,
                sells,
                quantity,
                price,
                group,
            })?;
            StallUpdateAck::ItemAdded {
                error_code: 0,
                raw_rows: listing(world, uid),
            }
        }
        StallUpdateRequest::ItemRemoved { stall_slot, .. } => {
            stall.take_out(stall_slot)?;
            StallUpdateAck::ItemRemoved {
                error_code: 0,
                raw_rows: listing(world, uid),
            }
        }
        StallUpdateRequest::FleaMarketMode { mode } => {
            stall.set_mode(mode)?;
            StallUpdateAck::FleaMarketMode { mode }
        }
        StallUpdateRequest::State { is_open, network } => {
            let asks = is_open == 1 && network == stall_network_entry::JOIN;
            stall.put_on_sale(is_open, asks && in_town)?;
            StallUpdateAck::State {
                is_open,
                stall_network_result: match (asks, in_town) {
                    (false, _) => stall_network_entry::NONE,
                    (true, true) => stall_network_entry::JOINED,
                    (true, false) => stall_network_entry::NOT_IN_A_TOWN,
                },
            }
        }
        StallUpdateRequest::Note { note } => {
            stall.set_note(note.clone())?;
            StallUpdateAck::Note { note }
        }
        StallUpdateRequest::Title { title } => {
            stall.rename(title.clone())?;
            // The new title goes to whoever sees the stall, and the answer
            // does not repeat it.
            let renamed = EntityStallTitleUpdate {
                unique_id: uid,
                title,
            };
            let observers = world.observers(uid);
            world.broadcast(&observers, Packet::EntityStallTitleUpdate(renamed));
            StallUpdateAck::Title
        }
    })
}

/// The item in `slot` of the character's bag. What it wears cannot be sold.
fn in_bag(world: &World, uid: u32, slot: u8) -> Option<Item> {
    let bag = &world.player(uid)?.character.bag;
    let item = bag.iter().find(|item| item.slot == slot).copied();
    item.filter(|item| item.slot >= BAG_START)
}

/// Whether `item` can go on sale: its pet is not out, it is no spirit that is awake, players
/// may trade it, and it can be written.
fn sells(world: &World, item: Item) -> Result<(), u16> {
    if world.is_out(&item) {
        return Err(ITS_PET_IS_OUT);
    }
    if spirit::time_left(&item) > 0 {
        return Err(AWAKE);
    }
    let tradable = world.refdata().can_trade(item.ref_id) && held_item(&item, world).is_some();
    tradable.then_some(()).ok_or(NOT_TRADABLE)
}
