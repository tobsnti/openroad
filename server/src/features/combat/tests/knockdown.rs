//! A hit that knocks down: where its target slides to, how long it lies there, and that it
//! neither acts nor is hit meanwhile. And one that only pushes back.

use packets::agent::ingame::{
    ActionKind, HitEffect, HitPosition, ObjectActionUpdate, HIT_ARM_BACK, HIT_ARM_DOWN,
};
use packets::agent::prelude::MovementRequest;
use packets::Packet;

use super::super::attack::{held, hurl};
use super::super::damage::Fall;
use super::super::knockdown::{fall, fell, lies, taken, thrown};
use super::foes::{crowd, hp, BLUE, OF_17, RED};
use super::kill::{levels, novice};
use super::skill;
use crate::features::testing::fight::{
    against, attack, lair, lair_with, learn, monster_row, over, MANGNYANG, MONSTERS,
};
use crate::features::testing::{frames, send, steps, wire, REGION};
use crate::store::{Character, Position};
use crate::world::{SessionId, World};

/// SKILL_CH_SWORD_KNOCKDOWN_A_01 without its casting time.
pub(super) const KNOCKDOWN: &str = "33 225 1 2 0 1100 0 0 0 att 5 187 42 51 187 ko 19 50";

/// Like [`KNOCKDOWN`], but it always pushes 50 units back.
const PUSH: &str = "36 228 1 2 0 1100 0 0 0 att 5 187 42 51 187 kb 100 50";

/// `SKILL_FORT_SHOCK_BOMB`, but it always pushes back.
const SHOCK: &str = "21230 823 1 2 0 0 600000 0 0 kb 100 30 st 3000 100 0 efr 1 2 20 8 0 24";

/// `session` casts `skill` at `target` until that is thrown, for which the counter needs two
/// casts at the most: the step after which it does something again, the arm of the hit, and
/// where that says it slides to.
fn throw(world: &mut World, session: SessionId, skill: u32, target: u32) -> (u64, u8, HitPosition) {
    let thrown = |(_, packet): (u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            kind: ActionKind::Attack { damage },
            ..
        }) => match damage?.entities[0].hits[0].effect {
            HitEffect::Displaced { arm, pos, .. } => Some((arm, pos)),
            _ => None,
        },
        _ => None,
    };
    for _ in 0..2 {
        send(world, session, skill::cast(skill, target));
        for _ in 0..36 {
            let hit_at = world.steps();
            let thrown = over(world, session, 1).into_iter().find_map(thrown);
            if let Some((arm, to)) = thrown {
                let lasts = if arm == HIT_ARM_DOWN { 138 } else { 60 };
                return (hit_at + lasts, arm, to);
            }
        }
    }
    panic!("nobody was thrown")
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
    let (up, arm, to) = throw(&mut world, a, 33, mob);
    let at = world.monster(mob).unwrap().position;
    assert_eq!((at.region, at.x, at.z), (REGION, 999.0, 1419.0));
    let there = HitPosition {
        region: REGION,
        x: 999,
        y: 0,
        z: 1419,
    };
    assert_eq!((arm, to), (HIT_ARM_DOWN, there));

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
    let deals = |world: &mut World, skill: u32| {
        world.monster_mut(mob).unwrap().hp = 9000;
        send(world, a, skill::cast(skill, mob));
        steps(world, 36);
        9000 - world.monster(mob).unwrap().hp
    };
    let standing = [34, 35].map(|skill| deals(&mut world, skill));
    assert!(standing[0] > 0 && standing[1] == 0, "{standing:?}");
    let to = world.monster(mob).unwrap().position;
    fell(&mut world, mob, down(to));
    let down = [33, 34, 35].map(|skill| deals(&mut world, skill));
    assert!(lies(&world, mob) && down[0] == 0, "{down:?}");
    assert!(
        down[1].min(down[2]) > 5 * standing[0],
        "{down:?} {standing:?}"
    );
}

/// What [`KNOCKDOWN`] does to who slides to `to`.
fn down(to: Position) -> Fall {
    Fall {
        arm: HIT_ARM_DOWN,
        chance: 0,
        to,
        lasts_ms: 4600,
    }
}

/// Red and Blue, foes 5 units apart who can knock down and push back.
fn rivals() -> (World, [(SessionId, u32); 2]) {
    let mut refdata = levels();
    refdata.add_levels(OF_17).unwrap();
    let skills = learn(&mut refdata, &[KNOCKDOWN, PUSH].join("\n"));
    learn(&mut refdata, SHOCK);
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

/// The first bit of its row lets a body fall, the second lets it slide
/// [F OpenVSRO, e404152d5].
#[test]
fn a_body_is_thrown_only_as_its_row_says() {
    let thrown = |knockdown: &str| {
        let mut refdata = lair(MANGNYANG, "0");
        let own = [(81, knockdown), (82, "3000")];
        let mangnyang = monster_row(MONSTERS[0], &own);
        refdata.add_characters(&mangnyang).unwrap();
        let skills = learn(&mut refdata, &[KNOCKDOWN, PUSH].join("\n"));
        let (world, _, hero, mob) = against(refdata, Character { skills, ..novice() });
        [33, 36].map(|skill| fall(&world, hero, mob, skill).is_some())
    };
    let how = ["0", "1", "2"].map(thrown);
    assert_eq!(how, [[false, false], [true, false], [false, true]]);
}

/// Blue lies: its attack ends, a new one is refused, it does not walk, regains nothing and
/// is hit by nobody. Death ends that.
#[test]
fn who_lies_does_nothing() {
    let (mut world, [(a, red), (b, blue)]) = rivals();
    send(&mut world, b, attack(red));
    steps(&mut world, 2);
    let at = world.player(blue).unwrap().character.position;
    frames(&mut world, b);
    fell(&mut world, blue, down(at));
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

/// Blue slides 50 units away from Red and stays on its feet. For 2 s it neither walks nor
/// strikes, but it can be hit [F OpenVSRO, e404152d5].
#[test]
fn who_is_pushed_back_stands_and_does_nothing() {
    let (mut world, [(a, red), (b, blue)]) = rivals();
    let place = |world: &World| world.player(blue).unwrap().character.position;
    let before = place(&world);
    let (up, arm, to) = throw(&mut world, a, 36, blue);
    let pushed = place(&world);
    assert_eq!(arm, HIT_ARM_BACK);
    assert_eq!((to.x, to.z), (pushed.x as i32, pushed.z as i32));
    let slid = (pushed.x - before.x).hypot(pushed.z - before.z);
    assert!((slid - 50.0).abs() < 0.01, "{slid}");
    assert_eq!(taken(&world, red, blue, Some(33)), Some(100));

    frames(&mut world, b);
    send(&mut world, b, attack(red));
    let away = MovementRequest::ToLocation {
        region: REGION,
        x: 1100,
        y: 0,
        z: 1419,
    };
    send(&mut world, b, away.clone());
    let left = up - world.steps();
    steps(&mut world, left - 1);
    let seen = frames(&mut world, b);
    assert!(
        seen.contains(&(0xB074, vec![3, 0, 0x04, 0x40])),
        "{seen:x?}"
    );
    assert!(place(&world) == pushed && thrown(&world, blue).is_some());
    steps(&mut world, 1);
    assert!(thrown(&world, blue).is_none());
    send(&mut world, b, away);
    steps(&mut world, 10);
    assert!(place(&world) != pushed);
}

/// Red has not learned the skill. It takes no HP, and Blue is stunned for a second longer than
/// it is thrown [F OpenVSRO, e404152d5].
#[test]
fn what_is_hurled_pushes_back_and_stuns_at_once() {
    let (mut world, [(a, red), (_, blue)]) = rivals();
    world.player_mut(blue).unwrap().character.level = 10;
    let place = |world: &World| world.player(blue).unwrap().character.position;
    let (before, had) = (place(&world), hp(&world, blue));
    frames(&mut world, a);
    hurl(&mut world, red, 21230, blue);
    let slid = place(&world).x - before.x;
    assert_eq!((slid.abs().round(), hp(&world, blue)), (30.0, had));
    assert_eq!(thrown(&world, blue), Some(HIT_ARM_BACK));
    let told = |(_, packet): &(u64, Packet)| {
        matches!(packet, Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            skill_id: 21230, source, target, ..
        }) if (*source, *target) == (red, blue))
    };
    assert!(over(&mut world, a, 70).iter().any(told));
    assert!(thrown(&world, blue).is_none() && held(&world, blue));
    steps(&mut world, 30);
    assert!(!held(&world, blue));
}

/// Steps until character `uid` loses HP: where it was before that and is then.
fn struck(world: &mut World, uid: u32) -> [Position; 2] {
    let now = |world: &World| {
        let character = &world.player(uid).unwrap().character;
        (character.position, character.hp)
    };
    for _ in 0..400 {
        let (before, hp) = now(world);
        world.step();
        let (after, left) = now(world);
        if left < hp {
            return [before, after];
        }
    }
    panic!("nobody struck it")
}

/// The Mangnyang at x 979 knocks Hero down or pushes him back. He slides away from it, and it
/// strikes him where he lies [F OpenVSRO, e404152d5].
#[test]
fn a_monster_throws_whom_it_strikes() {
    let ko = ("27503 60 100", HIT_ARM_DOWN, 20.0);
    let kb = ("27490 100 50", HIT_ARM_BACK, 50.0);
    for (throws, arm, far) in [ko, kb] {
        let refdata = lair_with(MANGNYANG, "0", throws);
        let (mut world, s, uid, mob) = against(refdata, novice());
        world.monster_mut(mob).unwrap().hp = 10_000;
        send(&mut world, s, attack(mob));
        let mut slid = struck(&mut world, uid);
        while thrown(&world, uid).is_none() {
            slid = struck(&mut world, uid);
        }
        let [before, after] = slid;
        assert_eq!((after.x, after.z), (before.x - far, before.z));
        assert_eq!(thrown(&world, uid), Some(arm));

        let [lay, lies_now] = struck(&mut world, uid);
        assert_eq!(lies(&world, uid), arm == HIT_ARM_DOWN);
        assert_eq!(lay == after && lies_now == after, arm == HIT_ARM_DOWN);
    }
}
