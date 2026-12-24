//! A monster's recovery: every 4 s one that stands regains the HP its row says
//! (MaxContain), in a fight as out of it [F OpenVSRO, e404152d5]. In the
//! captures 101 of 108 regains are that much and 7 fill the monster up. 81 of
//! 85 came a multiple of 4 s after the one before, and of the 16 beats missed 15
//! followed a move [V capture, peer vSRO].

use std::collections::BTreeSet;

use packets::agent::ingame::BARS_SOURCE_REGEN;

use crate::features::combat::api::tell_hp;
use crate::registrar::Registrar;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Hurt>();
    r.on_hurt(|world, _, uid, _| {
        world.state_mut::<Hurt>().0.insert(uid);
    });
    r.timer(Stage::Timers, recover);
}

const RECOVERY_STEPS: u64 = 4 * STEPS_PER_SECOND;

/// The monsters that lack HP, so that the others cost nothing.
#[derive(Default)]
struct Hurt(BTreeSet<u32>);

/// The hurt monsters whose beat this step is regain HP, if they stand. In the
/// original the beat counts from when a monster came up; here its uid spreads
/// the beats, so that they do not all fall on one step.
fn recover(world: &mut World) {
    let now = world.steps();
    let hurt = world.state::<Hurt>().0.iter().copied();
    let beating = hurt.filter(|uid| fires(now + u64::from(*uid), RECOVERY_STEPS));
    for uid in beating.collect::<Vec<_>>() {
        let row = world
            .monster(uid)
            .and_then(|m| world.refdata().monster(m.ref_id));
        let monster = world.monster_mut(uid).filter(|m| m.hp > 0);
        let Some((monster, row)) = monster.zip(row) else {
            world.state_mut::<Hurt>().0.remove(&uid);
            continue;
        };
        if monster.walk.is_some() || row.regeneration == 0 {
            continue;
        }
        monster.hp = (monster.hp + row.regeneration).min(row.max_hp);
        if monster.hp == row.max_hp {
            world.state_mut::<Hurt>().0.remove(&uid);
        }
        tell_hp(world, uid, BARS_SOURCE_REGEN);
    }
}
