//! The guards that the Reds put into the fortress of Jangan, which they hold.

use glam::Vec2;
use packets::agent::entity_spawn::{parse_single_spawn, SpawnKind};
use packets::agent::prelude::ItemUseRequest;
use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeResponse};

use super::build::{reason, uses};
use super::structures::{fortress, inside, structure, INSIDE, OUTSIDE, TOWER};
use super::war::comes_to_war;
use super::winch::{is, refused as declined, says};
use super::*;
use crate::features::siege::guards::{stand, Posted};
use crate::features::siege::war::end;
use crate::features::testing::fight::{add_bites, attack, monster_row, refused};
use crate::features::testing::steps;
use crate::ground::Ground;
use crate::tick::STEPS_PER_SECOND;

/// `ITEM_COS_GUARD_CH_SPEAR_01` in the itemdata, the kind of its guards, and that of level 20.
const SPEAR: u32 = 10589;
const KIND: &str = "COS_GUARD_CH_SPEAR_01_001";
pub(super) const GUARD: u32 = 19229;
const HP: u32 = 6993;

/// The posts of the battle and of the engineer.
const BATTLE: u8 = 4;
const ENGINEER: u8 = 32;

/// [`fortress`] with the item and the guards of the levels 1 and 20 as in the user's data, but for
/// the bites of the Mangnyang, with which they fight here.
pub(super) fn with_guards() -> RefData {
    let mut refdata = fortress();
    let kind = [(9, "3"), (10, "3"), (11, "3"), (12, "7")];
    // Column 122 is 2 for an item that is only for the time without war.
    let time = (122, "2");
    let what = [(1, "10589"), (94, "100"), (119, KIND), time, (126, "5")];
    let item = row(161, &[&what[..], &kind].concat());
    refdata.add_items(&item).unwrap();
    add_bites(&mut refdata, "0", "");
    let levels = [
        ("19210", KIND, "1", "1000"),
        ("19229", "COS_GUARD_CH_SPEAR_01_020", "20", "6993"),
    ];
    for (id, name, level, hp) in levels {
        let values = [id, "0", "16", "50", "6", level, hp, "15", "1", "27", "0"];
        let kind = [(2, name), (4, KIND), (11, "4"), (12, "4")];
        let hits = [(77, "300"), (81, "3"), (82, "3000"), (83, "160")];
        let guard = monster_row(values, &[&kind[..], &hits].concat());
        refdata.add_characters(&guard).unwrap();
    }
    let guards = "1\t1\t19210\t\n1\t1\t19229\t\n";
    let tactics = [
        (0, "1901"),
        (1, "19210"),
        (5, "150"),
        (34, "1"),
        (35, "500"),
    ];
    let tactics = row(43, &tactics);
    refdata.add_fortress_guards([guards, &tactics]).unwrap();
    refdata
}

/// What the character is sent who uses the item for a guard at a spot.
pub(super) fn posts(
    world: &mut World,
    who: (SessionId, u32),
    fortress: u32,
    at: Position,
) -> Vec<Frame> {
    let request = ItemUseRequest::WithSpot {
        slot: 13,
        type_id: 0x39EC,
        fortress,
        region: at.region,
        spot: [at.x, at.y, at.z],
    };
    uses(world, who, SPEAR, request)
}

type Frame = (u16, Vec<u8>);

/// [`siege_in`] with a guard that Hero has posted by the others; its unique id.
fn guarded() -> (World, [(SessionId, u32); 4], u32) {
    let (mut world, cast) = siege_in(with_guards());
    posts(&mut world, cast[0], 1, inside(953.0));
    let guard = structure(&world, GUARD);
    drop_frames(&mut world, &cast);
    (world, cast, guard)
}

/// Which of them lose HP within ten seconds.
pub(super) fn bitten<const N: usize>(world: &mut World, who: [(SessionId, u32); N]) -> [bool; N] {
    let hp = |world: &World| who.map(|(_, uid)| world.player(uid).unwrap().character.hp);
    let (mut before, mut bitten) = (hp(world), [false; N]);
    for _ in 0..10 * STEPS_PER_SECOND {
        world.step();
        let now = hp(world);
        for (at, is_bitten) in bitten.iter_mut().enumerate() {
            *is_bitten |= now[at] < before[at];
        }
        before = now;
    }
    bitten
}

#[test]
fn a_guard_has_the_level_of_who_posts_it_and_shows_its_guild() {
    let (mut world, [hero, kiro, ..]) = siege_in(with_guards());
    let reds = world.guild_of(hero.1).unwrap();
    let answers = posts(&mut world, hero, 1, inside(953.0));
    assert!(answers.iter().any(|(opcode, _)| *opcode == 0xB04C));
    let bag = &world.player(hero.1).unwrap().character.bag;
    assert!(bag.iter().all(|item| item.slot != 13));
    let seen = frames(&mut world, kiro.0);
    let (_, record) = seen.iter().find(|(opcode, _)| *opcode == 0x3015).unwrap();
    let client = world.refdata().spawn_tables();
    let (shown, _) = parse_single_spawn(record, &client).unwrap();
    assert_eq!((shown.ref_id, shown.position.x), (GUARD, 953.0));
    let guild = (reds, "Reds".to_owned());
    assert_eq!(shown.kind, SpawnKind::Guard { guild });
    let guard = structure(&world, GUARD);
    assert_eq!(world.monster(guard).unwrap().hp, HP);
}

/// In the order in which the server asks.
#[test]
fn who_cannot_post_a_guard_is_told_why() {
    let mut refdata = with_guards();
    let wall = (Vec2::new(990.0, 900.0), Vec2::new(990.0, 1020.0));
    refdata.ground = Ground::flat(INSIDE, 0.0, vec![wall]);
    let (mut world, [hero, kiro, _, nemo]) = siege_in(refdata);
    let why = |world: &mut World, who: (SessionId, u32), fortress, at| {
        let answers = posts(world, who, fortress, at);
        reason(world, who.1, &answers)
    };
    let here = inside(953.0);
    assert_eq!(why(&mut world, nemo, 1, here), 2);
    assert_eq!(why(&mut world, kiro, 1, here), 0x18E5);
    is(&mut world, hero.1, ENGINEER);
    assert_eq!(why(&mut world, hero, 1, here), 0x18E6);
    is(&mut world, hero.1, BATTLE);
    assert_eq!(why(&mut world, hero, 1, inside(1053.0)), 0x18D8);
    assert_eq!(why(&mut world, hero, 1, inside(1000.0)), 0x18D9);
    assert_eq!(why(&mut world, hero, 6, here), 0x18E7);
    world.player_mut(hero.1).unwrap().character.level = 21;
    assert_eq!(why(&mut world, hero, 1, here), 0x1811);
    world.player_mut(hero.1).unwrap().character.level = 20;
    let town = Position {
        region: OUTSIDE,
        ..here
    };
    world.player_mut(hero.1).unwrap().character.position = town;
    assert_eq!(why(&mut world, hero, 1, town), 0x18D7);
    world.player_mut(hero.1).unwrap().character.position = here;
    for _ in 0..30 {
        posts(&mut world, hero, 1, here);
    }
    assert_eq!(why(&mut world, hero, 1, here), 0x18EF);
    let cast = comes_to_war(&mut world, [hero, kiro, nemo, nemo]);
    assert_eq!(why(&mut world, cast[0], 1, here), 0x18EE);
}

/// Hero is of its guild, and Kiro and Zoe are not.
#[test]
fn a_guard_fights_in_a_war_whoever_may_attack_it() {
    let (mut world, cast, guard) = guarded();
    assert_eq!(bitten(&mut world, cast), [false; 4]);
    assert_eq!(refused(&mut world, cast[1].0, attack(guard)), Some(0x3041));
    let [hero, kiro, zoe, _] = comes_to_war(&mut world, cast);
    assert_eq!(refused(&mut world, hero.0, attack(guard)), Some(0x303C));
    let [own, others @ ..] = bitten(&mut world, [hero, kiro, zoe]);
    assert_eq!((own, others.contains(&true)), (false, true));
    assert_eq!(refused(&mut world, kiro.0, attack(guard)), None);
    let before = world.monster(guard).unwrap().hp;
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert!(world.monster(guard).unwrap().hp < before);
    end(&mut world);
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!(bitten(&mut world, [kiro, zoe]), [false; 2]);
    assert!(world.monster(guard).unwrap().hp > 0);
}

/// Kiro's guild is not in the union of Hero's, whose two guards spare each other.
#[test]
fn guards_of_foes_fight_each_other() {
    let (mut world, cast, guard) = guarded();
    let [reds, blues] = [0, 1].map(|at| world.guild_of(cast[at].1).unwrap());
    comes_to_war(&mut world, cast);
    let posted = |world: &mut World, guild, x| {
        let its = Posted {
            fortress: 1,
            guild,
            model: GUARD,
            hp: HP,
            position: inside(x),
        };
        stand(world, None, its).unwrap()
    };
    let hp = |world: &World, uid| world.monster(uid).map_or(0, |guard| guard.hp);
    let friend = posted(&mut world, reds, 950.0);
    steps(&mut world, 10 * STEPS_PER_SECOND);
    assert_eq!([guard, friend].map(|uid| hp(&world, uid)), [HP; 2]);
    let foe = posted(&mut world, blues, 951.5);
    steps(&mut world, 10 * STEPS_PER_SECOND);
    assert!(hp(&world, foe) < HP);
    assert!(hp(&world, guard) + hp(&world, friend) < 2 * HP);
}

#[test]
fn its_guild_sends_a_guard_away() {
    let (mut world, [hero, kiro, ..], guard) = guarded();
    let away = |fortress_id| SiegeAsk::RemoveGuard { fortress_id };
    let tower = structure(&world, TOWER);
    assert_eq!(says(&mut world, hero, tower, away(1)), declined(22, 0x282A));
    assert_eq!(says(&mut world, kiro, guard, away(1)), declined(22, 0x282C));
    is(&mut world, hero.1, ENGINEER);
    assert_eq!(says(&mut world, hero, guard, away(1)), declined(22, 0x282F));
    is(&mut world, hero.1, BATTLE);
    assert_eq!(says(&mut world, hero, guard, away(6)), declined(22, 3));
    let done = wire(SiegeResponse::Done(SiegeDone::GuardRemoved));
    assert_eq!(says(&mut world, hero, guard, away(1)), [done]);
    assert_eq!(says(&mut world, hero, guard, away(1)), declined(22, 0x282A));
    steps(&mut world, 6 * STEPS_PER_SECOND);
    assert!(world.monster(guard).is_none());
}

#[test]
fn a_guard_goes_with_the_guild_that_holds_the_fortress() {
    let (mut world, [_, kiro, ..], guard) = guarded();
    assert!(world.monster(guard).unwrap().hp > 0);
    assert!(give(&mut world, 1, kiro.1));
    assert_eq!(world.monster(guard).unwrap().hp, 0);
}

/// Its HP is written once it has changed by more than 100.
#[test]
fn a_guard_stands_there_when_the_server_starts_again() {
    for (loses, kept) in [(100, HP), (101, HP - 101)] {
        let (mut world, _, guard) = guarded();
        world.monster_mut(guard).unwrap().hp = HP - loses;
        world.hurt(0, guard, 0);
        world.step();
        let again = on_store(world.take_store(), with_guards(), |_| {});
        let guards = again.monsters().filter(|(_, its)| its.guard.is_some());
        let guards: Vec<_> = guards.map(|(_, its)| (its.position.x, its.hp)).collect();
        assert_eq!(guards, [(953.0, kept)]);
    }
}

/// And leaves nothing, and is not there when the server starts again.
#[test]
fn a_guard_that_dies_does_not_come_back() {
    let (mut world, cast, guard) = guarded();
    let [_, kiro, ..] = comes_to_war(&mut world, cast);
    let before = world.player(kiro.1).unwrap().character.exp;
    world.monster_mut(guard).unwrap().hp = 1;
    send(&mut world, kiro.0, attack(guard));
    steps(&mut world, 20 * STEPS_PER_SECOND);
    assert!(world.monster(guard).is_none());
    assert_eq!(world.player(kiro.1).unwrap().character.exp, before);
    let lies: Vec<_> = world.ground_items().map(|(_, item)| item.what).collect();
    assert_eq!(lies, []);
    let again = on_store(world.take_store(), with_guards(), |_| {});
    assert!(again.monsters().all(|(_, its)| its.guard.is_none()));
}
