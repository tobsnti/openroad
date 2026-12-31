//! The level of a character's berserk, up to six, which quests give. Everyone reads it in the
//! title above its name, and in berserk each hit on it does less.
//!
//! Idea: the quest brings the number with its reward ([`Quest::berserk_level`]), and what it
//! does is one part of the character's [`Boosts`], so that the combat needs not know of it.
//!
//! [`Quest::berserk_level`]: crate::quests::Quest::berserk_level

use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::ingame::HwanLevelUpdate;
use packets::Packet;

use super::Raging;
use crate::boosts::{Boosts, Value};
use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_levels.sql")];
    r.persist::<Levels>("berserk_level", steps);
    r.on_berserk_level(set);
    r.look(look);
    r.record(
        |record| record.stats.as_mut().map(|stats| &mut stats.berserk_level),
        |world, character| of(world, character.id),
    );
    r.boosts(boosts);
    r.on_erase(|world, character| {
        world.state_mut::<Levels>().0.remove(character.id);
    });
}

/// What the hits of two in a united berserk do beyond the double damage of any berserk
/// [F OpenVSRO, e404152d5].
const UNITED: f32 = 0.3;

/// By the characters' ids in the store. One whose berserk has no level has no entry.
pub(super) struct Levels(pub Kept<Level>);

#[derive(Clone)]
pub(super) struct Level(pub u8);

/// The level of the berserk of the character with the id `character`, 0 for none.
pub(super) fn of(world: &World, character: u32) -> u8 {
    let level = world.state::<Levels>().0.get(character);
    level.map_or(0, |level| level.0)
}

/// The berserk of the character `uid` has this `level` from now on, 0 for none, and whoever sees
/// it is told (0x30DF).
pub(super) fn set(world: &mut World, uid: u32, level: u8) {
    let character = world.player(uid).expect("in the game").character.id;
    let levels = &mut world.state_mut::<Levels>().0;
    if level > 0 {
        levels.insert(character, Level(level));
    } else {
        levels.remove(character);
    }
    let told = HwanLevelUpdate {
        unique_id: uid,
        level,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::HwanLevelUpdate(told));
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let character = world.player(uid).expect("in the game").character.id;
    if let SpawnKind::Player { bytes, .. } = &mut shown.kind {
        bytes.berserk_level = of(world, character);
    }
}

/// In berserk the first level takes a tenth off each hit on the character, and each level
/// after it a twentieth more [V original server, its table of these levels].
fn boosts(world: &World, uid: u32) -> Boosts {
    let Some(rage) = world.state::<Raging>().0.get(&uid) else {
        return Boosts::default();
    };
    let character = world.player(uid).expect("it is in berserk").character.id;
    let mut boosts = match of(world, character) {
        0 => Boosts::default(),
        level => Boosts::sparing(5.0 + 5.0 * f32::from(level)),
    };
    if rage.united {
        boosts.more(Value::BerserkDamage, UNITED);
    }
    boosts
}
