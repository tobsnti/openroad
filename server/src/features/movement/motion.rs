//! What a character does where it is: it stands or sits, and when it goes
//! somewhere it runs or walks [F OpenVSRO, e404152d5]. Whoever comes into the
//! world stands, and runs.
//!
//! Who sees it is told a change once, when it begins (0x30BF, kind 1). Sitting
//! down and getting up take a moment, in which it does neither; that it is over
//! is told to nobody.

use std::collections::BTreeMap;

use packets::agent::ingame::{
    EntityStateUpdate, MOTION_STATE_RUN, MOTION_STATE_WALK, STATE_KIND_MOTION,
};
use packets::Packet;

use super::walking::{halt, update_speeds};
use crate::registrar::Registrar;
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Habits>();
    r.dimension("movement", |world, uid| motion(world, uid) as u8);
    r.look(|world, uid, shown| {
        let habit = habit(world, uid);
        if let Some(movement) = &mut shown.movement {
            movement.move_type = u8::from(!habit.walks);
        }
        // What holds it where it is goes before what it is at.
        let state = shown.state.as_mut();
        if let Some(state) = state.filter(|state| state.motion_state == 0) {
            // Who comes while it sits down is not told when it sits, so it is
            // shown sitting.
            state.motion_state = match motion(world, uid) {
                Motion::Changes if habit.sits => Motion::Sits as u8,
                Motion::Changes => Motion::Stands as u8,
                motion => motion as u8,
            };
        }
    });
    r.on_leave(|world, uid| {
        world.state_mut::<Habits>().0.remove(&uid);
    });
}

/// What a character is at, by its number in 0x30BF, in 0x3015 and in the
/// dimension `movement` of `server/data/msgfilter.tsv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Motion {
    Stands = 0,
    Walks = MOTION_STATE_WALK,
    Runs = MOTION_STATE_RUN,
    Sits = 4,
    /// It sits down or gets up.
    Changes = 18,
}

/// How long it takes to sit down and to get up, 1.5 s.
const CHANGE_STEPS: u64 = STEPS_PER_SECOND * 3 / 2;

/// The characters that ever sat or walked since they came, by their uid.
#[derive(Default)]
pub(super) struct Habits(pub(super) BTreeMap<u32, Habit>);

#[derive(Clone, Copy, Default)]
pub(super) struct Habit {
    /// It walks where it goes, and does not run.
    walks: bool,
    /// It sits, or sits down.
    sits: bool,
    /// The step from which it sits or stands.
    settled_at: u64,
}

fn habit(world: &World, uid: u32) -> Habit {
    let habit = world.state::<Habits>().0.get(&uid);
    habit.copied().unwrap_or_default()
}

/// What the character `uid` is at.
pub(crate) fn motion(world: &World, uid: u32) -> Motion {
    let habit = habit(world, uid);
    let goes = world.player(uid).is_some_and(|p| p.walk.is_some());
    match habit {
        Habit { settled_at, .. } if world.steps() < settled_at => Motion::Changes,
        Habit { sits: true, .. } => Motion::Sits,
        _ if !goes => Motion::Stands,
        _ => gait(world, uid),
    }
}

/// How the character `uid` goes where it goes: it walks or runs.
pub(crate) fn gait(world: &World, uid: u32) -> Motion {
    match habit(world, uid).walks {
        true => Motion::Walks,
        false => Motion::Runs,
    }
}

/// How fast the character `uid` goes where it goes.
pub(super) fn pace(world: &World, uid: u32) -> f32 {
    let player = world.player(uid).expect("who goes is a player");
    match habit(world, uid).walks {
        true => player.walk_speed,
        false => player.run_speed,
    }
}

/// The character `uid`, which stands or goes, stops and sits down. In the saddle
/// nothing happens [F OpenVSRO, 3fd41c714].
pub(crate) fn sit(world: &mut World, uid: u32) {
    if world.rides(uid) {
        return;
    }
    halt(world, uid);
    settle(world, uid, true);
}

/// The character `uid` gets up if it sits.
pub(crate) fn rise(world: &mut World, uid: u32) {
    if motion(world, uid) == Motion::Sits {
        settle(world, uid, false);
    }
}

fn settle(world: &mut World, uid: u32, sits: bool) {
    let settled_at = world.steps() + CHANGE_STEPS;
    let habit = world.state_mut::<Habits>().0.entry(uid).or_default();
    (habit.sits, habit.settled_at) = (sits, settled_at);
    let into = if sits { Motion::Sits } else { Motion::Stands };
    tell(world, uid, into);
}

/// From here on the character `uid` walks, or runs, where it goes, and so does
/// its mount, of which it is told too [F OpenVSRO, 3fd41c714].
pub(crate) fn change_gait(world: &mut World, uid: u32, walks: bool) {
    let habits = &mut world.state_mut::<Habits>().0;
    habits.entry(uid).or_default().walks = walks;
    update_speeds(world, uid);
    let gait = if walks { Motion::Walks } else { Motion::Runs };
    if world.rides(uid) {
        tell(world, world.mover(uid), gait);
    }
    tell(world, uid, gait);
}

/// Whoever knows the character or the mount `unique_id` is told what it is at.
pub(super) fn tell(world: &mut World, unique_id: u32, motion: Motion) {
    let changed = EntityStateUpdate {
        unique_id,
        kind: STATE_KIND_MOTION,
        value: motion as u8,
        unk_u8_00: None,
    };
    let observers = world.observers(unique_id);
    world.broadcast(&observers, Packet::EntityStateUpdate(changed));
}
