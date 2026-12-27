//! The two sides of the jobs: a thief in its suit is an enemy of whoever wears that of a
//! trader or a hunter. Neither needs a cape for it, nor a level, and nobody becomes a
//! murderer by it [F OpenVSRO, e404152d5].

use crate::outfit;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.foes(foes);
}

/// Whether the suits of the characters `a` and `b` make them enemies.
fn foes(world: &World, a: u32, b: u32) -> bool {
    let character = |uid| world.player(uid).map(|player| &player.character);
    let both = character(a).zip(character(b));
    both.is_some_and(|(a, b)| outfit::rivals(world.refdata(), a, b))
}
