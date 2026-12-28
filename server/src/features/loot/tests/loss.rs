//! What a death costs a character from its bag.

use packets::agent::ingame::CharacterDied;

use super::super::loss::lost;
use super::{add_goods, bag, goods, hero, FIREWORK, FOR_A_QUEST, POTION, RARE_BLADE};
use crate::features::combat::api::strike;
use crate::features::testing::fight::{lair, MANGNYANG};
use crate::features::testing::{character, frames, item_log, opcodes, shard};
use crate::persist::rows::Value;
use crate::store::{Character, Item};
use crate::world::World;

/// Hero, level 17, dies of the Mangnyang's blow again and again, until one of her
/// deaths costs her the potions in her bag. Her client is told so after the
/// death, as if she had thrown them away, Second is shown them, and they are
/// kept for nobody. The item log has them as thrown away. An enemy in a guild war may
/// cost her as much, but not a foe of her job or in free battle.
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
    let dies = |world: &mut World, cause| {
        for _ in 0..200 {
            world.act(|world| world.died(hero, mob, cause));
        }
    };
    for cause in [CharacterDied::JOB, CharacterDied::FREE_BATTLE] {
        dies(&mut world, cause);
    }
    assert!(!bag(&world, hero).is_empty());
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

    world.player_mut(hero).unwrap().character.bag = vec![Item::new(14, POTION, 30)];
    dies(&mut world, CharacterDied::GUILD_WAR);
    assert!(bag(&world, hero).is_empty());
    let log = item_log(world);
    assert_eq!((log.len(), &log[0][0]), (2, &Value::from(31_u8)));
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
        if let Some(at) = lost(&hero, &data, &mut chance) {
            losses[at] += 1;
        }
    }
    let [potion, blade, quest, firework] = losses;
    assert_eq!((blade, quest), (0, 0));
    for count in [potion, firework] {
        assert!((1_384..=1_616).contains(&count), "{count}");
    }
    hero.level = 10;
    assert!((0..1_000).all(|_| lost(&hero, &data, &mut chance).is_none()));
}
