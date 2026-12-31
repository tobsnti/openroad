//! Leaving a party (0x7061) and expelling a member (0x7063). Neither has an
//! answer of its own: all members hear 0x3864, and who may not do it hears
//! nothing [F OpenVSRO, 3fd41c714].

use packets::agent::party::{PartyKickRequest, PartyLeave};

use super::roster::{self, party_of, Why};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(leave, Phases::GAME);
    r.handle(expel, Phases::GAME);
    r.on_draft(|world, uid| {
        if let Some((number, place)) = party_of(world, uid) {
            roster::leave(world, number, place, Why::Left);
        }
    });
}

/// 0x7061.
fn leave(world: &mut World, session: SessionId, _: PartyLeave) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (number, place) = party_of(world, uid).ok_or(Reason::NotHandled)?;
    roster::leave(world, number, place, Why::Left);
    Ok(())
}

/// 0x7063: the leader expels the member with the JID `join_id`, but not
/// itself.
fn expel(world: &mut World, session: SessionId, request: PartyKickRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (number, own) = party_of(world, uid).ok_or(Reason::NotHandled)?;
    match roster::party(world, number).place(request.join_id) {
        Some(place) if own == 0 && place != 0 => {
            roster::leave(world, number, place, Why::Expelled);
            Ok(())
        }
        _ => Err(Reason::NotHandled),
    }
}
