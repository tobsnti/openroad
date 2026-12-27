//! A wolf that learns, and one that forgets.

use super::battle::{kills, scene, sends, SPARED};
use super::pets::{stored, FLUTE};
use crate::features::testing::{frames, steps, WOLF};
use crate::world::{SessionId, World};

/// The wolf of `hero` kills `mob`, all of which counts for him.
fn slays(world: &mut World, hero: (SessionId, u32), wolf: u32, mob: u32) {
    let monster = world.monster_mut(mob).unwrap();
    (monster.hp, monster.hurt_by) = (1, vec![(hero.1, 54)]);
    steps(world, SPARED);
    frames(world, hero.0);
    sends(world, hero.0, wolf, mob);
    kills(world, mob);
}

/// What `session` was told of how a pet grows.
fn growth(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut told = frames(world, session);
    told.retain(|(opcode, _)| [0x30C9, 0x3054].contains(opcode));
    told
}

/// The 0x30C9 that says that `wolf` gained `exp` by `mob`.
fn gained(wolf: u32, exp: u8, mob: u32) -> (u16, Vec<u8>) {
    let exp = [3, exp, 0, 0, 0, 0, 0, 0, 0];
    let told = [&wolf.to_le_bytes()[..], &exp, &mob.to_le_bytes()];
    (0x30C9, told.concat())
}

/// The Mangnyang gives a wolf of its level 24 EXP and 9 % more. With the 100 it has, those
/// are the 118 of level 1 and 8 of level 2. Ada sees it rise, but not what it gained.
#[test]
fn a_wolf_grows_by_what_its_owner_kills() {
    let (mut world, [hero, (ada, _)], wolf, mob) = scene(969.0);
    stored(&mut world, hero.1, FLUTE).exp = 100;
    slays(&mut world, hero, wolf, mob);
    let id = wolf.to_le_bytes();
    let mut told = vec![
        (0x30C9, [&id[..], &[7, 0xDB, 0x17, 0, 0]].concat()),
        (0x3054, id.to_vec()),
    ];
    assert_eq!(growth(&mut world, ada), told);
    told.push(gained(wolf, 26, mob));
    assert_eq!(growth(&mut world, hero.0), told);

    let companion = world.companion(wolf).unwrap();
    let now = (companion.ref_id, companion.hp, companion.hgp);
    assert_eq!(now, (WOLF + 1, 441, 10_000));
    let pet = stored(&mut world, hero.1, FLUTE);
    assert_eq!((pet.ref_id, pet.exp), (WOLF + 1, 8));
}

/// At the level of its owner a wolf stops 1 EXP before the next one.
#[test]
fn a_wolf_does_not_pass_its_owner() {
    let (mut world, [hero, _], wolf, mob) = scene(969.0);
    world.player_mut(hero.1).unwrap().character.level = 1;
    stored(&mut world, hero.1, FLUTE).exp = 100;
    slays(&mut world, hero, wolf, mob);
    assert_eq!(growth(&mut world, hero.0), [gained(wolf, 17, mob)]);
    let pet = stored(&mut world, hero.1, FLUTE);
    assert_eq!((pet.ref_id, pet.exp), (WOLF, 117));
}

/// To be struck dead costs a wolf 1 of the 118 EXP of level 1. One that starves loses none.
#[test]
fn a_wolf_that_is_struck_dead_loses_exp() {
    for (hgp, left) in [(5_000, 99), (0, 100)] {
        let (mut world, [(_, uid), _], wolf, _) = scene(969.0);
        stored(&mut world, uid, FLUTE).exp = 100;
        let companion = world.companion_mut(wolf).unwrap();
        (companion.hp, companion.hgp) = (0, hgp);
        steps(&mut world, 1);
        assert_eq!(stored(&mut world, uid, FLUTE).exp, left);
    }
}
