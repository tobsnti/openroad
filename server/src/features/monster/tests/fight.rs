//! A hurt Mangnyang in-process. It runs 22 units a second and strikes from 20:
//! its attacks reach 10 past its radius of 6 and a character's of 4.

use packets::agent::ingame::{
    ActionKind, DamageContent, HitEffect, ObjectActionRequest, ObjectActionUpdate, SkillEnd,
    BARS_SOURCE_DAMAGE, MOTION_STATE_RUN, MOTION_STATE_WALK, STATE_KIND_MOTION,
};
use packets::agent::prelude::MovementRequest;
use packets::Packet;

use super::hero;
use crate::boosts::Boosts;
use crate::features::combat::api as combat;
use crate::features::monster::fight::foe;
use crate::features::testing::fight::{armed, attack, lair, lair_with, over};
use crate::features::testing::{character, frames, send, shard, REGION};
use crate::monster::Pace;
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

/// Its first blow comes within a turn of the hit, and each next one at its first turn after one
/// to two times as long as the last of 2.4 or 2.5 s. Hero's client is told its HP after each.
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
        apart.clone().all(|gap| (72..159).contains(&gap)),
        "{steps:?}"
    );
    assert!(hp < 239);
}

/// Under a frostbite its blows last twice as long, 144 or 150 steps, and so do the pauses.
#[test]
fn a_frostbitten_monster_strikes_less_often() {
    let (mut world, cast, mob) = beside(vec![hero()], "0");
    world.monster_mut(mob).unwrap().pace = Pace {
        goes: 0.5,
        lasts: 2.0,
    };
    hurt(&mut world, cast[0], mob, 0);
    let blows = blows(&mut world, cast[0].0, mob, 900);
    let mut apart = blows.windows(2).map(|two| two[1].0 - two[0].0);
    assert!(blows.len() >= 3, "{blows:?}");
    assert!(apart.all(|gap| (144..309).contains(&gap)), "{blows:?}");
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

/// Hero hits the Mangnyang and walks 150 units west. It runs after Hero, which
/// it tells once (0x30D0, 0x30BF), to four fifths of its reach from where Hero
/// stands, and strikes there.
#[test]
fn a_monster_runs_after_who_hurt_it() {
    let (mut world, cast, mob) = beside(vec![hero()], "0");
    let (s, hero) = cast[0];
    hurt(&mut world, cast[0], mob, 0);
    walk_to(&mut world, s, REGION, 819);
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
    assert_eq!(to, 819 + 14, "at 22.5 degrees");
    assert!(last < blows[0], "{way:?} {blows:?}");
    let here = in_world(world.monster(mob).unwrap().position);
    let there = in_world(world.player(hero).unwrap().character.position);
    assert!((span(here, there) - 16.0).abs() < 0.1, "{here:?}");
}

/// Hero runs 300 units away from a Mangnyang he hurt. Five seconds after the last
/// blow it only walks after him, for he is farther than 100 units ahead, and
/// farther than 150 when he stands. That he heals himself every second is no
/// blow. It runs again once he is nearer. In a dungeon it is 100 units more, and
/// he does not get that far ahead.
#[test]
fn a_monster_walks_after_who_is_far_ahead() {
    let (run, walk) = (MOTION_STATE_RUN, MOTION_STATE_WALK);
    for (region, gaits) in [(REGION, vec![run, walk, run]), (0x8001, vec![run])] {
        let mut hero = armed(hero());
        hero.position.region = region;
        let row = format!("1933\t{}\t979.0\t0.0\t1419.0\r\n", region.cast_signed());
        let (mut world, cast) = shard(lair(&row, "0"), |_| {}, vec![hero]);
        let mob = world.monsters().next().expect("it is placed").0;
        hurt(&mut world, cast[0], mob, 0);
        walk_to(&mut world, cast[0].0, region, 669);
        let mut seen = Vec::new();
        for _ in 0..15 {
            world.healed(cast[0].1, cast[0].1, 2);
            seen.extend(over(&mut world, cast[0].0, 30));
        }
        let told = seen.into_iter().filter_map(|(_, packet)| match packet {
            Packet::EntityStateUpdate(is) if is.unique_id == mob => {
                (is.kind == STATE_KIND_MOTION).then_some(is.value)
            }
            _ => None,
        });
        assert_eq!(told.collect::<Vec<_>>(), gaits, "{region:#06x}");
    }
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
    walk_to(&mut world, s, REGION, 819);
    over(&mut world, s, 270);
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

/// Hero walks 909 units away, 50 a second, from a Mangnyang that is 100 units
/// from its place, and Second watches it. After 13 s, when it has run 119 and
/// walked 62, the gap is 500 units: it stops (0xB023) and lets go. It stands for
/// 2 to 6 s and runs home, since that is more than 250 away.
#[test]
fn a_monster_lets_go_of_who_gets_too_far() {
    let second = character("Second", 879.0, 1419.0);
    let (mut world, cast, mob) = beside(vec![hero(), second], "0");
    world.monster_mut(mob).unwrap().home.x += 100.0;
    hurt(&mut world, cast[0], mob, 0);
    walk_to(&mut world, cast[0].0, REGION, 60);
    let mut stopped = None;
    for (step, packet) in over(&mut world, cast[1].0, 30 * 60) {
        match packet {
            Packet::MovementPositionUpdate(at) if at.unique_id == mob => {
                stopped = Some((step, at.x));
            }
            Packet::MovementResponse(to) if to.unique_id == mob => {
                let Some((at, x)) = stopped else {
                    continue;
                };
                assert!((60..=180 + 18).contains(&(step - at)), "{at} {step}");
                assert!((979.0 - x - 181.0).abs() < 10.0, "{x}");
                assert!((912..996).contains(&to.x), "{to:?}");
                return;
            }
            _ => {}
        }
    }
    panic!("it does not run home: {stopped:?}");
}

/// Hero dies while the Mangnyang casts at him, and Second hits it. It lets go of Hero at once,
/// if its blow does not go ahead, but strikes nobody before the blow of 5.4 s is over.
#[test]
fn a_monster_ends_its_blow_before_it_strikes_the_next() {
    for (more, ahead) in [("", false), ("1718187120 6645362 1 3 10 0", true)] {
        let cast = [hero(), character("Second", 989.0, 1419.0)].map(armed);
        let refdata = lair_with(BESIDE, "3000", more);
        let (mut world, cast) = shard(refdata, |_| {}, cast.into());
        let mob = world.monsters().next().expect("it is placed").0;
        let [(watcher, hero), (_, second)] = cast[..] else {
            panic!("two players");
        };
        let begins = |world: &mut World| {
            (0..450).find_map(|_| {
                let seen = over(world, watcher, 1).into_iter();
                let mut blows = seen.filter_map(|(_, packet)| match packet {
                    Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                        source,
                        target,
                        ..
                    }) if source == mob => Some(target),
                    _ => None,
                });
                blows.next().map(|target| (world.steps(), target))
            })
        };
        hurt(&mut world, cast[0], mob, 0);
        let (first, at) = begins(&mut world).expect("it strikes Hero");
        world.player_mut(hero).unwrap().dead = true;
        over(&mut world, watcher, 15);
        assert_eq!(foe(&world, mob), ahead.then_some(hero));
        hurt(&mut world, cast[1], mob, 0);
        let (next, then) = begins(&mut world).expect("it strikes Second");
        assert_eq!((at, then), (hero, second));
        assert!(next >= first + 162, "{first} {next}");
    }
}

/// After a bite of 2.4 s the Mangnyang does nothing for one to two times as long, whatever its
/// delay of 3 s.
#[test]
fn a_monster_pauses_for_up_to_two_of_its_blows() {
    let (mut world, _, mob) = beside(vec![hero()], "0");
    let pace = world.monster(mob).unwrap().pace;
    let bite = world.refdata().attack_skill(160, None, &Boosts::default());
    let bite = bite.expect("it is an attack");
    let pauses = (0..300).map(|_| combat::pause(&mut world, &bite, pace));
    let pauses: Vec<u64> = pauses.collect();
    let (least, most) = (pauses.iter().min().unwrap(), pauses.iter().max().unwrap());
    assert!((72..76).contains(least), "{least}");
    assert!((140..144).contains(most), "{most}");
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

/// Hero hurts the Mangnyang badly and walks off. It does not turn to Second, who
/// hits it a little, while it runs after Hero, until there was no blow between
/// the two for twice its pause, 216 steps at most.
#[test]
fn a_monster_that_gets_no_blow_in_turns_to_the_next() {
    let second = character("Second", 989.0, 1419.0);
    let (mut world, cast, mob) = beside(vec![hero(), second], "0");
    let [(s, hero), (_, second)] = cast[..] else {
        panic!("two came in");
    };
    world.hurt(hero, mob, 50);
    walk_to(&mut world, s, REGION, 669);
    for (steps, whom) in [(30, hero), (216, second)] {
        over(&mut world, s, steps);
        world.hurt(second, mob, 1);
        assert_eq!(foe(&world, mob), Some(whom));
    }
}

/// One like Tiger Girl does not let go of Hero, who is 500 units ahead of it after
/// 13 s, but strikes Second, who hit it once, as it comes by him.
#[test]
fn a_relentless_monster_never_lets_go() {
    let second = character("Second", 700.0, 1419.0);
    let (mut world, cast, mob) = beside(vec![hero(), second], "0");
    let [(s, hero), (_, second)] = cast[..] else {
        panic!("two came in");
    };
    world.monster_mut(mob).unwrap().tactics.relentless = true;
    world.hurt(hero, mob, 50);
    walk_to(&mut world, s, REGION, 60);
    over(&mut world, s, 9);
    world.hurt(second, mob, 1);
    for (seconds, whom) in [(15, hero), (25, second)] {
        over(&mut world, s, seconds * 30);
        assert_eq!(foe(&world, mob), Some(whom));
    }
}
