//! The items that build in a fortress in the war (TypeID 3/3/3/8): a barricade for a guild that
//! holds a fortress, and a command post for one that attacks. The checks, their order and their
//! codes are the original's [F OpenVSRO, e404152d5].

use packets::agent::prelude::ItemUseRequest;
use packets::agent::siege_request::{SiegeDone, SiegeResponse};
use packets::Packet;
use sro_textdata::characterdata::StructureKind;

use super::structures::{self, kind_of};
use super::{defends, holds, war};
use crate::refdata::SiegePlace;
use crate::registrar::Registrar;
use crate::walk::distance;
use crate::world::World;

/// No such place, nobody of a guild, or a place where nothing can become a command post.
const NOT_THERE: u16 = 2;
const NOT_BUILT_HERE: u16 = 0x18D6;
const OTHER_FORTRESS: u16 = 0x18D7;
const TOO_FAR: u16 = 0x18D8;
const NO_WAR: u16 = 0x18E2;
const NO_ATTACKER: u16 = 0x18E3;
const NO_FORTRESS: u16 = 0x18E5;
const NO_RIGHT: u16 = 0x18E6;
const HAS_A_POST: u16 = 0x18E8;
const ALL_BUILT: u16 = 0x18EF;
const TAKEN: u16 = 0x18F1;
const STANDS: u16 = 0x18F4;

pub(super) fn register(r: &mut Registrar) {
    r.item_with((3, 3, 3, 8), may_build, build);
}

fn may_build(world: &World, uid: u32, request: &ItemUseRequest) -> Result<(), u16> {
    if !war::is_on(world) {
        return Err(NO_WAR);
    }
    let ItemUseRequest::WithPlace {
        slot,
        fortress,
        place,
        ..
    } = *request
    else {
        return Err(NOT_THERE);
    };
    let place = place_of(world, place).ok_or(NOT_THERE)?;
    let refdata = world.refdata();
    let character = &world.player(uid).ok_or(NOT_THERE)?.character;
    let item = character.bag.iter().find(|item| item.slot == slot);
    let item = item.and_then(|item| refdata.item(item.ref_id));
    let there = refdata.ground.named(&place.name);
    let (item, there) = item.zip(there).ok_or(NOT_THERE)?;
    if distance(character.position, there) > item.attack_reach().unwrap_or(0.0) {
        return Err(TOO_FAR);
    }
    let is_post = match kind_of(world, place) {
        Some(StructureKind::CommandPost) => true,
        Some(StructureKind::Barricade) => false,
        _ => return Err(NOT_BUILT_HERE),
    };
    let guild = world.guild_of(uid).ok_or(NOT_THERE)?;
    match (is_post, holds(world, guild)) {
        (true, true) => return Err(NO_ATTACKER),
        (false, false) => return Err(NO_FORTRESS),
        _ => {}
    }
    let members = world.known_guild(guild).ok_or(NOT_THERE)?.members;
    let mut members = members.iter();
    let member = members.find(|member| member.member_id == character.id);
    let post = member.ok_or(NOT_THERE)?.fortress_position;
    // The item has the posts whose members build with it, one bit for each.
    if item.param(5).unwrap_or(0) & i64::from(post) == 0 {
        return Err(NO_RIGHT);
    }
    if fortress != place.fortress_id {
        return Err(OTHER_FORTRESS);
    }
    if !is_post {
        return room_for_barricade(world, place);
    }
    room_for_post(world, place, guild)?;
    let is_ally = defends(world, uid, place.fortress_id);
    (!is_ally).then_some(()).ok_or(NO_ATTACKER)
}

fn place_of(world: &World, id: u32) -> Option<&SiegePlace> {
    let mut places = world.refdata().siege_places.iter();
    places.find(|place| place.id == id)
}

/// Whether a barricade can be built at the place. A fortress has only so many at a time.
fn room_for_barricade(world: &World, place: &SiegePlace) -> Result<(), u16> {
    let mut rows = world.refdata().fortresses().iter();
    let row = rows.find(|row| row.id == place.fortress_id);
    let most = row.ok_or(OTHER_FORTRESS)?.barricades as usize;
    let built = structures::of(world, place.fortress_id).map(|(.., structure)| structure);
    let built: Vec<u32> = built
        .filter(|structure| structure.kind == StructureKind::Barricade)
        .map(|structure| structure.place)
        .collect();
    match built.contains(&place.id) {
        _ if built.len() >= most => Err(ALL_BUILT),
        true => Err(STANDS),
        false => Ok(()),
    }
}

/// Whether the guild can have its command post at the place, the only one that it has there.
fn room_for_post(world: &World, place: &SiegePlace, guild: u32) -> Result<(), u16> {
    let standing = || structures::of(world, place.fortress_id).map(|(.., structure)| structure);
    if standing().any(|structure| structure.guild == guild) {
        return Err(HAS_A_POST);
    }
    let there = standing().find(|structure| structure.place == place.id);
    if there.ok_or(NOT_THERE)?.guild != 0 {
        return Err(TAKEN);
    }
    place.next.map(|_| ()).ok_or(NOT_THERE)
}

/// The structure stands at once. Its builder hears of it as of an answer to a request
/// ([`SiegeResponse`]).
fn build(world: &mut World, uid: u32, request: ItemUseRequest) {
    let ItemUseRequest::WithPlace { place, .. } = request else {
        return;
    };
    let place = place_of(world, place).cloned();
    let (Some(place), Some(guild)) = (place, world.guild_of(uid)) else {
        return;
    };
    structures::build(world, &place, guild);
    let fortress_id = place.fortress_id;
    let built = match kind_of(world, &place) {
        Some(StructureKind::CommandPost) => SiegeDone::Upgraded {
            fortress_id,
            place: place.id,
            choice: 0,
        },
        _ => SiegeDone::Built {
            fortress_id,
            place: place.id,
        },
    };
    if let Some(session) = world.session_of(uid) {
        world.send(session, Packet::SiegeResponse(SiegeResponse::Done(built)));
    }
}
