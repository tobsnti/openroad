//! What a rider does with its mount, how the mount recovers, and what happens to it
//! when its rider dies or leaves. A transport is one as long as its owner sits on it;
//! what is different with it is in `transport`.

use std::collections::BTreeMap;

use packets::agent::ingame::BARS_SOURCE_REGEN;
use packets::agent::job::Job;
use packets::agent::pet::{
    CosKind, PetActionRequest, PetMountRequest, PetPlayerMounted, PetTerminateRequest,
    PetTerminateResponse,
};
use packets::agent::prelude::MovementRequest;
use packets::region::is_dungeon;
use packets::Packet;

use super::{beside, first_of, transport};
use crate::features::buff::api as buff;
use crate::features::combat::api as combat;
use crate::features::movement::api::{dismount, face, go, motion, mount, Motion};
use crate::mount::Mount;
use crate::outfit::worn_suit;
use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::walk::distance;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<UnderWay>();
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

/// The mount walks or turns for its rider, as a character on foot does at 0x7021
/// and 0x7024. Not for who trades, has or visits a stall or talks to an NPC
/// [F OpenVSRO, 3fd41c714], and a frozen or stunned one does not walk
/// [F OpenVSRO, e404152d5].
pub(super) fn ride(world: &mut World, uid: u32, request: PetActionRequest) {
    let mount = world.mount(uid);
    let mount = mount.filter(|_| world.occupation(uid) == 0);
    let rides = |named| mount.is_some_and(|mount| mount.uid == named);
    let goes = |named| rides(named) && !combat::held(world, named);
    match request {
        PetActionRequest::Movement {
            pet_unique_id,
            region,
            x,
            y,
            z,
        } if goes(pet_unique_id) => {
            go(world, uid, MovementRequest::ToLocation { region, x, y, z });
        }
        PetActionRequest::MovementToAngle {
            pet_unique_id,
            angle,
        } if goes(pet_unique_id) => go(world, uid, MovementRequest::ToAngle { angle }),
        PetActionRequest::Turn {
            pet_unique_id,
            heading,
        } if rides(pet_unique_id) => face(world, uid, heading),
        _ => {}
    }
}

// Why a character does not change its seat (0xB0CB) or send its mount away (0xB0C6)
// [F OpenVSRO, 3fd41c714].
const CASTS: u16 = 2;
const NONE_NAMED: u16 = 3;
const TOO_FAR: u16 = 4;
const NOT_POSSIBLE: u16 = 5;
const NOT_ITS_OWN: u16 = 7;
const NO_MOUNT: u16 = 8;
const NOT_FOR_HUNTERS: u16 = 10;
const FIGHTS: u16 = 11;
const HIDES: u16 = 12;

/// 0x70CB: into the saddle of a transport, or out of any. The vSRO server took any other
/// kind than 1 for the way out [V capture, peer vSRO]. Who has a horse is on it already.
fn change_seat(
    world: &mut World,
    session: SessionId,
    request: PetMountRequest,
) -> Result<(), Reason> {
    const GET_ON: u8 = 1;
    let uid = world.uid(session)?;
    let named = request.cos_unique_id;
    let changed = if request.mount_state == GET_ON {
        may_get_on(world, uid, named).map(|()| transport::step_up(world, uid, named))
    } else if transport::rides(world, uid) {
        transport::step_down(world, uid);
        Ok(())
    } else {
        dismount(world, uid).then_some(()).ok_or(NOT_POSSIBLE)
    };
    if let Err(code) = changed {
        let answer = PetPlayerMounted {
            result: 2,
            player_unique_id: None,
            is_mounting: None,
            riding_unique_id: None,
            error_code: Some(code),
        };
        world.send(session, Packet::PetPlayerMounted(answer));
    }
    Ok(())
}

/// Whether the character `uid` can get on the COS `named`. The questions stand in the
/// original's order [F OpenVSRO, e404152d5].
fn may_get_on(world: &World, uid: u32, named: u32) -> Result<(), u16> {
    const REACH: f32 = 30.0;
    let ridden = world.mount(uid).is_some_and(|mount| mount.uid == named);
    let on_foot = beside(world, uid, named);
    let is_transport = on_foot.is_some_and(|cos| cos.kind == CosKind::Transport);
    let character = &world.player(uid).expect("who asks is a player").character;
    let here = character.position;
    let is_near = |there: Position| {
        is_dungeon(here.region) == is_dungeon(there.region) && distance(here, there) <= REACH
    };
    first_of([
        (motion(world, uid) != Motion::Stands, NOT_POSSIBLE),
        (combat::fights(world, uid), FIGHTS),
        (named == 0, NONE_NAMED),
        (!ridden && on_foot.is_none(), NOT_ITS_OWN),
        (combat::casts(world, uid), CASTS),
        (world.rides(uid), NOT_POSSIBLE),
        (!is_transport, NO_MOUNT),
        (
            worn_suit(world.refdata(), character) == Some(Job::Hunter),
            NOT_FOR_HUNTERS,
        ),
        (buff::hides(world, uid), HIDES),
        (!on_foot.is_some_and(|cos| is_near(cos.position)), TOO_FAR),
    ])
}

/// 0x70C6: the character sends its mount away, from under itself, or its transport, which
/// may stand beside it.
fn send_away(
    world: &mut World,
    session: SessionId,
    request: PetTerminateRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let transport = transport::out(world, uid).map(|(transport, _)| transport);
    let gone = if transport == Some(request.unique_id) {
        transport::send_away(world, uid);
        true
    } else {
        request.unique_id == world.mover(uid) && dismount(world, uid)
    };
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
            combat::tell_hp(world, mount.uid, BARS_SOURCE_REGEN);
        }
    }
}

/// Who dies falls out of the saddle; who asks to log out stays in it.
fn dies(world: &mut World, uid: u32) {
    if !world.player(uid).is_some_and(|player| player.dead) {
        return;
    }
    if transport::rides(world, uid) {
        transport::step_down(world, uid);
    } else {
        dismount(world, uid);
    }
}

/// The character `uid` leaves, and its horse with it. If it only goes to another
/// place, it finds the horse there again.
fn leaves(world: &mut World, uid: u32) {
    let player = world.player(uid);
    let Some(player) = player.filter(|_| !transport::rides(world, uid)) else {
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
