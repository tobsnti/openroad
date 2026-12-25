//! What a rider does with its horse, how the horse recovers, and what happens to
//! it when its rider dies or leaves.

use std::collections::BTreeMap;

use packets::agent::ingame::BARS_SOURCE_REGEN;
use packets::agent::pet::{
    PetActionRequest, PetMountRequest, PetPlayerMounted, PetTerminateRequest, PetTerminateResponse,
};
use packets::agent::prelude::MovementRequest;
use packets::Packet;

use crate::features::movement::api::{dismount, face, go, mount, tell_mount_hp};
use crate::mount::Mount;
use crate::registrar::{Phases, Registrar};
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<UnderWay>();
    r.handle(ride, Phases::GAME);
    r.handle(change_seat, Phases::GAME);
    r.handle(send_away, Phases::GAME);
    r.timer(Stage::Timers, recover);
    r.on_interrupt(dies);
    r.on_leave(leaves);
    r.on_enter(arrives);
}

/// What the riders on their way to another place get back there, by the id of
/// the character.
#[derive(Default)]
struct UnderWay(BTreeMap<u32, Mount>);

/// 0x70C5: the mount walks or turns for its rider, as a character on foot does
/// at 0x7021 and 0x7024. Not for who trades, has or visits a stall or talks to
/// an NPC [F OpenVSRO, 3fd41c714].
fn ride(world: &mut World, session: SessionId, request: PetActionRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let mount = world.mount(uid);
    let mount = mount.filter(|_| world.occupation(uid) == 0);
    let rides = |named| mount.is_some_and(|mount| mount.uid == named);
    match request {
        PetActionRequest::Movement {
            pet_unique_id,
            region,
            x,
            y,
            z,
        } if rides(pet_unique_id) => {
            go(world, uid, MovementRequest::ToLocation { region, x, y, z });
        }
        PetActionRequest::Turn {
            pet_unique_id,
            heading,
        } if rides(pet_unique_id) => face(world, uid, heading),
        PetActionRequest::Movement { .. } | PetActionRequest::Turn { .. } => {}
        _ => return Err(Reason::NotHandled),
    }
    Ok(())
}

// Why a rider does not change its seat (0xB0CB) or send its horse away (0xB0C6)
// [F OpenVSRO, 3fd41c714].
const NONE_NAMED: u16 = 3;
const NOT_POSSIBLE: u16 = 5;
const NOT_ITS_OWN: u16 = 7;

/// 0x70CB: into the saddle or out of it. The vSRO server took any other kind than
/// 1 for the way out [V capture, peer vSRO]. Who has a horse is on it already.
fn change_seat(
    world: &mut World,
    session: SessionId,
    request: PetMountRequest,
) -> Result<(), Reason> {
    const GET_ON: u8 = 1;
    let uid = world.uid(session)?;
    let gets_on = request.mount_state == GET_ON;
    if !gets_on && dismount(world, uid) {
        return Ok(());
    }
    let error_code = match request.cos_unique_id {
        0 if gets_on => NONE_NAMED,
        named if gets_on && named != world.mover(uid) => NOT_ITS_OWN,
        _ => NOT_POSSIBLE,
    };
    let answer = PetPlayerMounted {
        result: 2,
        player_unique_id: None,
        is_mounting: None,
        riding_unique_id: None,
        error_code: Some(error_code),
    };
    world.send(session, Packet::PetPlayerMounted(answer));
    Ok(())
}

/// 0x70C6: the rider sends its horse away, from under itself.
fn send_away(
    world: &mut World,
    session: SessionId,
    request: PetTerminateRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let gone = request.unique_id == world.mover(uid) && dismount(world, uid);
    let answer = PetTerminateResponse {
        result: if gone { 1 } else { 2 },
        error_code: (!gone).then_some(NOT_POSSIBLE),
    };
    world.send(session, Packet::PetTerminateResponse(answer));
    Ok(())
}

/// Every 4 s a horse that stands regains 1.6 % of its HP [F OpenVSRO,
/// 3fd41c714]. That it does so on its rider's beat is our simplification.
fn recover(world: &mut World) {
    const EVERY: u64 = 4 * STEPS_PER_SECOND;
    let now = world.steps();
    let players = world.players();
    let standing = players.filter(|(_, p)| p.walk.is_none() && fires(now - p.beat, EVERY));
    let mounts = standing.filter_map(|(uid, _)| Some((uid, world.mount(uid)?)));
    for (uid, mount) in mounts.collect::<Vec<_>>() {
        let row = world.refdata().mount(mount.ref_id);
        let max = row.expect("a mount has its row").max_hp;
        if mount.hp < max {
            let hp = max.min(mount.hp + max * 16 / 1000);
            world.mount_mut(uid).expect("listed above").hp = hp;
            tell_mount_hp(world, uid, BARS_SOURCE_REGEN);
        }
    }
}

/// Who dies falls out of the saddle; who asks to log out stays in it.
fn dies(world: &mut World, uid: u32) {
    if world.player(uid).is_some_and(|player| player.dead) {
        dismount(world, uid);
    }
}

/// The character `uid` leaves, and its horse with it. If it only goes to another
/// place, it finds the horse there again.
fn leaves(world: &mut World, uid: u32) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let (character, mount) = (player.character.id, world.mount(uid));
    let teleports = world.session_of(uid).is_some();
    let under_way = &mut world.state_mut::<UnderWay>().0;
    match mount.filter(|_| teleports) {
        Some(mount) => under_way.insert(character, mount),
        None => under_way.remove(&character),
    };
    dismount(world, uid);
}

/// The horse that came along has a new unique id and the HP it had.
fn arrives(world: &mut World, uid: u32) {
    let player = world.player(uid);
    let character = player.expect("who is in the game is a player").character.id;
    let came_along = world.state_mut::<UnderWay>().0.remove(&character);
    if let Some(Mount { ref_id, hp, .. }) = came_along {
        mount(world, uid, ref_id, hp);
    }
}
