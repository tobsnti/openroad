//! The penalty for leaving a guild: for three days the character may join or
//! found no other [F OpenVSRO, 3fd41c714]. It outlives a logout and a restart of
//! the server.

use crate::clock::unix_now;
use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_penalties.sql")];
    r.persist::<Penalties>("guild_penalty", steps);
}

const LASTS: u64 = 3 * 24 * 60 * 60;

/// By the characters' ids in the store.
pub(super) struct Penalties(pub Kept<Penalty>);

#[derive(Clone)]
pub(super) struct Penalty {
    /// In Unix time.
    pub ends: u64,
}

/// `character` is the id in the store, for who is expelled need not be in the
/// game.
pub(super) fn impose(world: &mut World, character: u32) {
    let ends = unix_now() + LASTS;
    let penalties = &mut world.state_mut::<Penalties>().0;
    penalties.insert(character, Penalty { ends });
}

/// `character` is the id in the store.
pub(super) fn lift(world: &mut World, character: u32) {
    world.state_mut::<Penalties>().0.remove(character);
}

/// The seconds that are left of the penalty of the character `uid`, if it has
/// one.
pub(super) fn left(world: &World, uid: u32) -> Option<u32> {
    let character = world.player(uid)?.character.id;
    let penalty = world.state::<Penalties>().0.get(character)?;
    let left = penalty.ends.saturating_sub(unix_now()) as u32;
    (left > 0).then_some(left)
}
