//! The penalty for leaving a guild: for three days the character may found no
//! other [F OpenVSRO, 3fd41c714].

use std::collections::BTreeMap;

use crate::clock::unix_now;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Penalties>();
}

const LASTS: u64 = 3 * 24 * 60 * 60;

/// When the penalties end, in Unix time, by the characters' ids in the store.
#[derive(Default)]
struct Penalties(BTreeMap<u32, u64>);

/// `character` is the id in the store, for who is expelled need not be in the
/// game.
pub(super) fn impose(world: &mut World, character: u32) {
    let ends = unix_now() + LASTS;
    world.state_mut::<Penalties>().0.insert(character, ends);
}

/// The seconds that are left of the penalty of the character `uid`, if it has
/// one.
pub(super) fn left(world: &World, uid: u32) -> Option<u32> {
    let character = world.player(uid)?.character.id;
    let ends = world.state::<Penalties>().0.get(&character)?;
    let left = ends.saturating_sub(unix_now()) as u32;
    (left > 0).then_some(left)
}
