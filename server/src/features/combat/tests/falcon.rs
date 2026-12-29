//! The falcon of an archer: whom it strikes, how often and how hard.

use packets::agent::ingame::{FalconStrike, ObjectActionRequest};
use packets::Packet;

use super::foes::{crowd, BLUE, RED};
use super::kill::novice;
use crate::features::testing::fight::{against, arena, attack, cast, lair, learn, over, MANGNYANG};
use crate::features::testing::{row, send};
use crate::store::Character;

/// SKILL_CH_BOW_CALL_B_01, whose falcon strikes with 255 every 3.5 s.
const CALL: &str = "78 225 1 2 1000 1000 0 18 225 dura 1814400000 summ 456303 10 3500 255 0";

/// The steps a falcon rests between two blows.
const RESTS: u64 = 105;

/// The blows of falcons that `seen` tells of, and the step of each.
fn blows(seen: &[(u64, Packet)]) -> Vec<(u64, FalconStrike)> {
    let told = seen.iter().filter_map(|(step, packet)| match packet {
        Packet::FalconStrike(blow) => Some((*step, blow.clone())),
        _ => None,
    });
    told.collect()
}

/// A falcon waits for the first attack of its master. Then it strikes the same monster every
/// 3.5 s with its 255, which the mastery grows by 1 %, less what the monster is proof
/// against. What it kills counts for its master, and without an attack in the last 3.5 s it
/// rests [F OpenVSRO, e404152d5].
#[test]
fn a_falcon_strikes_whom_its_master_fights() {
    let mut refdata = lair(MANGNYANG, "0");
    // The basic attack with its weapon is one that a mastery grows ('MAAT').
    let basic = [
        (1, "2"),
        (3, "SKILL_CH_SWORD_BASE_01"),
        (7, "1"),
        (8, "2"),
        (13, "1200"),
        (50, "2"),
        (51, "3"),
        (57, "255"),
        (69, "6386804"),
        (70, "5"),
        (71, "60"),
        (74, "60"),
        (75, "1296122196"),
    ];
    refdata.add_skills(&row(119, &basic)).unwrap();
    let skills = learn(&mut refdata, CALL);
    let archer = Character {
        skills: skills.clone(),
        ..novice()
    };
    let (mut world, session, hero, mob) = against(refdata, archer);
    world.player_mut(hero).unwrap().character.mp = 9_999;
    let monster = world.monster_mut(mob).unwrap();
    monster.hp = 99_999;
    let (defense, absorption) = (monster.data.defense, monster.data.absorption);
    let deals = 255.0 * 1.01 / (1.0 + absorption / 100.0) - defense;
    send(&mut world, session, cast(skills[0]));
    assert!(blows(&over(&mut world, session, 2 * RESTS)).is_empty());
    send(&mut world, session, attack(mob));
    let seen = blows(&over(&mut world, session, 3 * RESTS));
    assert_eq!(seen.len(), 3);
    for (n, (step, blow)) in (0..).zip(&seen) {
        assert_eq!(*step, seen[0].0 + n * RESTS);
        assert_eq!((blow.target, blow.damage), (mob, deals as u16));
    }
    send(&mut world, session, ObjectActionRequest::Cancel);
    world.monster_mut(mob).unwrap().hp = 5;
    let seen = over(&mut world, session, RESTS);
    let last = blows(&seen).pop().expect("it attacked just before");
    assert_eq!(last.1.damage, FalconStrike::KILLS | 5);
    let gains = |(_, packet): &(u64, Packet)| matches!(packet, Packet::ReceiveExperience(_));
    assert!(seen.iter().any(gains));
    assert!(blows(&over(&mut world, session, 2 * RESTS)).is_empty());
}

/// In free battle it strikes a foe, who is told of it and loses the HP.
#[test]
fn a_falcon_strikes_a_foe() {
    let mut refdata = arena("");
    let skills = learn(&mut refdata, CALL);
    let (mut world, all) = crowd(refdata, &skills, &[RED, BLUE]);
    let [(red, r), (blue, b)] = all[..] else {
        panic!("two came");
    };
    world.player_mut(r).unwrap().character.mp = 9_999;
    send(&mut world, red, cast(skills[0]));
    over(&mut world, blue, RESTS);
    let foe = &mut world.player_mut(b).unwrap().character;
    foe.hp = 99_999;
    send(&mut world, red, attack(b));
    let told = blows(&over(&mut world, blue, RESTS));
    assert!(told.iter().all(|(_, blow)| blow.target == b));
    let lost = 99_999 - world.player(b).unwrap().character.hp;
    assert!(!told.is_empty() && lost > u32::from(told[0].1.damage));
}
