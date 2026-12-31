//! What whoever is in a match may not do meanwhile, and what it is told then [F OpenVSRO,
//! e404152d5].
//!
//! Idea: the features behind the requests know nothing of the matches. The registrar asks here
//! first ([`Registrar::bars_request`]), so what a match bars stands here alone. Most of that only
//! the Battle Arena bars. In Capture the Flag nobody rides either, for that is in a cave.

use packets::agent::cape::{cape_error, CapeRequest, CapeResponse};
use packets::agent::guild_war::{GuildWarStartAck, GuildWarStartRequest};
use packets::agent::ingame::PartyInviteRequest;
use packets::agent::party::{
    PartyCreateResponse, PartyCreationRequest, PartyInviteResponse, PartyMatchCreationRequest,
    PartyMatchCreationResponse, PartyMatchJoinAck, PartyMatchJoinRequest,
};
use packets::agent::prelude::{ItemUseRequest, ItemUseResponse};
use packets::agent::siege_request::{SiegeReturnRequest, SiegeReturnResponse};
use packets::Packet;

use super::matches;
use crate::registrar::Registrar;
use crate::world::World;

/// The TypeIDs of the scrolls that call a mount or a transport.
const CALLS: (u32, u32, u32, u32) = (3, 3, 3, 2);

const NO_RETURN: u16 = 0x187A;
const NO_MOUNT: u16 = 0x1879;
const NO_WAY_TO_FORTRESS: u16 = 0x7C09;
const OTHER_TEAM: u16 = 0x2C28;
const NO_BOARD: u16 = 0x2C29;
const NO_SUIT: u16 = 0x18A2;
const NO_WAR_IN_ARENA: u16 = 0x4C7A;
/// The original client has no text for it.
const NO_WAR_IN_FLAG_WAR: u16 = 0x4C79;

pub(super) fn register(r: &mut Registrar) {
    r.bars_request::<ItemUseRequest>(no_scroll);
    r.bars_request::<SiegeReturnRequest>(|world, uid, _| {
        let refused = SiegeReturnResponse::of(Err(NO_WAY_TO_FORTRESS));
        in_arena(world, uid).then(|| vec![Packet::SiegeReturnResponse(refused)])
    });
    r.bars_request::<PartyCreationRequest>(|world, uid, request| {
        let refused = PartyCreateResponse {
            result: 2,
            leader_join_id: None,
            error_code: Some(OTHER_TEAM),
        };
        let barred = are_opponents(world, uid, request.unique_id);
        barred.then(|| vec![Packet::PartyCreateResponse(refused)])
    });
    r.bars_request::<PartyInviteRequest>(|world, uid, request| {
        let refused = PartyInviteResponse {
            result: 2,
            error_code: Some(OTHER_TEAM),
        };
        let barred = are_opponents(world, uid, request.unique_id);
        barred.then(|| vec![Packet::PartyInviteResponse(refused)])
    });
    r.bars_request::<PartyMatchCreationRequest>(|world, uid, _| {
        let refused = PartyMatchCreationResponse {
            result: 2,
            error_code: Some(NO_BOARD),
            entry: None,
        };
        in_arena(world, uid).then(|| vec![Packet::PartyMatchCreationResponse(refused)])
    });
    r.bars_request::<PartyMatchJoinRequest>(|world, uid, _| {
        let refused = PartyMatchJoinAck {
            result: 2,
            join_result: None,
            error_code: Some(NO_BOARD),
        };
        in_arena(world, uid).then(|| vec![Packet::PartyMatchJoinAck(refused)])
    });
    r.bars_request::<CapeRequest>(no_cape);
    r.bars_request::<GuildWarStartRequest>(no_war);
    r.bars_suit(|world, uid| in_arena(world, uid).then_some(NO_SUIT));
}

/// Whether the character `uid` is in a Battle Arena.
fn in_arena(world: &World, uid: u32) -> bool {
    let player = world.player(uid);
    player.is_some_and(|player| world.refdata().is_arena(player.character.position.layer))
}

/// Whether the characters `a` and `b` are in the two teams of a Battle Arena.
fn are_opponents(world: &World, a: u32, b: u32) -> bool {
    let side = |uid| matches::side(world, uid);
    in_arena(world, b) && side(a) != side(b)
}

/// No scroll leads out of an arena, and none calls a mount or a transport into it.
fn no_scroll(world: &World, uid: u32, request: &ItemUseRequest) -> Option<Vec<Packet>> {
    let bag = &world.player(uid)?.character.bag;
    let item = bag.iter().find(|item| item.slot == request.slot())?;
    let row = world.refdata().item(item.ref_id)?;
    let code = if row.is_return_scroll() || row.den_gate().is_some() {
        NO_RETURN
    } else if row.type_ids() == Some(CALLS) {
        NO_MOUNT
    } else {
        return None;
    };
    let refused = ItemUseResponse::Error { code };
    in_arena(world, uid).then(|| vec![Packet::ItemUseResponse(refused)])
}

/// Nobody puts a cape on, but who is at that already may give it up. In an arena the original
/// bars it only from the beginning of the fight on.
fn no_cape(world: &World, uid: u32, request: &CapeRequest) -> Option<Vec<Packet>> {
    let refused = CapeResponse::Refused {
        code: cape_error::ON,
    };
    let barred = request.cape != 0 && world.in_match(uid).is_some();
    barred.then(|| vec![Packet::CapeResponse(refused)])
}

/// No guild declares war on another. The two masters have to stand close together for that, so
/// both are in the match.
fn no_war(world: &World, uid: u32, _: &GuildWarStartRequest) -> Option<Vec<Packet>> {
    world.in_match(uid)?;
    let code = if in_arena(world, uid) {
        NO_WAR_IN_ARENA
    } else {
        NO_WAR_IN_FLAG_WAR
    };
    let refused = GuildWarStartAck::of(Err(code));
    Some(vec![Packet::GuildWarStartAck(refused)])
}
