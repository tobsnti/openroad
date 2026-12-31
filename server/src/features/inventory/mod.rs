//! What a character does with its inventory: it uses what lies there (0x704C)
//! and moves it, puts it on and takes it off (0x7034 op 0, costumes ops 35 and 36). What
//! it wears adds its blue values to the character's, and so do the sets it wears pieces of.

pub(crate) mod api;
mod costume;
mod deal;
mod giving;
mod gold;
mod hammer;
mod moving;
mod operation;
mod storing;
mod taking;
#[cfg(test)]
mod tests;
mod use_item;
mod wearing;

use crate::blue;
use crate::boosts::Boosts;
use crate::registrar::Registrar;
use crate::sets;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    costume::register(r);
    hammer::register(r);
    moving::register(r);
    use_item::register(r);
    r.boosts(of_what_is_worn);
}

fn of_what_is_worn(world: &World, uid: u32) -> Boosts {
    let Some(player) = world.player(uid) else {
        return Boosts::default();
    };
    let (c, refdata) = (&player.character, world.refdata());
    let blue = [&c.equipment, &c.avatar].map(|items| blue::boosts(items, refdata));
    let sets = sets::boosts(&c.equipment, refdata);
    blue.into_iter().chain([sets]).sum()
}
