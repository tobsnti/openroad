//! A trade between two characters: one asks (0x7081), the other says yes in
//! its 0x3080 popup, and in the window each puts items and gold into its offer,
//! locks it, and agrees. The steps, their codes and the order of the packets
//! are the original's [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: the
//! trades of 2026-08-20].
//!
//! Idea: a trade owns nothing. It is the list of what each side offers
//! ([`state`]), so a trade that ends early just goes away. With the last yes
//! both offers change hands within that one handler ([`hand_over`]), so the
//! store writes both characters or neither.
//!
//! The original keeps a trade byte per player. Here it follows from the open
//! trades and the open questions, so it cannot go stale.
//!
//! [`hand_over`]: super::inventory::api::hand_over

mod invite;
#[cfg(test)]
mod properties;
mod state;
#[cfg(test)]
mod tests;
mod window;

use packets::agent::exchange::ExchangeCanceled;
use packets::agent::ingame::PETITION_EXCHANGE;
use packets::Packet;

use crate::question::{self, Question};
use crate::registrar::Registrar;
use crate::world::{SessionId, World};
use state::Trades;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Trades>();
    r.on_leave(gone);
    r.on_interrupt(gone);
    r.dimension("occupation", occupation);
    invite::register(r);
    window::register(r);
}

// Why a trade ends, as 0x3088 tells both [F OpenVSRO, 3fd41c714]
// [V capture, peer vSRO].
/// A trader left the world, died or asked to log out.
const TRADER_GONE: u16 = 0x182B;
const CALLED_OFF: u16 = 0x182C;

/// The original's trade byte: 1 for who asks or is asked, 2 for who trades
/// [F OpenVSRO, 3fd41c714].
fn occupation(world: &World, uid: u32) -> u8 {
    if world.state::<Trades>().of(uid).is_some() {
        2
    } else {
        u8::from(asked(world, uid).is_some())
    }
}

/// The open question about a trade that the character `uid` asks or is asked.
fn asked(world: &World, uid: u32) -> Option<&Question> {
    question::busy_with(world, uid).find(|q| q.petition.petition == PETITION_EXCHANGE)
}

fn gone(world: &mut World, uid: u32) {
    end(world, uid, TRADER_GONE);
}

/// Ends the trade of the character `uid`, open or only asked for, and tells
/// both traders why. Whether there was one.
fn end(world: &mut World, uid: u32, code: u16) -> bool {
    let traders = match asked(world, uid).map(|q| [q.asker(), q.target]) {
        Some([asker, target]) => {
            question::withdraw(world, target);
            Some([asker, target])
        }
        None => world.state_mut::<Trades>().close(uid),
    };
    if let Some(traders) = traders {
        call_off(world, traders, code);
    }
    traders.is_some()
}

/// 0x3088 to both `traders`.
fn call_off(world: &mut World, traders: [u32; 2], code: u16) {
    let ended = ExchangeCanceled { code: Some(code) };
    tell_both(world, traders, Packet::ExchangeCanceled(ended));
}

/// Sends `packet` to those of the two `traders` that are in the game.
fn tell_both(world: &mut World, traders: [u32; 2], packet: Packet) {
    let sessions: Vec<SessionId> = traders
        .into_iter()
        .filter_map(|uid| world.session_of(uid))
        .collect();
    world.broadcast(&sessions, packet);
}

/// Sends `packet` to the character `uid`, if it is in the game.
fn tell(world: &mut World, uid: u32, packet: Packet) {
    if let Some(session) = world.session_of(uid) {
        world.send(session, packet);
    }
}
