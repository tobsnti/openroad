//! The fireworks, which a character lights by using one (0x704C).
//!
//! Idea: they need nothing of their own. Whoever sees the character is told of every item it
//! uses (0x305C), and lets a firework off where the character stands
//! [F OpenVSRO, e404152d5].

#[cfg(test)]
mod tests;

use crate::registrar::Registrar;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.item_use((3, 3, 6, 1), may_light, |_, _, _| {});
}

// Why a firework stays in the bag (0xB04C) [F OpenVSRO, e404152d5].
const CANNOT_BE_USED: u16 = 0x183E;
const LOGS_OUT: u16 = 0x186B;

/// Whether the character `uid` lights the firework `ref_id` now. Two of the ten in the
/// user's data, the spinning and the spraying one, are not made to be used.
fn may_light(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    let firework = world.refdata().item(ref_id);
    if !firework.is_some_and(|firework| firework.can_be_used()) {
        return Err(CANNOT_BE_USED);
    }
    if world.logs_out(uid) {
        return Err(LOGS_OUT);
    }
    Ok(())
}
