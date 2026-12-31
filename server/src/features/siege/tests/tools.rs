//! What the guild of the fortress of Jangan repairs its structures with in a war.

use packets::agent::ingame::BuffRemove;
use packets::agent::prelude::ItemUseRequest;

use super::build::{reason, uses};
use super::structures::{fortress, inside, structure, TOWER};
use super::war::{comes_to_war, war_in};
use super::winch::is;
use super::*;
use crate::features::testing::fight::learn;
use crate::features::testing::steps;
use crate::tick::STEPS_PER_SECOND;

/// `ITEM_FORT_REPAIR_KIT_01` in the itemdata, and its skill.
const TOOL: u32 = 10594;
const REPAIRS: &str = "21231 824 1 1 0 0 600000 0 0 dura 12000 puls 3000 heal 0 1 0 0 \
    lnks 0 0 1 1 skc 15 8 0";

fn with_tool() -> RefData {
    let mut refdata = fortress();
    let kind = [(9, "3"), (10, "3"), (11, "1"), (12, "10")];
    let what = [(1, "10594"), (94, "150"), (119, "SKILL_21231")];
    let who = [(122, "1"), (126, "3")];
    let item = row(161, &[&kind[..], &what, &who].concat());
    refdata.add_items(&item).unwrap();
    learn(&mut refdata, REPAIRS);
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
    let (mut world, cast) = siege_in(with_tool());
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
    let (mut world, [hero, kiro, ..]) = war_in(with_tool());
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
