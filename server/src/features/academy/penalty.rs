//! What a character may not do for a while: found an academy after it ended one, ask
//! others in after it expelled an apprentice, or join one after it left
//! [F OpenVSRO, e404152d5: CTrainingCampManager::OnMemberLeft]. It outlives a logout and a
//! restart of the server.

use crate::clock::unix_now;
use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::store::Character;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_penalties.sql")];
    r.persist::<Penalties>("academy_penalty", steps);
    r.on_erase(erased);
}

pub(super) const DAY: u64 = 24 * 60 * 60;

/// What a penalty forbids.
#[derive(Clone, Copy)]
pub(super) enum Barred {
    Founding,
    Inviting,
    Joining,
}

/// By the characters' ids in the store.
pub(super) struct Penalties(pub Kept<Penalty>);

#[derive(Clone, Default)]
pub(super) struct Penalty {
    /// When each ends, in Unix time, in the order of [`Barred`].
    pub ends: [u64; 3],
}

/// `character` is the id in the store. It has the penalty from now on.
pub(super) fn impose(world: &mut World, character: u32, what: Barred, seconds: u64) {
    let penalties = &mut world.state_mut::<Penalties>().0;
    let mut penalty = penalties.get(character).cloned().unwrap_or_default();
    penalty.ends[what as usize] = unix_now() + seconds;
    penalties.insert(character, penalty);
}

/// The seconds that are left of the penalty of the character `uid`, if it has one.
pub(super) fn left(world: &World, uid: u32, what: Barred) -> Option<u32> {
    let character = world.player(uid)?.character.id;
    let penalty = world.state::<Penalties>().0.get(character)?;
    let left = penalty.ends[what as usize].saturating_sub(unix_now()) as u32;
    (left > 0).then_some(left)
}

fn erased(world: &mut World, character: &Character) {
    world.state_mut::<Penalties>().0.remove(character.id);
}
