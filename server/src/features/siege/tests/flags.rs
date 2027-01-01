//! What a guild puts into the fortress of Jangan for a while: a flag that helps it, a monster that
//! fights for it, and a monster for whoever wants to hunt it.

use packets::agent::ingame::{ActionCommand, ActionTarget, ObjectActionRequest};
use packets::agent::prelude::ItemUseRequest;
use sro_textdata::characterdata::StructureKind;

use super::build::{reason, uses};
use super::guards::{bitten, put};
use super::ranks::buffs;
use super::structures::{fortress, inside, structure, TOWER};
use super::war::comes_to_war;
use super::winch::is;
use super::*;
use crate::features::combat::api::slay;
use crate::features::siege::guards::Guards;
use crate::features::siege::war::end;
use crate::features::testing::fight::{add_bites, attack, learn, monster_row, refused};
use crate::features::testing::steps;
use crate::tick::STEPS_PER_SECOND;

/// `ITEM_FORT_TABLET_HANGA_GOLD`, `ITEM_FORT_TABLET_HYEONGCHEON_SILVER`,
/// `ITEM_FORT_AGGRESSIVE_FLAG` and `ITEM_FORT_SCROLL_HYEONGCHEON` in the itemdata.
const TABLET: u32 = 10588;
const TABLET_OF_A_UNIQUE: u32 = 19662;
const FLAG_ITEM: u32 = 10592;
const SCROLL: u32 = 24997;

/// What they put there for a character of level 20.
const HANGA: u32 = 19369;
const HYEONGCHEON: u32 = 22118;
const FLAG: u32 = 19545;

/// `STRUCTURE_SMALL_DEFENSIVE_POSITION_01`.
const DEFENCE: u32 = 19510;

/// The posts of the deputy and of the battle.
const DEPUTY: u8 = 2;
const BATTLE: u8 = 4;

/// The skills of the flag and of the defensive position, and a blow of the sword for 0 MP.
const SKILLS: &str = "21240 831 1 2 0 0 300000 151 0 nbuf dru 10 10 efr 3 1 250 24 0 32
21245 836 2 2 0 0 2000 150 0 nbuf dru 3 3 odar 15 3 efr 3 1 250 24 0 32
3 1 1 2 411 1022 3000 33554432 0 att 5 143 15 18 143";

/// [`fortress`] with the items, what they put there and [`SKILLS`] as in the user's data, but for
/// the bites of the Mangnyang, with which Hanga fights here.
fn with_flags() -> RefData {
    let mut refdata = fortress();
    let [hanga, hyeongcheon] = ["MOB_FW_HANGA_001", "MOB_FW_HYEONGCHEON_001"];
    let flag = "STRUCTURE_AGGRESSIVE_FLAG";
    for (id, kind, brings, when, posts) in [
        ("10588", "6", hanga, "1", "1"),
        ("19662", "6", hyeongcheon, "1", "1"),
        ("10592", "9", flag, "1", "3"),
        ("24997", "11", hyeongcheon, "2", "3"),
    ] {
        let kind = [(9, "3"), (10, "3"), (11, "3"), (12, kind)];
        let what = [(1, id), (94, "100"), (119, brings)];
        let who = [(122, when), (126, posts)];
        let item = row(161, &[&kind[..], &what, &who].concat());
        refdata.add_items(&item).unwrap();
    }
    add_bites(&mut refdata, "0", "");
    learn(&mut refdata, SKILLS);
    let bites = [(77, "300"), (81, "3"), (82, "3000"), (83, "160")];
    let fights = [&[(11, "4"), (12, "3")][..], &bites].concat();
    let mut add = |values: [&str; 11], name: &str, kind: &str, more: &[(usize, &str)]| {
        let more = [&[(2, name), (4, kind)][..], more].concat();
        refdata.add_characters(&monster_row(values, &more)).unwrap();
    };
    let first = [
        "19350", "0", "13", "29", "6", "1", "1000", "15", "1", "27", "0",
    ];
    add(first, hanga, hanga, &fights);
    let its = [
        "19369", "0", "13", "29", "6", "20", "123714", "55", "20", "65", "0",
    ];
    add(its, "MOB_FW_HANGA_020", hanga, &fights);
    let its = [
        "22118", "3", "23", "74", "9", "20", "989712", "64", "20", "65", "0",
    ];
    add(its, "MOB_FW_HYEONGCHEON_020", hyeongcheon, &[]);
    let its = [
        "19545", "0", "0", "0", "0", "0", "17000", "110", "0", "0", "0",
    ];
    add(its, flag, flag, &[(11, "4"), (12, "2"), (83, "21240")]);
    let its = [
        "19510", "0", "0", "0", "0", "1", "200000", "110", "0", "0", "0",
    ];
    let name = "STRUCTURE_SMALL_DEFENSIVE_POSITION_01";
    add(its, name, name, &[(11, "5"), (12, "4"), (83, "21245")]);
    let guards = "1\t1\t19350\t\n1\t1\t19369\t\n1\t1\t22118\t\n";
    let tactics = [
        (0, "1901"),
        (1, "19350"),
        (5, "150"),
        (34, "1"),
        (35, "500"),
    ];
    let tactics = row(43, &tactics);
    refdata.add_fortress_guards([guards, &tactics]).unwrap();
    refdata
}

/// What the character is sent who uses `item` beside it in the fortress.
fn puts(world: &mut World, who: (SessionId, u32), item: u32) -> Vec<(u16, Vec<u8>)> {
    let at = inside(953.0);
    let with_spot = |type_id| ItemUseRequest::WithSpot {
        slot: 13,
        type_id,
        fortress: 1,
        region: at.region,
        spot: [at.x, at.y, at.z],
    };
    let request = match item {
        SCROLL => ItemUseRequest::Simple {
            slot: 13,
            type_id: 0x59EC,
        },
        FLAG_ITEM => with_spot(0x49EC),
        _ => with_spot(0x31EC),
    };
    uses(world, who, item, request)
}

fn stands(world: &World, uid: u32) -> bool {
    world.monster(uid).is_some_and(|its| its.hp > 0)
}

/// Whose buffs that begin (0xB0BD) `session` is told of within two seconds.
fn helped(world: &mut World, session: SessionId) -> Vec<u32> {
    frames(world, session);
    steps(world, 2 * STEPS_PER_SECOND);
    let told = frames(world, session).into_iter();
    let begun = told.filter(|(opcode, _)| *opcode == 0xB0BD);
    begun
        .map(|(_, body)| u32::from_le_bytes(body[..4].try_into().unwrap()))
        .collect()
}

#[test]
fn who_cannot_use_a_tablet_a_flag_or_a_scroll_is_told_why() {
    let (mut world, cast) = siege_in(with_flags());
    let why = |world: &mut World, who: (SessionId, u32), item| {
        let answers = puts(world, who, item);
        reason(world, who.1, &answers)
    };
    for item in [TABLET, FLAG_ITEM] {
        assert_eq!(why(&mut world, cast[0], item), 0x18E2);
    }
    let [hero, kiro, _, nemo] = comes_to_war(&mut world, cast);
    assert_eq!(why(&mut world, hero, SCROLL), 0x18EE);
    for (post, item) in [(DEPUTY, TABLET), (BATTLE, FLAG_ITEM), (BATTLE, SCROLL)] {
        assert_eq!(why(&mut world, nemo, item), 2);
        is(&mut world, kiro.1, post);
        assert_eq!(why(&mut world, kiro, item), 0x18E6);
    }
    end(&mut world);
    let town = character("", 980.0, 960.0).position;
    world.player_mut(hero.1).unwrap().character.position = town;
    assert_eq!(why(&mut world, hero, SCROLL), 0x18E1);
}

/// It is not written down either.
#[test]
fn a_monster_of_a_tablet_fights_for_the_guild_until_the_war_is_over() {
    let (mut world, cast) = siege_in(with_flags());
    let [hero, kiro, zoe, _] = comes_to_war(&mut world, cast);
    puts(&mut world, kiro, TABLET);
    let hanga = structure(&world, HANGA);
    let guard = world.monster(hanga).unwrap().guard.unwrap();
    assert_eq!(Some(guard.guild), world.guild_of(kiro.1));
    assert_eq!(world.state::<Guards>().0.iter().count(), 0);
    let [hero_is, kiro_is, zoe_is] = bitten(&mut world, [hero, kiro, zoe]);
    assert!((hero_is || zoe_is) && !kiro_is);
    end(&mut world);
    steps(&mut world, 2);
    assert!(!stands(&world, hanga));
}

#[test]
fn a_flag_stands_for_two_minutes_and_a_monster_for_twenty() {
    for (item, model, seconds) in [(FLAG_ITEM, FLAG, 120), (TABLET, HANGA, 1200)] {
        let (mut world, cast) = siege_in(with_flags());
        let [hero, ..] = comes_to_war(&mut world, cast);
        puts(&mut world, hero, item);
        let uid = structure(&world, model);
        steps(&mut world, (seconds - 1) * STEPS_PER_SECOND);
        assert!(stands(&world, uid), "{model}");
        steps(&mut world, 2 * STEPS_PER_SECOND);
        assert!(!stands(&world, uid), "{model}");
    }
}

/// Hero and Zoe are near it too.
#[test]
fn a_flag_helps_its_guild_and_takes_only_plain_blows() {
    let (mut world, cast) = siege_in(with_flags());
    let [hero, kiro, ..] = comes_to_war(&mut world, cast);
    puts(&mut world, kiro, FLAG_ITEM);
    let flag = structure(&world, FLAG);
    assert_eq!(world.monster(flag).unwrap().hp, 17000);
    assert_eq!(helped(&mut world, hero.0), [kiro.1]);

    let skill = ObjectActionRequest::Execute(ActionCommand::CastSkill {
        ref_skill_id: 3,
        target: ActionTarget::Entity { unique_id: flag },
    });
    world.player_mut(hero.1).unwrap().character.skills.push(3);
    assert_eq!(refused(&mut world, hero.0, skill), Some(0x3006));
    assert_eq!(refused(&mut world, kiro.0, attack(flag)), Some(0x303C));
    assert_eq!(refused(&mut world, hero.0, attack(flag)), None);
    steps(&mut world, 10 * STEPS_PER_SECOND);
    let its = world.monster(flag).unwrap();
    assert!(its.hp < 17000);
    assert_eq!(its.position.x, 953.0);

    drop_frames(&mut world, &[kiro]);
    slay(&mut world, None, flag);
    assert_eq!(buffs(&mut world, kiro.0, 2), [0xB072]);
}

/// That of the Reds strikes the one of the Blues, and not their flag, which stands nearer.
#[test]
fn a_monster_of_a_tablet_goes_for_another_and_for_no_flag() {
    let (mut world, cast) = siege_in(with_flags());
    let [reds, blues] = [0, 1].map(|at| world.guild_of(cast[at].1).unwrap());
    comes_to_war(&mut world, cast);
    let hanga = (HANGA, 123_714);
    put(&mut world, reds, hanga, 1300.0);
    let flag = put(&mut world, blues, (FLAG, 17_000), 1301.0);
    let foe = put(&mut world, blues, hanga, 1310.0);
    steps(&mut world, 5 * STEPS_PER_SECOND);
    let hp = |uid| world.monster(uid).unwrap().hp;
    assert_eq!(hp(flag), 17_000);
    assert!(hp(foe) < hanga.1);
}

/// The tower is one here.
#[test]
fn a_defensive_position_helps_the_guild_of_the_fortress() {
    let (mut world, [hero, kiro, ..]) = siege_in(with_flags());
    let uid = structure(&world, TOWER);
    let tower = world.monster_mut(uid).unwrap();
    tower.ref_id = DEFENCE;
    tower.structure.as_mut().unwrap().kind = StructureKind::Defence;
    assert_eq!(helped(&mut world, kiro.0), [hero.1]);
}

/// A unique is of no guild, whether a scroll brings it or a tablet.
#[test]
fn a_unique_is_for_whoever_wants_to_hunt_it() {
    for (item, in_war) in [(SCROLL, false), (TABLET_OF_A_UNIQUE, true)] {
        let (mut world, mut cast) = siege_in(with_flags());
        if in_war {
            cast = comes_to_war(&mut world, cast);
        }
        puts(&mut world, cast[0], item);
        let unique = structure(&world, HYEONGCHEON);
        assert!(world.monster(unique).unwrap().guard.is_none(), "{item}");
    }
}
