//! What a killed monster drops lands around it, for who did the most to kill it.

use std::f32::consts::TAU;
use std::ops::RangeInclusive;

use super::ground::KEPT;
use super::roll::roll;
use crate::features::party::api as party;
use crate::placed::{Dropped, GroundItem, Owner};
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::walk::{in_region, in_world, Point};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Fallen>();
    r.on_kill(|world, _, uid| world.state_mut::<Fallen>().0.push(uid));
    r.timer(Stage::World, step);
}

/// The monsters that died and have not dropped anything yet.
#[derive(Default)]
struct Fallen(Vec<u32>);

/// Each step: what the monsters drop that died in it. This stage follows the
/// fight's, so a client is told of its EXP first, as by the vSRO server (in 24
/// of the 24 pairs of frames that came a millisecond apart)
/// [V capture, peer vSRO].
fn step(world: &mut World) {
    for uid in std::mem::take(&mut world.state_mut::<Fallen>().0) {
        drop_loot(world, uid);
    }
}

/// How far from a normal monster its drops land, in any direction and with any
/// heading [F OpenVSRO, e404152d5]. On the vSRO server 124 of 148 did, the other
/// 24 nearer; those of a unique landed 10 to 30 units from it (2055 of 2055)
/// [V capture, peer vSRO].
const SCATTER: RangeInclusive<f32> = 8.0..=20.0;

/// The dead monster `uid` drops its piles of gold, and the clients that see
/// where one lands are shown it. They fall for who did the most damage in the
/// group that did the most, not for who struck last [F OpenVSRO, 3fd41c714].
fn drop_loot(world: &mut World, uid: u32) {
    let Some(monster) = world.monster(uid) else {
        return;
    };
    let (ref_id, at) = (monster.ref_id, monster.position);
    let groups = party::groups(world, &monster.hurt_by);
    let Some(jid) = groups.first().and_then(|group| world.jid(group.best)) else {
        return;
    };
    let Some(data) = world.refdata().monster(ref_id) else {
        return;
    };
    for amount in roll(world, &data) {
        let Some((ref_id, decay_ms)) = world.refdata().gold_pile(amount) else {
            continue;
        };
        let item = GroundItem {
            what: Dropped::Gold { ref_id, amount },
            position: near(world.chance(), at),
            owner: Some(Owner {
                jid,
                until: world.steps() + KEPT,
            }),
            dropper: uid,
            decays: world.steps() + u64::from(decay_ms) * STEPS_PER_SECOND / 1000,
        };
        let pile = world.place_ground_item(item);
        sight::item_dropped(world, pile);
    }
}

/// Where something lands that falls from `at` ([`SCATTER`]).
fn near(chance: &mut fastrand::Rng, at: Position) -> Position {
    let (angle, roll) = (chance.f32() * TAU, chance.f32());
    let distance = SCATTER.start() + roll * (SCATTER.end() - SCATTER.start());
    let here = in_world(at);
    let (region, local) = in_region(Point {
        x: here.x + distance * angle.cos(),
        y: here.y,
        z: here.z + distance * angle.sin(),
    });
    Position {
        region,
        x: local.x,
        y: local.y,
        z: local.z,
        heading: chance.u16(..),
    }
}
