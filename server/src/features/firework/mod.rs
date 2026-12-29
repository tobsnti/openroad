//! The fireworks, which a character lights by using one (0x704C), and New Year, when the monsters
//! leave some.
//!
//! Idea: a lit one needs nothing of its own. Whoever sees the character is told of every item it
//! uses (0x305C), and lets a firework off where the character stands
//! [F OpenVSRO, e404152d5]. Nobody sells them in the user's data [V PK2]. That the monsters
//! leave them at New Year, how often and on which days, is our own choice [S].

#[cfg(test)]
mod tests;

use crate::registrar::{Festival, Registrar};
use crate::store::Item;
use crate::world::World;

/// The TypeIDs of a firework.
const FIREWORK: (u32, u32, u32, u32) = (3, 3, 6, 1);

/// Of a hundred monsters, how many leave a firework at New Year.
const SHARE: u8 = 10;

/// While it is New Year, the fireworks that can be lit.
#[derive(Default)]
struct NewYear(Vec<u32>);

pub(crate) fn register(r: &mut Registrar) {
    r.item_use(FIREWORK, may_light, |_, _, _| {});
    r.state::<NewYear>();
    r.festival(Festival {
        name: "fireworks",
        days: [(12, 31), (1, 1)],
        turn,
    });
    r.drops(leave);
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

fn turn(world: &mut World, begins: bool) {
    let mut fireworks = Vec::new();
    if begins {
        let items = world.refdata().items().0.iter();
        let lit = items.filter(|(_, item)| item.type_ids() == Some(FIREWORK) && item.can_be_used());
        fireworks.extend(lit.map(|(ref_id, _)| *ref_id as u32));
        fireworks.sort_unstable();
    }
    world.state_mut::<NewYear>().0 = fireworks;
}

/// What a monster leaves at New Year for the character `killer`.
fn leave(world: &mut World, killer: u32, _: u32) -> Vec<(u32, Item)> {
    let kinds = world.state::<NewYear>().0.len();
    if kinds == 0 || world.chance().u8(..100) >= SHARE {
        return Vec::new();
    }
    let which = world.chance().usize(..kinds);
    let firework = world.state::<NewYear>().0[which];
    vec![(killer, Item::one(0, firework))]
}
