//! The united berserk: two of a party that shares both its EXP and its items, each in berserk
//! and each with a level of it, hit harder still while they are side by side
//! [F OpenVSRO, e404152d5].

use packets::agent::ingame::BODY_STATE_BERSERK;

use super::{level, tell, Raging};
use crate::registrar::Registrar;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::walk::air_distance;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::World, tend);
}

/// How far they may be from each other [F OpenVSRO, e404152d5].
const REACH: f32 = 200.0;

/// Once in a second: whoever sees one whose berserk is united now, or no more, is told.
fn tend(world: &mut World) {
    if world.steps() % STEPS_PER_SECOND != 0 {
        return;
    }
    let raging = world.state::<Raging>().0.iter();
    let changed = raging.filter(|(uid, rage)| rage.united != has_mate(world, **uid));
    let changed: Vec<u32> = changed.map(|(uid, _)| *uid).collect();
    for uid in changed {
        let raging = &mut world.state_mut::<Raging>().0;
        let rage = raging.get_mut(&uid).expect("it is in berserk");
        rage.united = !rage.united;
        let united = u8::from(rage.united);
        tell(world, uid, BODY_STATE_BERSERK, Some(united));
    }
}

/// Whether the character `uid`, which is in berserk, has another one beside it to unite with.
fn has_mate(world: &World, uid: u32) -> bool {
    let of = |uid: u32| &world.player(uid).expect("in the game").character;
    let ready = |uid: u32| {
        let raging = world.state::<Raging>().0.contains_key(&uid);
        raging && level::of(world, of(uid).id) > 0
    };
    let sharers = world.sharers(uid);
    let mut mates = world.hunters(uid).into_iter();
    ready(uid)
        && mates.any(|mate| {
            let beside = || air_distance(of(uid).position, of(mate).position) <= REACH;
            mate != uid && sharers.contains(&mate) && ready(mate) && beside()
        })
}
