//! What a character calls to its side: a COS, as the original has it. An item calls
//! it (0x704C): a horse, in whose saddle its user sits at once, or a pet.
//!
//! A horse is there only under its rider ([`Mount`]): who gets off sends it
//! away, as in the capture of the vSRO server, and nothing of it is stored. It
//! comes along to another place, but a client that leaves loses it
//! [F OpenVSRO, 3fd41c714]. A pet is on its own legs ([`Companion`]), and belongs to
//! the item that calls it (`pets`). A transport is both in turn, and belongs to its
//! owner (`transport`). A guild's mercenaries are on their own legs too, but belong to nothing
//! of their owner's, and go when their time is up (`mercenary`). What a quest has a character
//! catch goes after it as well (`captive`).
//!
//! [`Companion`]: crate::companion::Companion
//! [`Mount`]: crate::mount::Mount

mod bag;
mod battle;
mod border;
mod captive;
mod cure;
mod fetch;
mod follow;
mod growth;
mod hunger;
mod leash;
mod mercenary;
mod name;
mod pets;
mod potion;
mod rent;
mod riding;
mod scroll;
mod settings;
mod stable;
mod tables;
#[cfg(test)]
mod tests;
mod transport;

use packets::agent::ingame::EmoteUpdate;
use packets::agent::ingame::{BODY_STATE_INVISIBLE, BODY_STATE_STEALTH};
use packets::agent::pet::{PetActionRequest, EMOTE_CHARM};
use packets::Packet;

use crate::companion::Companion;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    bag::register(r);
    battle::register(r);
    border::register(r);
    captive::register(r);
    cure::register(r);
    follow::register(r);
    growth::register(r);
    hunger::register(r);
    leash::register(r);
    mercenary::register(r);
    name::register(r);
    pets::register(r);
    potion::register(r);
    rent::register(r);
    riding::register(r);
    scroll::register(r);
    settings::register(r);
    stable::register(r);
    transport::register(r);
    r.handle(command, Phases::GAME);
}

/// 0x70C5: a character has its horse or its pet do something. There is no answer,
/// also not for one that is not its own [F OpenVSRO, 3fd41c714].
fn command(world: &mut World, session: SessionId, request: PetActionRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    match request {
        PetActionRequest::Movement { .. }
        | PetActionRequest::MovementToAngle { .. }
        | PetActionRequest::Turn { .. } => {
            riding::ride(world, uid, request);
        }
        PetActionRequest::Attack {
            pet_unique_id: pet,
            target_unique_id: target,
        } => battle::send(world, uid, pet, target),
        PetActionRequest::ItemPickUp {
            pet_unique_id: pet,
            item_unique_id: item,
        } => fetch::send(world, uid, pet, item),
        PetActionRequest::Follow { pet_unique_id } => follow::call_back(world, uid, pet_unique_id),
        PetActionRequest::Charm { pet_unique_id } => charm(world, uid, pet_unique_id),
        _ => return Err(Reason::NotHandled),
    }
    Ok(())
}

/// The pet of the character `uid` does its trick, and goes on with what it was at.
fn charm(world: &mut World, uid: u32, pet: u32) {
    if beside(world, uid, pet).is_none() {
        return;
    }
    let observers = world.observers(pet);
    let shown = EmoteUpdate {
        unique_id: pet,
        emote: EMOTE_CHARM,
    };
    world.broadcast(&observers, Packet::EmoteUpdate(shown));
}

/// The companion `pet`, if it is one of the character `uid` and lives.
fn beside(world: &World, uid: u32, pet: u32) -> Option<&Companion> {
    let pet = world.companion(pet)?;
    (pet.owner == uid && pet.hp > 0).then_some(pet)
}

/// The same, if an item called it: a pet, and no transport or mercenary.
fn own(world: &World, uid: u32, pet: u32) -> Option<&Companion> {
    beside(world, uid, pet).filter(|pet| pet.kind.is_pet())
}

/// Whether the character `uid` hides by a skill.
fn hides(world: &World, uid: u32) -> bool {
    matches!(
        world.body_state(uid),
        BODY_STATE_STEALTH | BODY_STATE_INVISIBLE
    )
}

/// The code of the first of `refusals` that applies.
fn first_of<const N: usize>(refusals: [(bool, u16); N]) -> Result<(), u16> {
    let refusal = refusals.into_iter().find(|(applies, _)| *applies);
    refusal.map_or(Ok(()), |(_, code)| Err(code))
}
