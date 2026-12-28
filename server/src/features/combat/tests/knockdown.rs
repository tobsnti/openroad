//! A hit that knocks down: where its target slides to, how long it lies there, and that it
//! neither acts nor is hit meanwhile.

use packets::agent::ingame::{ActionKind, HitEffect, HitPosition, ObjectActionUpdate};
use packets::agent::prelude::MovementRequest;
use packets::Packet;

use super::super::damage::Fall;
use super::super::knockdown::{fall, fell, lies};
use super::foes::{crowd, hp, BLUE, OF_17, RED};
use super::kill::{levels, novice};
use super::skill;
use crate::features::testing::fight::{against, attack, lair, learn, over, MANGNYANG};
use crate::features::testing::{frames, send, steps, wire, REGION};
use crate::store::Character;
use crate::world::{SessionId, World};

/// SKILL_CH_SWORD_KNOCKDOWN_A_01 without its casting time.
const KNOCKDOWN: &str = "33 225 1 2 0 1100 0 0 0 att 5 187 42 51 187 ko 19 50";

/// `session` casts [`KNOCKDOWN`] at `target` until that falls, for which the counter needs
/// two casts at the most: the step after which it lies no more, and where the hit says it
/// slides to.
fn knock(world: &mut World, session: SessionId, target: u32) -> (u64, HitPosition) {
    let thrown = |(_, packet): (u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            kind: ActionKind::Attack { damage },
            ..
        }) => match damage?.entities[0].hits[0].effect {
            HitEffect::Displaced { arm: 4, pos, .. } => Some(pos),
            _ => None,
        },
        _ => None,
    };
    for _ in 0..2 {
        send(world, session, skill::cast(33, target));
        for _ in 0..36 {
            let fell_at = world.steps();
            if let Some(to) = over(world, session, 1).into_iter().find_map(thrown) {
                return (fell_at + 138, to);
            }
        }
    }
    panic!("nobody fell")
}

/// The Mangnyang slides 20 units away from Hero and lies for the 3 s of its row, the 1.1 s
/// of the skill and 0.5 s. No attack takes it then, and it does nothing
/// [F OpenVSRO, e404152d5].
#[test]
fn a_monster_lies_where_the_hit_threw_it() {
    let mut refdata = lair(MANGNYANG, "0");
    let skills = learn(&mut refdata, KNOCKDOWN);
    let (mut world, a, _, mob) = against(refdata, Character { skills, ..novice() });
    world.monster_mut(mob).unwrap().hp = 9000;
    let (up, to) = knock(&mut world, a, mob);
    let at = world.monster(mob).unwrap().position;
    assert_eq!((at.region, at.x, at.z), (REGION, 999.0, 1419.0));
    let there = HitPosition {
        region: REGION,
        x: 999,
        y: 0,
        z: 1419,
    };
    assert_eq!(to, there);

    let hp = world.monster(mob).unwrap().hp;
    send(&mut world, a, attack(mob));
    let refused = |(_, packet): &(u64, Packet)| {
        let nobody = (0xB070, vec![2, 0x06, 0x30]);
        wire(packet.clone()) == nobody
    };
    let strikes = |(_, packet): &(u64, Packet)| matches!(packet, Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. }) if *source == mob);
    let left = up - world.steps();
    let lying = over(&mut world, a, left - 1);
    assert!(lies(&world, mob) && !lying.iter().any(strikes));
    assert!(lying.iter().any(refused));
    assert_eq!(world.monster(mob).unwrap().hp, hp);
    steps(&mut world, 1);
    assert!(!lies(&world, mob));
    assert!(over(&mut world, a, 150).iter().any(strikes));
}

/// Who stands is hit by a skill with `'da'` like by any other, and not by one with `'reqc'` 1.
/// Who lies is hit by no other than these two, for the percentage of their `'da'`
/// [F OpenVSRO, e404152d5].
#[test]
fn some_skills_reach_who_lies() {
    let mut refdata = lair(MANGNYANG, "0");
    let either = KNOCKDOWN
        .replace("33 225", "34 226")
        .replace("ko 19 50", "da 1000");
    let lying = either.replace("34 226", "35 227") + " reqc 1";
    let skills = learn(&mut refdata, &[KNOCKDOWN, &either, &lying].join("\n"));
    let (mut world, a, _, mob) = against(refdata, Character { skills, ..novice() });
    let mut taken = |world: &mut World, skill: u32| {
        world.monster_mut(mob).unwrap().hp = 9000;
        send(world, a, skill::cast(skill, mob));
        steps(world, 36);
        9000 - world.monster(mob).unwrap().hp
    };
    let standing = [34, 35].map(|skill| taken(&mut world, skill));
    assert!(standing[0] > 0 && standing[1] == 0, "{standing:?}");
    let down = Fall {
        chance: 0,
        to: world.monster(mob).unwrap().position,
        recovers_ms: 3000,
    };
    fell(&mut world, mob, down, 1100);
    let down = [33, 34, 35].map(|skill| taken(&mut world, skill));
    assert!(lies(&world, mob) && down[0] == 0, "{down:?}");
    assert!(
        down[1].min(down[2]) > 5 * standing[0],
        "{down:?} {standing:?}"
    );
}

/// Red and Blue, foes 5 units apart who can knock down.
fn rivals() -> (World, [(SessionId, u32); 2]) {
    let mut refdata = levels();
    refdata.add_levels(OF_17).unwrap();
    let skills = learn(&mut refdata, KNOCKDOWN);
    let (world, cast) = crowd(refdata, &skills, &[RED, BLUE]);
    (world, [cast[0], cast[1]])
}

/// The chance is the second argument at the level of the first, and 75 in 100 at the most
/// [F OpenVSRO, e404152d5].
#[test]
fn a_higher_target_falls_less_often() {
    let (mut world, [(_, red), (_, blue)]) = rivals();
    let mut chance = |level: u8| {
        world.player_mut(blue).unwrap().character.level = level;
        fall(&world, red, blue, 33).unwrap().chance
    };
    assert_eq!([1, 19, 57, 76].map(&mut chance), [75, 50, 25, 20]);
}

/// Blue lies: its attack ends, a new one is refused, it does not walk, regains nothing and
/// is hit by nobody. Death ends that.
#[test]
fn who_lies_does_nothing() {
    let (mut world, [(a, red), (b, blue)]) = rivals();
    send(&mut world, b, attack(red));
    steps(&mut world, 2);
    let at = world.player(blue).unwrap().character.position;
    let down = Fall {
        chance: 0,
        to: at,
        recovers_ms: 3000,
    };
    frames(&mut world, b);
    fell(&mut world, blue, down, 1100);
    assert!(frames(&mut world, b).contains(&(0xB074, vec![2, 0])));
    world.player_mut(blue).unwrap().character.hp = 10;
    let away = MovementRequest::ToLocation {
        region: REGION,
        x: 1069,
        y: 0,
        z: 1419,
    };
    send(&mut world, b, attack(red));
    send(&mut world, b, away);
    send(&mut world, a, attack(blue));
    steps(&mut world, 136);
    let seen = frames(&mut world, b);
    assert!(seen.contains(&(0xB070, vec![2, 0x09, 0x30])), "{seen:x?}");
    assert_eq!(world.player(blue).unwrap().character.position, at);
    assert_eq!(hp(&world, blue), 10);
    assert!(lies(&world, blue));
    crate::features::combat::api::kill(&mut world, blue);
    assert!(!lies(&world, blue));
}
