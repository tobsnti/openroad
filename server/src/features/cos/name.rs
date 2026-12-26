//! A pet gets its name (0x7117), once and for good.

use packets::agent::pet::{
    PetRenameRequest, PetRenameResponse, PetUpdate, PetUpdatePayload, PET_UPDATE_RENAMED,
};
use packets::Packet;

use super::first_of;
use super::pets::Pets;
use crate::names;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(give, Phases::GAME);
}

// Why a pet gets no name (0xB117) [F OpenVSRO, 3fd41c714].
const NOT_POSSIBLE: u16 = 5;
const NAME_NOT_ALLOWED: u16 = 0x440E;
const NOT_ITS_OWN: u16 = 3;
const NAME_TAKEN: u16 = 0x440F;

/// 0x7117. Whoever sees the pet is told its name (0x30C9). Its owner is answered only
/// if it gets none (0xB117).
fn give(world: &mut World, session: SessionId, request: PetRenameRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let PetRenameRequest { unique_id, name } = request;
    if let Err(code) = may_give(world, uid, unique_id, &name) {
        let refused = PetRenameResponse {
            result: 2,
            error_code: Some(code),
        };
        world.send(session, Packet::PetRenameResponse(refused));
        return Ok(());
    }
    let pet = world.companion_mut(unique_id).expect("it was asked for");
    pet.name.clone_from(&name);
    let summoner = pet.summoner;
    let stored = world.state_mut::<Pets>().0.get_mut(summoner);
    stored.expect("it was called").name.clone_from(&name);
    let named = PetUpdate {
        unique_id,
        update_type: PET_UPDATE_RENAMED,
        payload: PetUpdatePayload::Renamed { name },
    };
    let observers = world.observers(unique_id);
    world.broadcast(&observers, Packet::PetUpdate(named));
    Ok(())
}

/// Whether the character `uid` can call the pet `pet` by `name`. The questions stand
/// in the original's order. That capitals make no other name is ours [U].
fn may_give(world: &World, uid: u32, pet: u32, name: &str) -> Result<(), u16> {
    let own = world.companion(pet).filter(|pet| pet.owner == uid);
    let has_one = own.is_some_and(|pet| !pet.name.is_empty());
    let mut pets = world.state::<Pets>().0.iter();
    let taken = pets.any(|(_, pet)| pet.name.eq_ignore_ascii_case(name));
    first_of([
        (!(1..=12).contains(&name.len()), NOT_POSSIBLE),
        (!names::is_allowed(name), NAME_NOT_ALLOWED),
        (own.is_none(), NOT_ITS_OWN),
        (has_one, NOT_POSSIBLE),
        (taken, NAME_TAKEN),
    ])
}
