//! The two sides of the jobs: a thief in its suit is an enemy of whoever wears that of a
//! trader or a hunter. Neither needs a cape for it, nor a level, and nobody becomes a
//! murderer by it [F OpenVSRO, e404152d5].

use packets::agent::ingame::CharacterDied;

use crate::features::progress::api::gain;
use crate::outfit;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.foes(CharacterDied::JOB, foes);
    r.on_death(won);
}

/// Whether the suits of the characters `a` and `b` make them enemies.
fn foes(world: &World, a: u32, b: u32) -> bool {
    let character = |uid| world.player(uid).map(|player| &player.character);
    let both = character(a).zip(character(b));
    both.is_some_and(|(a, b)| outfit::rivals(world.refdata(), a, b))
}

/// The character `by` killed the character `uid`, a foe of its job, and gains the EXP of 3
/// monsters of the lower level of the two, all for itself [F OpenVSRO, e404152d5].
fn won(world: &mut World, uid: u32, by: u32, cause: u8) {
    let level = |uid| world.player(uid).map(|player| player.character.level);
    let (Some(won), Some(lost)) = (level(by), level(uid)) else {
        return;
    };
    if cause == CharacterDied::JOB {
        let exp = world.refdata().levels().mob_exp(won.min(lost));
        gain(world, by, uid, 3 * exp.unwrap_or(0), 0);
    }
}
