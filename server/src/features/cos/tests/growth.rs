//! A wolf that learns, and one that forgets.

use packets::agent::ingame::CharacterDied;

use super::super::potion::Potion;
use super::battle::{kills, scene, sends, SPARED};
use super::pets::{stored, FLUTE};
use super::potion::{EVENT_EXP, GROWTH};
use crate::clock::unix_now;
use crate::features::testing::fight::died;
use crate::features::testing::transport::SUITS;
use crate::features::testing::{frames, steps, WOLF};
use crate::outfit::SUIT_SLOT;
use crate::store::Item;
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

/// Its potion gives it the 26 EXP once more. The item that gives Hero 30 % more EXP has
/// it gain 33 of them.
#[test]
fn a_wolf_gains_more_by_a_potion_and_by_what_its_owner_used() {
    let (mut world, [hero, _], wolf, mob) = scene(969.0);
    stored(&mut world, hero.1, FLUTE).potion = Some(Potion {
        skill: GROWTH,
        ends: unix_now() + 1800,
        instance: 1,
    });
    let bag = &mut world.player_mut(hero.1).unwrap().character.bag;
    bag.push(Item::one(13, EVENT_EXP));
    world.receive(hero.0, 0x704C, vec![13, 0xEC, 0x51].into());
    slays(&mut world, hero, wolf, mob);
    assert_eq!(growth(&mut world, hero.0), [gained(wolf, 33 + 26, mob)]);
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

/// Hero, a thief, kills Ada, a trader: his wolf gains the 24 EXP of a monster of its level.
/// It gains none by a foe of free battle.
#[test]
fn a_wolf_grows_by_a_robbery() {
    let (mut world, [hero, (_, ada)], wolf, _) = scene(969.0);
    for cause in [CharacterDied::FREE_BATTLE, CharacterDied::JOB] {
        died(&mut world, ada, hero.1, cause);
    }
    assert_eq!(growth(&mut world, hero.0), [gained(wolf, 24, ada)]);
}

/// Of the 161,798 EXP of level 17 a wolf loses 1 % to a monster, 0.2 % to a thief who kills
/// the wolf of a trader, and none to a foe of free battle or when it starves.
#[test]
fn a_wolf_that_is_struck_dead_loses_exp() {
    let lost = |suits: &[u32], by: fn(u32, u32) -> u32| {
        let (mut world, [(_, hero), (_, ada)], wolf, mob) = scene(969.0);
        for (uid, suit) in [hero, ada].into_iter().zip(suits) {
            let suit = Item::one(SUIT_SLOT, *suit);
            world.player_mut(uid).unwrap().character.equipment = vec![suit];
        }
        stored(&mut world, hero, FLUTE).exp = 100_000;
        let companion = world.companion_mut(wolf).unwrap();
        companion.data.level = 17;
        (companion.hp, companion.hurt_by) = (0, by(ada, mob));
        steps(&mut world, 1);
        100_000 - stored(&mut world, hero, FLUTE).exp
    };
    assert_eq!(lost(&[], |_, mob| mob), 1617);
    assert_eq!(lost(&SUITS[..2], |ada, _| ada), 323);
    assert_eq!(lost(&[], |ada, _| ada), 0);
    assert_eq!(lost(&SUITS[..2], |_, _| 0), 0);
}
