//! What the client of a pet's owner does with the pet on its own: it has a wolf attack
//! what its owner hits, and sends a grab pet for what lies around. The server only
//! keeps what the pet is set to.

use packets::agent::pet::{
    CosKind, PetSettingsChangeRequest, PetSettingsChangeResponse, PET_SETTINGS_TYPE_CASH,
    PET_SETTINGS_TYPE_GOLD,
};
use packets::Packet;

use super::own;
use super::pets::stored_mut;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(set, Phases::GAME);
}

/// What a new pet of this `kind` is set to: a wolf attacks (1), and a grab pet would
/// pick up gold, gear and the rest (1, 2 and 4), but not until it is told to (0x80)
/// [F OpenVSRO, 3fd41c714].
pub(super) fn at_first(kind: CosKind) -> u32 {
    match kind {
        CosKind::GrowthPet => 1,
        _ => 7,
    }
}

/// 0x7420: the pet is set to something else, and its owner is told so (0xB420). Any
/// number will do [F OpenVSRO, e404152d5].
fn set(
    world: &mut World,
    session: SessionId,
    request: PetSettingsChangeRequest,
) -> Result<(), Reason> {
    /// The pet is not the character's own, or of another kind.
    const NO_SUCH_PET: u16 = 3;
    let uid = world.uid(session)?;
    let PetSettingsChangeRequest {
        unique_id,
        settings_type,
        settings,
    } = request;
    let kind = match settings_type {
        PET_SETTINGS_TYPE_GOLD => Some(CosKind::GrowthPet),
        PET_SETTINGS_TYPE_CASH => Some(CosKind::GrabPet),
        _ => None,
    };
    let pet = own(world, uid, unique_id).filter(|pet| Some(pet.kind) == kind);
    let summoner = pet.map(|pet| pet.summoner);
    if let Some(summoner) = summoner {
        stored_mut(world, summoner).settings = settings;
    }
    let is_set = summoner.is_some();
    let answer = PetSettingsChangeResponse {
        result: if is_set { 1 } else { 2 },
        unique_id: is_set.then_some(unique_id),
        settings_type: is_set.then_some(settings_type),
        settings: is_set.then_some(settings),
        error_code: (!is_set).then_some(NO_SUCH_PET),
    };
    world.send(session, Packet::PetSettingsChangeResponse(answer));
    Ok(())
}
