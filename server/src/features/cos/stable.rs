//! The sale of a transport to a stable (0x70C7).

use packets::agent::pet::{TransportSellRequest, TransportSellResponse, SELLS_TRANSPORT};
use packets::Packet;

use super::transport::{out, rides, send_away, stored};
use crate::features::inventory::api::tell_gold;
use crate::placed::STABLE;
use crate::registrar::{Phases, Registrar};
use crate::talk::{counter, occupation, MENU};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(sell, Phases::GAME);
}

// The original's codes for a transport that is not sold [F OpenVSRO, e404152d5].
const NO_STABLE: u16 = 3;
const NO_TRANSPORT: u16 = 5;
const RIDDEN: u16 = 0x4409;
const NOT_FOR_SALE: u16 = 0x440A;
const LOADED: u16 = 0x440B;

/// A character sells its transport to the stable whose menu it has open. Without a menu
/// it gets no answer [F OpenVSRO, e404152d5].
fn sell(world: &mut World, session: SessionId, asked: TransportSellRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if occupation(world, uid) != MENU {
        return Err(Reason::NotHandled);
    }
    let price = price(world, uid, &asked);
    if let Ok(price) = price {
        let player = world.player_mut(uid).expect("who asks is a player");
        player.character.gold += price;
        tell_gold(world, uid, 0);
        send_away(world, uid);
    }
    let answer = TransportSellResponse {
        result: if price.is_ok() { 1 } else { 2 },
        kind: price.is_ok().then_some(asked.kind),
        error_code: price.err(),
    };
    world.send(session, Packet::TransportSellResponse(answer));
    Ok(())
}

/// What the stable gives the character `uid` for its transport, or the code of the
/// refusal.
fn price(world: &World, uid: u32, asked: &TransportSellRequest) -> Result<u64, u16> {
    /// [F OpenVSRO, e404152d5].
    const MOST: u64 = 10_000_000;
    counter(world, uid, asked.npc_unique_id, STABLE).map_err(|_| NO_STABLE)?;
    let transport = out(world, uid).and_then(|_| stored(world, uid));
    let transport = transport.filter(|_| asked.kind == SELLS_TRANSPORT);
    let transport = transport.ok_or(NO_TRANSPORT)?;
    let row = world.refdata().row(transport.ref_id);
    let price = row.and_then(|row| row.sell_price()).ok_or(NOT_FOR_SALE)?;
    if !transport.bag.is_empty() {
        return Err(LOADED);
    }
    if rides(world, uid) {
        return Err(RIDDEN);
    }
    Ok(price.clamp(1, MOST))
}
