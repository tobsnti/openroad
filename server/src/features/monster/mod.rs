//! What monsters do of themselves: their calm steps, their bodies and their
//! return. What a monster is and how a client is shown it is the core's
//! ([`crate::monster`]).
//!
//! This is a feature and not the core's: a monster that fights deals damage
//! and kills, and that is `features/combat`, which the core may not name (ADR
//! 0016).

mod life;
#[cfg(test)]
mod tests;
mod wander;

use crate::registrar::Registrar;
use crate::sight;
use crate::tick::{Stage, AI_STEPS};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Awake>();
    r.timer(Stage::Ai, think);
    life::register(r);
}

/// The monsters near a character, as of the last [`AI_STEPS`], and what else
/// stands among them, which decides nothing.
#[derive(Default)]
struct Awake(Vec<u32>);

/// The AI timer (A10): each awake monster decides once in [`AI_STEPS`]. They
/// take turns, a ninth of them at each step, so that no step waits for all.
fn think(world: &mut World) {
    let every = AI_STEPS as usize;
    let turn = world.steps() as usize % every;
    if turn == 0 {
        world.state_mut::<Awake>().0 = near_characters(world);
    }
    let awake = world.state::<Awake>().0.iter();
    let deciding: Vec<u32> = awake.skip(turn).step_by(every).copied().collect();
    for uid in deciding {
        wander::decide(world, uid);
    }
}

/// The monsters within a region of what a character in the game sees. One
/// strays less than a region from its place, so one whose place is in sight
/// walks back in after it walked out, instead of standing just beyond. The
/// others sleep and cost nothing: the AI's cost follows the characters, not
/// the monsters of the user's data.
fn near_characters(world: &World) -> Vec<u32> {
    let mut is_near = vec![false; 1 << u16::BITS];
    for (_, player) in world.players() {
        for region in sight::within(player.character.position.region, 2) {
            is_near[usize::from(region)] = true;
        }
    }
    let near = (0..=u16::MAX).filter(|region| is_near[usize::from(*region)]);
    near.flat_map(|region| world.placed_in(region))
        .copied()
        .collect()
}
