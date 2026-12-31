//! What the guild of the fortress of Jangan repairs its structures with in a war, and throws at
//! its foes.

use packets::agent::ingame::BuffRemove;
use packets::agent::prelude::ItemUseRequest;

use super::super::war::begin;
use super::applications::joins;
use super::build::{reason, uses};
use super::structures::{fortress, inside, structure, TOWER};
use super::war::{comes_to_war, war_in};
use super::winch::is;
use super::*;
use crate::features::combat::api::held;
use crate::features::testing::fight::learn;
use crate::features::testing::steps;
use crate::tick::STEPS_PER_SECOND;

/// `ITEM_FORT_REPAIR_KIT_01` in the itemdata, and its skill.
const TOOL: u32 = 10594;
const REPAIRS: &str = "21231 824 1 1 0 0 600000 0 0 dura 12000 puls 3000 heal 0 1 0 0 \
    lnks 0 0 1 1 skc 15 8 0";

/// `ITEM_FORT_SHOCK_BOMB` in the itemdata, and its skill.
const BOMB: u32 = 10593;
const SHOCK: &str = "21230 823 1 2 0 0 600000 0 0 kb 50 30 st 3000 100 0 efr 1 2 20 8 0 24";

/// [`fortress`] with the tool, which commanders and deputies may use, and the bomb.
fn with_tools() -> RefData {
    let mut refdata = fortress();
    let tool = [(1, "10594"), (11, "1"), (12, "10"), (119, "SKILL_21231")];
    let bomb = [(1, "10593"), (11, "6"), (12, "2"), (119, "SKILL_21230")];
    for (item, posts) in [(tool, "3"), (bomb, "0")] {
        let both = [(9, "3"), (10, "3"), (94, "150"), (122, "1"), (126, posts)];
        refdata
            .add_items(&row(161, &[&item[..], &both].concat()))
            .unwrap();
    }
    learn(&mut refdata, &[REPAIRS, SHOCK].join("\n"));
    refdata
}

/// What the character is sent who uses the tool on `target`.
fn repairs(world: &mut World, who: (SessionId, u32), target: u32) -> Vec<(u16, Vec<u8>)> {
    let request = ItemUseRequest::WithTarget {
        slot: 13,
        type_id: 0x50EC,
        target,
    };
    uses(world, who, TOOL, request)
}

#[test]
fn who_cannot_repair_a_structure_is_told_why() {
    let (mut world, cast) = siege_in(with_tools());
    let why = |world: &mut World, who: (SessionId, u32), target| {
        let answers = repairs(world, who, target);
        reason(world, who.1, &answers)
    };
    let tower = structure(&world, TOWER);
    assert_eq!(why(&mut world, cast[0], tower), 0x18E2);
    let [hero, kiro, ..] = comes_to_war(&mut world, cast);
    assert_eq!(why(&mut world, hero, u32::MAX), 3);
    for target in [kiro.1, tower] {
        assert_eq!(why(&mut world, hero, target), 0x18ED);
    }
    for (hp, code) in [(0, 0x18ED), (1_000, 0x18E5)] {
        world.monster_mut(tower).unwrap().hp = hp;
        assert_eq!(why(&mut world, kiro, tower), code);
    }
    let commander = 1;
    for (post, x, code) in [(4, 952.0, 0x18E6), (commander, 1_102.0, 0x18EA)] {
        is(&mut world, hero.1, post);
        world.player_mut(hero.1).unwrap().character.position = inside(x);
        assert_eq!(why(&mut world, hero, tower), code);
    }
    let town = character("", 980.0, 960.0).position;
    world.player_mut(hero.1).unwrap().character.position = town;
    assert_eq!(why(&mut world, hero, tower), 0x18E1);
}

/// One percent of the 464000 HP of the tower at once, and again after three, six and nine
/// seconds.
#[test]
fn a_tool_repairs_a_structure_little_by_little() {
    let (mut world, [hero, kiro, ..]) = war_in(with_tools());
    let tower = structure(&world, TOWER);
    world.monster_mut(tower).unwrap().hp = 1_000;
    let told = |world: &mut World, wanted: u16| {
        let told = frames(world, kiro.0).into_iter();
        let told = told.filter(|(opcode, _)| *opcode == wanted);
        told.collect::<Vec<_>>()
    };
    frames(&mut world, kiro.0);
    repairs(&mut world, hero, tower);
    let begun = told(&mut world, 0xB0BD);
    let [(_, begun)] = &begun[..] else {
        panic!("one skill begins: {begun:?}");
    };
    let its = [tower, 21231].map(u32::to_le_bytes).concat();
    assert_eq!(begun[..8], its);
    for hp in [5_640, 10_280, 14_920, 19_560] {
        assert_eq!(world.monster(tower).unwrap().hp, hp);
        steps(&mut world, 3 * STEPS_PER_SECOND);
    }
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!(world.monster(tower).unwrap().hp, 19_560);
    let instance = u32::from_le_bytes(begun[8..12].try_into().unwrap());
    let over = BuffRemove {
        buff_instance_ids: vec![instance],
    };
    assert_eq!(told(&mut world, 0xB072), [wire(Packet::BuffRemove(over))]);
}

/// What the character is sent who throws the bomb at `target`.
fn throws(world: &mut World, who: (SessionId, u32), target: u32) -> Vec<(u16, Vec<u8>)> {
    let request = ItemUseRequest::WithTarget {
        slot: 13,
        type_id: 0x136C,
        target,
    };
    uses(world, who, BOMB, request)
}

/// [`siege_in`] with Nemo in the guild of Hero, once nobody is spared any more.
fn sides() -> (World, [(SessionId, u32); 4]) {
    let (mut world, cast) = siege_in(with_tools());
    joins(&mut world, cast[0].0, cast[3]);
    steps(&mut world, 10 * STEPS_PER_SECOND);
    (world, cast)
}

#[test]
fn who_cannot_throw_a_bomb_is_told_why() {
    let (mut world, [hero, kiro, _, nemo]) = sides();
    let why = |world: &mut World, target| {
        let answers = throws(world, hero, target);
        reason(world, hero.1, &answers)
    };
    assert_eq!(why(&mut world, kiro.1), 0x18E2);
    assert!(begin(&mut world, 60));
    let tower = structure(&world, TOWER);
    for (target, code) in [(u32::MAX, 3), (tower, 0x18ED), (nemo.1, 0x18EC)] {
        assert_eq!(why(&mut world, target), code);
    }
    let town = character("", 980.0, 960.0).position;
    for (own, its, code) in [
        (inside(952.0), inside(1_103.0), 0x18EA),
        (town, town, 0x18E1),
    ] {
        world.player_mut(hero.1).unwrap().character.position = own;
        world.player_mut(kiro.1).unwrap().character.position = its;
        assert_eq!(why(&mut world, kiro.1), code);
    }
}

/// Kiro and Zoe stand 10 units apart, and Nemo between them.
#[test]
fn a_bomb_stuns_the_foes_around_its_target() {
    let (mut world, cast) = sides();
    assert!(begin(&mut world, 60));
    for ((_, uid), x) in cast.into_iter().zip([952.0, 1_000.0, 1_010.0, 1_005.0]) {
        world.player_mut(uid).unwrap().character.position = inside(x);
    }
    throws(&mut world, cast[0], cast[1].1);
    let stunned = cast.map(|(_, uid)| held(&world, uid));
    assert_eq!(stunned, [false, true, true, false]);
}
