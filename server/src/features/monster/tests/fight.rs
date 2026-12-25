//! A hurt Mangnyang in-process. It runs 22 units a second and strikes from 20:
//! its attacks reach 10 past its radius of 6 and a character's of 4.

use packets::agent::ingame::{
    ActionKind, DamageContent, HitEffect, ObjectActionRequest, ObjectActionUpdate, SkillEnd,
    BARS_SOURCE_DAMAGE, MOTION_STATE_RUN, STATE_KIND_MOTION,
};
use packets::agent::prelude::MovementRequest;
use packets::Packet;

use super::hero;
use crate::features::testing::fight::{armed, attack, lair, over};
use crate::features::testing::{character, frames, send, shard, REGION};
use crate::store::Character;
use crate::walk::{in_world, span, Point};
use crate::world::{SessionId, World};

/// The Mangnyang 10 units east of Hero.
pub(super) const BESIDE: &str = "1933\t25000\t979.0\t0.0\t1419.0\r\n";

/// The characters of `cast`, armed, in the game beside a Mangnyang whose hits
/// land `casting` ms after its blows; its uid.
fn beside(cast: Vec<Character>, casting: &str) -> (World, Vec<(SessionId, u32)>, u32) {
    let cast = cast.into_iter().map(armed).collect();
    let (world, cast) = shard(lair(BESIDE, casting), |_| {}, cast);
    let mob = world.monsters().next().expect("it is placed").0;
    (world, cast, mob)
}

/// The character of `session` attacks `mob` until it has taken more than
/// `damage` off it, and then no more.
fn hurt(world: &mut World, (session, uid): (SessionId, u32), mob: u32, damage: u32) {
    send(world, session, attack(mob));
    let taken = |world: &World| {
        let by = &world.monster(mob).unwrap().hurt_by;
        by.iter()
            .find(|(by, _)| *by == uid)
            .map_or(0, |(_, sum)| *sum)
    };
    while taken(world) <= damage {
        world.step();
    }
    send(world, session, ObjectActionRequest::Cancel);
    frames(world, session);
}

/// The character of `session` walks to `x` of `region`, on the line where all
/// of them stand.
pub(super) fn walk_to(world: &mut World, session: SessionId, region: u16, x: i32) {
    let to = MovementRequest::ToLocation {
        region,
        x,
        y: 0,
        z: 1419,
    };
    send(world, session, to);
}

/// What `damage` takes off its target.
fn dealt(damage: &DamageContent) -> u32 {
    let hits = damage.entities.iter().flat_map(|entity| &entity.hits);
    let amount = |effect: &HitEffect| match effect {
        HitEffect::Damage { value, .. } => value.amount,
        _ => 0,
    };
    hits.map(|hit| amount(&hit.effect)).sum()
}

/// The blows of `mob` that a client is sent over `steps` steps: the step, whom
/// they hit and how hard.
pub(super) fn blows(
    world: &mut World,
    session: SessionId,
    mob: u32,
    steps: u64,
) -> Vec<(u64, u32, u32)> {
    let blow = |(step, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            source,
            target,
            kind: ActionKind::Attack { damage },
            ..
        }) if source == mob => Some((step, target, dealt(&damage?))),
        _ => None,
    };
    let seen = over(world, session, steps).into_iter();
    seen.filter_map(blow).collect()
}

/// Its first blow comes within a turn of the hit, and the next ones once to
/// twice their duration (72 or 75 steps) apart, and up to a turn or two of 9
/// steps later. Hero's client is told its HP after each.
#[test]
fn a_hurt_monster_strikes_back() {
    let (mut world, cast, mob) = beside(vec![hero()], "0");
    let (s, hero) = cast[0];
    hurt(&mut world, cast[0], mob, 0);
    let mut hp = world.player(hero).unwrap().character.hp;
    let mut steps = Vec::new();
    for (step, packet) in over(&mut world, s, 450) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                target,
                kind: ActionKind::Attack { damage: Some(d) },
                ..
            }) => {
                assert_eq!(target, hero);
                steps.push(step);
                hp -= dealt(&d);
            }
            Packet::EntityBarsUpdate(bars) if bars.unique_id == hero => {
                if bars.source == BARS_SOURCE_DAMAGE {
                    assert_eq!(bars.hp, Some(hp));
                }
                hp = bars.hp.unwrap();
            }
            _ => {}
        }
    }
    assert!(steps[0] <= 10 && steps.len() >= 3, "{steps:?}");
    let apart = steps.windows(2).map(|two| two[1] - two[0]);
    assert!(
        apart.clone().all(|gap| (72..=168).contains(&gap)),
        "{steps:?}"
    );
    assert!(hp < 239);
}

/// Under a frostbite its blows are two to four times their duration apart.
#[test]
fn a_frostbitten_monster_strikes_half_as_often() {
    let (mut world, cast, mob) = beside(vec![hero()], "0");
    world.monster_mut(mob).unwrap().pace = 0.5;
    hurt(&mut world, cast[0], mob, 0);
    let blows = blows(&mut world, cast[0].0, mob, 900);
    let mut apart = blows.windows(2).map(|two| two[1].0 - two[0].0);
    assert!(blows.len() >= 3, "{blows:?}");
    assert!(apart.all(|gap| (144..=318).contains(&gap)), "{blows:?}");
}

/// A blow of a skill with a casting time comes without its hits (0xB070), which
/// land that long after (0xB071), here 30 steps.
#[test]
fn a_blow_with_a_casting_time_lands_later() {
    let (mut world, cast, mob) = beside(vec![hero()], "1000");
    let (s, hero) = cast[0];
    hurt(&mut world, cast[0], mob, 0);
    let mut struck = None;
    for (step, packet) in over(&mut world, s, 60) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success { instance, kind, .. }) => {
                assert_eq!(kind, ActionKind::None);
                struck = Some((step, instance));
            }
            Packet::SkillEnd(SkillEnd::Success { instance, kind, .. }) => {
                assert_eq!(struck, Some((step - 30, instance)));
                let ActionKind::Attack { damage: Some(d) } = kind else {
                    panic!("{kind:?}");
                };
                let hp = world.player(hero).unwrap().character.hp;
                assert_eq!(hp, 239 - dealt(&d));
                return;
            }
            _ => {}
        }
    }
    panic!("no hit landed: {struck:?}");
}

/// Hero dies of a blow, as by the admin's `kill`, and the Mangnyang lets go: it
/// strikes no more, stands for 2 s at least and goes about its way.
#[test]
fn a_monster_kills_and_lets_go() {
    let weak = Character { hp: 20, ..hero() };
    let (mut world, cast, mob) = beside(vec![weak], "0");
    let (s, hero) = cast[0];
    hurt(&mut world, cast[0], mob, 0);
    let seen = over(&mut world, s, 900);
    let at = |found: &dyn Fn(&Packet) -> bool| {
        let steps = seen.iter().filter(|(_, packet)| found(packet));
        steps.map(|(step, _)| *step).collect::<Vec<_>>()
    };
    let died = at(&|packet| matches!(packet, Packet::CharacterDied(_)));
    let struck = at(&|packet| matches!(packet, Packet::ObjectActionUpdate(_)));
    let walks = at(&|packet| matches!(packet, Packet::MovementResponse(_)));
    assert!(world.player(hero).unwrap().dead);
    assert_eq!((died.len(), &struck), (1, &died));
    assert!(walks[0] - died[0] >= 60, "{died:?} {walks:?}");
}

/// Hero hits the Mangnyang and walks 300 units west. It runs after Hero, which
/// it tells once (0x30D0, 0x30BF), to four fifths of its reach from where Hero
/// stands, and strikes there.
#[test]
fn a_monster_runs_after_who_hurt_it() {
    let (mut world, cast, mob) = beside(vec![hero()], "0");
    let (s, hero) = cast[0];
    hurt(&mut world, cast[0], mob, 0);
    walk_to(&mut world, s, REGION, 669);
    let (mut gaits, mut way, mut blows) = (Vec::new(), Vec::new(), Vec::new());
    for (step, packet) in over(&mut world, s, 600) {
        match packet {
            Packet::EntitySpeedUpdate(speeds) => {
                gaits.push((step, speeds.unique_id, speeds.run_speed as u8));
            }
            Packet::EntityStateUpdate(state) if state.kind == STATE_KIND_MOTION => {
                gaits.push((step, state.unique_id, state.value));
            }
            Packet::MovementResponse(to) if to.unique_id == mob => way.push((step, to.x)),
            Packet::ObjectActionUpdate(_) => blows.push(step),
            _ => {}
        }
    }
    let ran = way[0].0;
    assert_eq!(gaits, [(ran, mob, 22), (ran, mob, MOTION_STATE_RUN)]);
    let &(last, to) = way.last().unwrap();
    assert_eq!(to, 669 + 14, "at 22.5 degrees");
    assert!(last < blows[0], "{way:?} {blows:?}");
    let here = in_world(world.monster(mob).unwrap().position);
    let there = in_world(world.player(hero).unwrap().character.position);
    assert!((span(here, there) - 16.0).abs() < 0.1, "{here:?}");
}

/// Three Mangnyangs in one spot run after Hero and stop around him, each 12.2
/// units from the next: their bodies do not overlap.
#[test]
fn monsters_from_one_side_stand_apart() {
    let (mut world, cast) = shard(lair(&BESIDE.repeat(3), "0"), |_| {}, vec![hero()]);
    let (s, hero) = cast[0];
    let mobs: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    for mob in &mobs {
        world.hurt(hero, *mob, 1);
    }
    walk_to(&mut world, s, REGION, 669);
    over(&mut world, s, 450);
    let there = in_world(world.player(hero).unwrap().character.position);
    let at: Vec<Point> = mobs
        .iter()
        .map(|mob| in_world(world.monster(*mob).unwrap().position))
        .collect();
    for (n, mob) in at.iter().enumerate() {
        assert!((span(*mob, there) - 16.0).abs() < 0.1, "{at:?}");
        let apart = |other: &Point| span(*mob, *other) > 12.0;
        assert!(at[..n].iter().all(apart), "{at:?}");
    }
}

/// Hero walks 1,500 units away, 50 a second. After 17 s, when the Mangnyang has
/// run 375, the gap is 500 units: it stops (0xB023) and lets go. It stands for
/// 2 to 6 s and runs home, since that is more than 250 away.
#[test]
fn a_monster_lets_go_of_who_gets_too_far() {
    let (mut world, cast, mob) = beside(vec![hero()], "0");
    let s = cast[0].0;
    hurt(&mut world, cast[0], mob, 0);
    walk_to(&mut world, s, REGION - 1, 1389);
    let mut stopped = None;
    for (step, packet) in over(&mut world, s, 30 * 60) {
        match packet {
            Packet::MovementPositionUpdate(at) if at.unique_id == mob => {
                stopped = Some((step, at.x));
            }
            Packet::MovementResponse(to) if to.unique_id == mob => {
                let Some((at, x)) = stopped else {
                    continue;
                };
                assert!((60..=180 + 18).contains(&(step - at)), "{at} {step}");
                assert!((979.0 - x - 375.0).abs() < 10.0, "{x}");
                assert!((812..896).contains(&to.x), "{to:?}");
                return;
            }
            _ => {}
        }
    }
    panic!("it does not run home: {stopped:?}");
}

/// Hero hits first, then Second hits harder: the Mangnyang turns to Second.
#[test]
fn a_monster_turns_to_who_hurts_it_more() {
    let second = character("Second", 989.0, 1419.0);
    let (mut world, cast, mob) = beside(vec![hero(), second], "0");
    hurt(&mut world, cast[0], mob, 0);
    let first = blows(&mut world, cast[0].0, mob, 12);
    assert_eq!(
        first.iter().map(|blow| blow.1).collect::<Vec<_>>(),
        [cast[0].1]
    );
    let by_hero = world.monster(mob).unwrap().hurt_by[0].1;
    hurt(&mut world, cast[1], mob, by_hero * 115 / 100);
    let then = blows(&mut world, cast[0].0, mob, 300);
    assert!(
        !then.is_empty() && then.iter().all(|blow| blow.1 == cast[1].1),
        "{then:?}"
    );
}
