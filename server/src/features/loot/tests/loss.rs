//! What a death costs a character from its bag.

use packets::agent::ingame::CharacterDied;

use super::super::loss::lost;
use super::{add_goods, bag, goods, hero, FIREWORK, FOR_A_QUEST, POTION, RARE_BLADE};
use crate::features::combat::api::strike;
use crate::features::murder::testing::guilty;
use crate::features::testing::fight::{lair, MANGNYANG};
use crate::features::testing::{character, frames, item_log, opcodes, shard};
use crate::persist::rows::Value;
use crate::store::{Character, Item};

/// Hero, level 17, dies of the Mangnyang's blow again and again, until one of her
/// deaths costs her the potions in her bag. Her client is told so after the
/// death, as if she had thrown them away, Second is shown them, and they are
/// kept for nobody. The item log has them as thrown away.
#[test]
fn a_blow_that_kills_may_cost_a_stack_of_the_bag() {
    let mut data = lair(MANGNYANG, "0");
    data.add_levels("17\t161798\t1\t0\t0\t400").unwrap();
    add_goods(&mut data);
    let hero = Character {
        level: 17,
        max_level: 17,
        bag: vec![Item::new(14, POTION, 30)],
        ..hero()
    };
    let cast = vec![hero, character("Second", 979.0, 1419.0)];
    let (mut world, cast) = shard(data, |_| {}, cast);
    let [(s, hero), (other, _)] = cast[..] else {
        panic!("two came in");
    };
    let mob = world.monsters().next().unwrap().0;
    let bite = world.refdata().monster_attacks(1933, 0)[0];
    for cause in [CharacterDied::JOB, CharacterDied::FREE_BATTLE] {
        for _ in 0..200 {
            world.act(|world| world.died(hero, mob, cause));
        }
    }
    assert!(!bag(&world, hero).is_empty(), "no foe takes any of it");
    let mut told = Vec::new();
    for _ in 0..200 {
        let player = world.player_mut(hero).unwrap();
        player.dead = false;
        (player.character.hp, player.character.exp) = (1, 100_000);
        frames(&mut world, other);
        world.act(|world| strike(world, mob, hero, bite));
        told = frames(&mut world, s);
        if bag(&world, hero).is_empty() {
            break;
        }
    }
    let (_, find) = world.ground_items().next().expect("lost in 200 deaths");
    let (what, owner) = (find.what, find.owner);
    assert_eq!((what.ref_id(), owner), (POTION, None));
    assert_eq!(told.pop(), Some((0xB034, vec![1, 7, 14])));
    let codes = opcodes(&told);
    assert_eq!(codes.last(), Some(&0x3015));
    let died = codes.iter().position(|code| *code == 0x3011);
    assert!(died.is_some(), "{codes:x?}");
    assert_eq!(opcodes(&frames(&mut world, other)).last(), Some(&0x3015));
    let log = item_log(world);
    assert_eq!((log.len(), &log[0][0]), (1, &Value::from(31_u8)));
}

/// In 101,000 deaths a slot is drawn about 6,000 times, each of the four 1,500
/// times. What it holds is lost only if that may be: not a Seal's blade and not
/// what a quest asks for. A death at level 10 costs nothing.
#[test]
fn six_of_101_deaths_cost_what_a_slot_holds() {
    let data = goods();
    let held = [POTION, RARE_BLADE, FOR_A_QUEST, FIREWORK];
    let bag = (13..).zip(held).map(|(slot, id)| Item::one(slot, id));
    let mut hero = Character {
        level: 11,
        bag: bag.collect(),
        ..hero()
    };
    let mut chance = fastrand::Rng::with_seed(1);
    let mut losses = [0; 4];
    for _ in 0..101_000 {
        if let Some(slot) = lost(&hero, 0, &data, &mut chance) {
            losses[usize::from(slot - 13)] += 1;
        }
    }
    let [potion, blade, quest, firework] = losses;
    assert_eq!((blade, quest), (0, 0));
    for count in [potion, firework] {
        assert!((1_384..=1_616).contains(&count), "{count}");
    }
    hero.level = 10;
    assert!((0..1_000).all(|_| lost(&hero, 0, &data, &mut chance).is_none()));
}

/// Whoever has 30,000 penalty points loses something at each death: 8 of 78 times what it wears
/// on its head, never the weapon, and else what lies in its bag. With fewer points it loses less
/// often, and without any nothing that it wears.
#[test]
fn a_murderer_loses_more_and_first_what_it_wears() {
    let data = goods();
    let hero = Character {
        level: 11,
        equipment: vec![Item::one(0, FIREWORK), Item::one(6, FIREWORK)],
        bag: vec![Item::one(13, POTION)],
        ..hero()
    };
    let mut chance = fastrand::Rng::with_seed(1);
    let mut losses = |points| {
        let mut losses = [0; 14];
        for _ in 0..78_000 {
            if let Some(slot) = lost(&hero, points, &data, &mut chance) {
                losses[usize::from(slot)] += 1;
            }
        }
        [losses[0], losses[6], losses[13], losses.iter().sum()]
    };
    let [head, weapon, bag, all] = losses(30_000);
    assert!((7_600..=8_400).contains(&head), "{head}");
    assert_eq!((weapon, bag, all), (0, 78_000 - head, 78_000));
    for (points, of_101) in [(29_999, 71), (14_999, 51), (3_999, 31)] {
        let [.., all] = losses(points);
        let expected = 78_000 * of_101 / 101;
        assert!((expected - 800..=expected + 800).contains(&all), "{all}");
    }
    assert_eq!(losses(0)[0], 0);
}

/// Who sees a murderer is told what it does not wear any more, and it lies beside it.
#[test]
fn what_a_murderer_wore_lies_beside_it() {
    let hero = Character {
        level: 11,
        equipment: vec![Item::one(0, POTION)],
        ..hero()
    };
    let cast = vec![hero, character("Second", 979.0, 1419.0)];
    let (mut world, cast) = shard(goods(), |_| {}, cast);
    let [(s, hero), (other, _)] = cast[..] else {
        panic!("two came in");
    };
    guilty(&mut world, hero, 200_000);
    while !world.player(hero).unwrap().character.equipment.is_empty() {
        for session in [s, other] {
            frames(&mut world, session);
        }
        world.act(|world| world.died(hero, 0, CharacterDied::MONSTER));
    }
    let told = frames(&mut world, s);
    assert_eq!(told.last(), Some(&(0xB034, vec![1, 7, 0])));
    let seen = opcodes(&frames(&mut world, other));
    assert_eq!(seen, [0x3039, 0x3015]);
    let (_, find) = world.ground_items().next().expect("it lies there");
    assert_eq!(find.what.ref_id(), POTION);
}
