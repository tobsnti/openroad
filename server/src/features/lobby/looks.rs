//! The item that gives a character other looks (TypeID 3/3/13/9), as the lobby gave it its first.

use packets::agent::prelude::ItemUseRequest;

use super::creation::shaped;
use crate::features::travel::api as travel;
use crate::registrar::Registrar;
use crate::world::World;

/// The slots for armour, and the one for the suit of a job.
const FOR_ONE_SEX: [u8; 7] = [0, 1, 2, 3, 4, 5, 8];

const NOT_THESE: u16 = 2;
/// It wears what is for its sex.
const DRESSED: u16 = 0x1892;

pub(super) fn register(r: &mut Registrar) {
    r.item_with((3, 3, 13, 9), may_change, change);
}

/// Any model of its own country, but the other sex only with neither armour nor a suit nor an
/// avatar on [F OpenVSRO, e404152d5]. The height and the volume are those the lobby takes.
fn may_change(world: &World, uid: u32, _: u32, request: &ItemUseRequest) -> Result<(), u16> {
    let (Some(player), &ItemUseRequest::WithLooks { model, scale, .. }) =
        (world.player(uid), request)
    else {
        return Err(NOT_THESE);
    };
    let (character, refdata) = (&player.character, world.refdata());
    let its_country = refdata.country(character.ref_id);
    if refdata.character(model).is_none() || refdata.country(model) != its_country || !shaped(scale)
    {
        return Err(NOT_THESE);
    }
    let sex = |model| refdata.row(model).and_then(|row| row.gender());
    let mut worn = character.equipment.iter();
    let dressed = !character.avatar.is_empty() || worn.any(|item| FOR_ONE_SEX.contains(&item.slot));
    if dressed && sex(model) != sex(character.ref_id) {
        return Err(DRESSED);
    }
    Ok(())
}

/// The character comes into the world anew where it stands, for whoever sees it reads its looks
/// only as it appears.
fn change(world: &mut World, uid: u32, _: u32, request: ItemUseRequest) {
    let (Some(player), ItemUseRequest::WithLooks { model, scale, .. }) =
        (world.player_mut(uid), request)
    else {
        return;
    };
    let character = &mut player.character;
    (character.ref_id, character.scale) = (model, scale);
    let here = character.position;
    travel::start_teleport(world, uid, here);
}
