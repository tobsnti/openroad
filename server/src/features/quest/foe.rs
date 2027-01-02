//! A monster that comes up for a quest: in its trial, or called by its tool.

use std::f32::consts::TAU;

use crate::layer::Layer;
use crate::nest::Tactics;
use crate::quests::Foe;
use crate::sight;
use crate::world::World;

/// How far it sees. It goes for the character from where it comes up.
const SIGHT: f32 = 250.0;

/// `foe` comes up in `layer` and goes for whoever is there. Somebody is.
pub(super) fn come_up(world: &mut World, layer: Layer, foe: &Foe) -> u32 {
    let chance = world.chance();
    let (angle, share) = (chance.f32() * TAU, chance.f32());
    let [least, most] = foe.away;
    let away = least + (most - least) * share;
    let beside = || {
        let there = world.characters_in(layer);
        let somebody = there.first().and_then(|uid| world.player(*uid));
        somebody.expect("somebody is there").character.position
    };
    let place = foe.place.map_or_else(beside, |place| place.in_layer(layer));
    let (Ok(up) | Err(up)) = world.refdata().ground.beside(place, angle, away);
    let uid = world.place_monster(foe.model, up).expect("a foe has a row");
    let monster = world.monster_mut(uid).expect("it was just placed");
    monster.tactics = Tactics {
        chase: f32::INFINITY,
        sight: SIGHT,
        aggressive: true,
        ..Tactics::default()
    };
    sight::monster_returned(world, uid);
    world.appeared(uid);
    uid
}
