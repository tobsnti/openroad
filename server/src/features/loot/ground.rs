//! An item on the ground: where it lands and what time brings to it. First
//! anybody may pick it up, and when its DecayTime is up it goes.

use std::f32::consts::TAU;
use std::ops::RangeInclusive;

use packets::agent::ingame::DropUnlocked;
use packets::Packet;

use crate::placed::{Dropped, GroundItem, Owner};
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::walk::{in_region, in_world, Point};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::World, tend);
}

/// How many steps an item is kept for its owner: 30 s [F OpenVSRO, 3fd41c714].
/// The vSRO server told the end of it 29.85 to 30.14 s after the drop, 2129
/// times [V capture, peer vSRO].
const KEPT: u64 = 30 * STEPS_PER_SECOND;

/// How far from `dropper`, a monster or a character, lands what it drops
/// [F OpenVSRO, e404152d5]. On the vSRO server the drops of uniques did (2055 of
/// 2055), and of normal monsters 124 of 148, the other 24 nearer: what cannot
/// lie there falls at its feet, but this server does not know the ground
/// [V capture, peer vSRO].
fn scatter(world: &World, dropper: u32) -> RangeInclusive<f32> {
    let monster = world.monster(dropper);
    let data = monster.and_then(|monster| world.refdata().monster(monster.ref_id));
    match data.map(|data| data.rarity) {
        Some(3 | 8) => 10.0..=30.0,
        Some(4) => 10.0..=40.0,
        Some(5) => 20.0..=100.0,
        _ => 8.0..=20.0,
    }
}

/// `dropper`, which is at `from`, drops `what`, and the clients that see where
/// it lands are shown it. It is kept for the player `jid`, if there is one.
pub(super) fn lay(
    world: &mut World,
    what: Dropped,
    dropper: u32,
    from: Position,
    jid: Option<u32>,
) {
    let now = world.steps();
    let decay_ms = world.refdata().decay_ms(what.ref_id());
    let until = now + KEPT;
    let scatter = scatter(world, dropper);
    let item = GroundItem {
        what,
        position: near(world.chance(), from, scatter),
        owner: jid.map(|jid| Owner { jid, until }),
        dropper,
        decays: now + u64::from(decay_ms) * STEPS_PER_SECOND / 1000,
    };
    let uid = world.place_ground_item(item);
    sight::item_dropped(world, uid);
}

/// Writes into the item log that the character `uid` threw `amount` gold away or
/// picked it up, as the original does from 10,000 on [F OpenVSRO, e404152d5].
pub(super) fn log_gold(world: &mut World, operation: u8, uid: u32, amount: u32) {
    if amount >= 10_000 {
        world.log_gold(operation, (uid, None), amount.into());
    }
}

/// A place as far as `scatter` says from `at`, in any direction and with any
/// heading.
fn near(chance: &mut fastrand::Rng, at: Position, scatter: RangeInclusive<f32>) -> Position {
    let (angle, roll) = (chance.f32() * TAU, chance.f32());
    let distance = scatter.start() + roll * (scatter.end() - scatter.start());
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

/// Each step: the items that are kept no longer are anybody's (0x304D), and
/// those whose time is up go (0x3016). The clients that know them are told.
fn tend(world: &mut World) {
    let now = world.steps();
    let kept_until = |item: &GroundItem| Some(item.owner?.until);
    for uid in due(world, |item| kept_until(item).is_some_and(|end| end <= now)) {
        world.ground_item_mut(uid).expect("it lies there").owner = None;
        let observers = world.observers(uid);
        let unlocked = DropUnlocked { unique_id: uid };
        world.broadcast(&observers, Packet::DropUnlocked(unlocked));
    }
    for uid in due(world, |item| item.decays <= now) {
        for session in world.observers(uid) {
            world.hide(session, uid);
        }
        world.remove_ground_item(uid);
    }
}

/// The unique ids of the items on the ground for which `is_due` holds.
fn due(world: &World, is_due: impl Fn(&GroundItem) -> bool) -> Vec<u32> {
    let items = world.ground_items().filter(|(_, item)| is_due(item));
    items.map(|(uid, _)| uid).collect()
}
