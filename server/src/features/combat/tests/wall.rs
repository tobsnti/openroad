//! The walls of ice and of fire: which hits they take, until when, and what their holder
//! can do.

use packets::agent::ingame::{
    ActionKind, Ailment, HitEffect, ObjectActionUpdate, PerEntityDamage, SkillEnd,
};
use packets::agent::prelude::MovementRequest;
use packets::Packet;

use super::super::ailment::{bring, news};
use super::super::damage::NOTHING;
use super::ailing::fiery;
use super::ailment::FIRE;
use super::blow::bite;
use super::foes::{crowd, heard, hp, BLUE, RED};
use super::kill::{levels, novice};
use super::skill::cast as cast_on;
use super::stun::STUN;
use crate::features::buff::api::wall;
use crate::features::testing::fight::{against, attack, cast, lair, learn, over, MANGNYANG};
use crate::features::testing::{record, send, steps, teleport, REGION};
use crate::store::Character;
use crate::world::{SessionId, World};

/// SKILL_CH_COLD_BINGBYEOK_A_01 against physical hits and SKILL_CH_FIRE_HWABYEOK_A_01
/// against magical ones.
const ICE: &str = "99 246 1 2 1000 1000 10000 11 165 onff 5000 41 pw 7 824 0 11 0";
const HEAT: &str = "136 283 1 2 1000 1000 5000 11 232 onff 5000 58 pw 11 1159 0 17 0";

/// The steps until a wall is up.
const RAISED: u64 = 35;

/// Whom each blow that `seen` tells of hits, and how.
fn blows(seen: &[(u64, Packet)]) -> Vec<Vec<PerEntityDamage>> {
    let kinds = seen.iter().filter_map(|(_, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { kind, .. }) => Some(kind),
        Packet::SkillEnd(SkillEnd::Success { kind, .. }) => Some(kind),
        _ => None,
    });
    let damage = kinds.filter_map(|kind| match kind {
        ActionKind::Attack { damage } => damage.as_ref(),
        _ => None,
    });
    damage.map(|damage| damage.entities.clone()).collect()
}

/// A Mangnyang bites Hero, who holds a wall of 100. The bites cost the wall what they deal,
/// but nothing more for its 19 levels above Hero, and Hero nothing until the wall broke.
/// Each is told as void on Hero and then as one on the wall, with what is left of it. With
/// the last of it the wall ends [F OpenVSRO, e404152d5].
#[test]
fn a_wall_takes_the_hits_until_it_breaks() {
    let mut refdata = lair(MANGNYANG, "0");
    let skills = learn(&mut refdata, &ICE.replace("824", "100"));
    let novice = Character {
        skills: skills.clone(),
        ..novice()
    };
    let (mut world, session, hero, mob) = against(refdata, novice);
    world.player_mut(hero).unwrap().character.mp = 9_999;
    let monster = world.monster_mut(mob).unwrap();
    monster.hp = 99_999;
    monster.data.level = 20;
    let full = hp(&world, hero);
    send(&mut world, session, cast(skills[0]));
    over(&mut world, session, RAISED);
    send(&mut world, session, attack(mob));
    let mut left: u32 = 100;
    while left > 0 {
        assert_eq!(hp(&world, hero), full);
        for told in blows(&over(&mut world, session, 1)) {
            if told[0].target == mob {
                continue;
            }
            let [on_hero, on_wall] = &told[..] else {
                panic!("{told:?}");
            };
            assert_eq!((on_hero.target, on_wall.target), (hero, hero));
            assert!(on_hero.hits.iter().all(|hit| *hit == NOTHING));
            for hit in &on_wall.hits {
                let HitEffect::Walled { value, holds, .. } = hit.effect else {
                    assert_eq!((left, hit), (0, &NOTHING));
                    continue;
                };
                // At most 200 percent of 19, over the 11 percent it absorbs.
                assert!(value.amount <= 34, "{value:?}");
                left = left.saturating_sub(value.amount);
                let tells = HitEffect::Walled {
                    value,
                    left: left as u16,
                    holds: 100,
                };
                assert_eq!((&hit.effect, holds), (&tells, 100));
                assert_eq!(hit.killing_blow, left == 0);
            }
        }
    }
    assert_eq!(wall(&world, hero), None);
    let seen = over(&mut world, session, 200);
    let ends = |(_, packet): &(u64, Packet)| matches!(packet, Packet::BuffRemove(_));
    assert!(seen.iter().take(20).any(ends));
    let next = blows(&seen).into_iter();
    let next = next.filter(|told| told[0].target == hero);
    assert_eq!(next.map(|told| told.len()).max(), Some(1));
    assert!(hp(&world, hero) < full);
}

/// A wall of fire keeps off the fire of a monster too, whose hits it does not take
/// [F OpenVSRO, e404152d5].
#[test]
fn a_wall_keeps_off_the_fire_of_a_monster() {
    let mut refdata = fiery();
    let skills = learn(&mut refdata, HEAT);
    let novice = Character {
        skills: skills.clone(),
        ..novice()
    };
    let (mut world, session, hero, _) = against(refdata, novice);
    world.player_mut(hero).unwrap().character.mp = 9_999;
    send(&mut world, session, cast(skills[0]));
    steps(&mut world, RAISED);
    let full = hp(&world, hero);
    bite(&mut world, hero, 1.0, false);
    assert!(hp(&world, hero) < full);
    assert_eq!(news(&mut world, hero).0, 0);
}

/// Red and Blue, foes 5 units apart who can `skills`, the first of which is the wall that
/// Blue holds: the world, their sessions and uids, and the skills.
fn behind(skills: &str) -> (World, [(SessionId, u32); 2], Vec<u32>) {
    let mut refdata = levels();
    let skills = learn(&mut refdata, skills);
    let (mut world, both) = crowd(refdata, &skills, &[RED, BLUE]);
    for (_, uid) in &both {
        world.player_mut(*uid).unwrap().character.mp = 9_999;
    }
    let (blue, _) = both[1];
    send(&mut world, blue, cast(skills[0]));
    over(&mut world, blue, RAISED);
    (world, [both[0], both[1]], skills)
}

/// Red stuns Blue with a blow that also burns, a hundred times as hard. A wall takes the
/// part it is for, and Blue the other. The wall of ice keeps off the stun, and the wall of
/// fire the fire [F OpenVSRO, e404152d5].
#[test]
fn a_wall_takes_the_part_of_a_blow_that_it_is_for() {
    let fire = FIRE.replace("16 26", "1600 2600");
    for (line, comes) in [(ICE, Ailment::Burn), (HEAT, Ailment::Stun)] {
        let (mut world, [(red, _), (_, b)], skills) = behind(&[line, &fire, STUN].join("\n"));
        send(&mut world, red, cast(skills[1]));
        send(&mut world, red, cast_on(skills[2], b));
        let mut after = 0;
        let told = loop {
            // It hears of the blow a step after it.
            if let Some(told) = blows(&over(&mut world, red, 1)).pop() {
                break told;
            }
            // Recovery would cut it to the most that Blue can have.
            let has = &mut world.player_mut(b).unwrap().character.hp;
            after = std::mem::replace(has, 9_999);
        };
        assert_eq!(told.len(), 2, "{line}");
        assert_eq!(told[1].hits, [NOTHING], "{line}");
        assert_eq!(news(&mut world, b).0, comes.bit(), "{line}");
        let dealt = told[0].hits[0].value().unwrap().amount;
        assert_eq!(after, 9_999 - dealt, "{line}");
        let left = wall(&world, b).map(|(_, left)| left);
        if comes == Ailment::Burn {
            assert!(dealt > 900, "{dealt}");
            assert!(
                left.is_some_and(|left| (700..824).contains(&left)),
                "{left:?}"
            );
        } else {
            assert!((1..100).contains(&dealt), "{dealt}");
            assert_eq!(left, None);
        }
    }
}

/// Who holds a wall stands in a motion of its own, does not walk and raises no second
/// wall. A stun ends it [F OpenVSRO, e404152d5].
#[test]
fn who_holds_a_wall_stays_behind_it() {
    let lines = [ICE, HEAT, STUN].join("\n");
    let (mut world, [(red, a), (blue, b)], skills) = behind(&lines);
    let stands = world.player(b).unwrap().character.position;
    heard(&mut world, blue);
    let away = MovementRequest::ToLocation {
        region: REGION,
        x: 900,
        y: 0,
        z: 1419,
    };
    send(&mut world, blue, away);
    send(&mut world, blue, cast(skills[1]));
    steps(&mut world, 30);
    assert!(heard(&mut world, blue).contains(&(0xB070, vec![2, 0x09, 0x30])));
    assert_eq!(world.player(b).unwrap().character.position, stands);
    teleport(&mut world, red, 969.0, 1419.0);
    let shown = record(&mut world, red, b).state.unwrap();
    assert_eq!(shown.motion_state, 17);
    bring(&mut world, a, b, skills[2], 1);
    assert_eq!(wall(&world, b), None);
}
