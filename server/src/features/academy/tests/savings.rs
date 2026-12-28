//! What Kiro, an apprentice, puts by, and what it and Hero, its leader, make of it. Rin is a
//! guardian.

use packets::agent::academy_savings::AcademyPassRequest;

use super::super::savings::{self, Points};
use super::*;
use crate::features::testing::{enter, steps};
use crate::registrar::KillBonus;

/// The ids of Hero and Kiro in the store.
const HERO: u32 = 1;
const KIRO: u32 = 2;

/// A kind, and the minutes and the points of savings.
fn own(kind: u8, minutes: u32, points: u32) -> (u16, Vec<u8>) {
    let numbers = [minutes, points].map(u32::to_le_bytes).concat();
    (0x3C82, [&[kind][..], &numbers].concat())
}

/// A kind, and one gift: its minutes, who gave it and its points.
fn gift(kind: u8, minutes: u32, from: u32, points: u32) -> (u16, Vec<u8>) {
    let numbers = [minutes, from, points].map(u32::to_le_bytes).concat();
    (0xB483, [&[kind, 1][..], &numbers].concat())
}

/// The character with the id `id` has the points `left` from `from`, `minutes` old at `now`.
fn has(world: &mut World, id: u32, (from, left): (u32, u32), now: u64, minutes: u64) {
    let since = now - 60 * minutes;
    let mut members = academy_mut(world, 1).members.iter_mut();
    let member = members.find(|m| m.character == id).unwrap();
    member.points.push(Points { from, left, since });
}

/// Whose points the character with the id `id` has, and how many.
fn points(world: &World, id: u32) -> Vec<(u32, u32)> {
    let mut members = academy(world, 1).members.iter();
    let member = members.find(|m| m.character == id).unwrap();
    member.points.iter().map(|p| (p.from, p.left)).collect()
}

fn pass_on(world: &mut World, session: SessionId) {
    send(world, session, AcademyPassRequest);
}

/// A whole monster is worth ten points, and a bit more than half of one five. Only the first
/// begins the savings. A guardian and the leader have none.
#[test]
fn an_apprentice_saves_for_each_kill() {
    let (mut world, [hero, kiro, rin]) = three();
    let saved = |points| KillBonus {
        cumulated: Some(points),
        ..KillBonus::default()
    };
    assert_eq!(world.kill_bonus(kiro.1, 1.0), saved(10));
    assert_eq!(told(&mut world, kiro.0), [own(0, 1440, 0)]);
    assert_eq!(world.kill_bonus(kiro.1, 0.55), saved(15));
    assert_eq!(world.kill_bonus(hero.1, 1.0), KillBonus::default());
    assert_eq!(world.kill_bonus(rin.1, 1.0), KillBonus::default());
    for (session, _) in [hero, kiro, rin] {
        assert_eq!(told(&mut world, session), []);
    }
}

/// Before they are an hour old nothing happens. Then Hero gets a fifth, which replaces what
/// is left of an older gift, and Kiro the rest from Hero.
#[test]
fn savings_of_an_hour_are_shared_with_the_leader() {
    let (mut world, [hero, kiro, _]) = three();
    let now = unix_now();
    has(&mut world, HERO, (KIRO, 3), now, 700);
    has(&mut world, KIRO, (KIRO, 99), now, 58);
    pass_on(&mut world, kiro.0);
    assert_eq!(told(&mut world, kiro.0), []);
    academy_mut(&mut world, 1).members[1].points[0].since -= 120;
    pass_on(&mut world, kiro.0);
    assert_eq!(told(&mut world, hero.0), [gift(0, 1440, KIRO, 19)]);
    let shared = [(0x3C82, vec![5]), gift(0, 1440, HERO, 79)];
    assert_eq!(told(&mut world, kiro.0), shared);
    assert_eq!(points(&world, HERO), [(KIRO, 19)]);
    assert_eq!(points(&world, KIRO), [(HERO, 79)]);
}

/// Hero is not in the game: Kiro keeps its savings.
#[test]
fn savings_are_not_shared_without_the_leader() {
    let (mut world, [hero, kiro, _]) = three();
    let now = unix_now();
    has(&mut world, KIRO, (KIRO, 99), now, 61);
    world.disconnect(hero.0);
    told(&mut world, kiro.0);
    pass_on(&mut world, kiro.0);
    assert_eq!(told(&mut world, kiro.0), [(0xB483, vec![2])]);
    assert_eq!(points(&world, KIRO), [(KIRO, 99)]);
}

/// Each kill takes ten points of Hero's older gift, for ten percent, and what is left of it
/// in the end. Then the next one has its turn.
#[test]
fn a_gift_is_used_up_by_kills() {
    let (mut world, [hero, ..]) = three();
    let now = unix_now();
    has(&mut world, HERO, (KIRO, 14), now, 5);
    has(&mut world, HERO, (3, 8), now, 1);
    let used = |percent, accumulated| KillBonus {
        percent,
        cumulated: None,
        accumulated,
    };
    assert_eq!(world.kill_bonus(hero.1, 0.1), used(10, Some((KIRO, 4))));
    assert_eq!(told(&mut world, hero.0), []);
    assert_eq!(world.kill_bonus(hero.1, 0.1), used(4, Some((KIRO, 0))));
    assert_eq!(told(&mut world, hero.0), [gift(5, 0, KIRO, 0)]);
    assert_eq!(world.kill_bonus(hero.1, 0.1), used(8, None));
    assert_eq!(told(&mut world, hero.0), [gift(5, 0, 3, 0)]);
    assert_eq!(world.kill_bonus(hero.1, 0.1), used(0, None));
}

/// The minutes are told in tens, and one by one at the end. The savings stay, but grow no
/// more, and the gift is gone.
#[test]
fn points_last_a_day() {
    let (mut world, [_, kiro, _]) = three();
    let now = unix_now();
    has(&mut world, KIRO, (KIRO, 99), now, 1440 - 30);
    has(&mut world, KIRO, (HERO, 50), now, 1440 - 40);
    let mut after = |minutes: u64| {
        savings::tell_times(&mut world, now + 60 * minutes);
        told(&mut world, kiro.0)
    };
    let left = |minutes: u32| (0x3C86, minutes.to_le_bytes().to_vec());
    let gift_left = |minutes: u32| (0x3C87, [minutes, HERO].map(u32::to_le_bytes).concat());
    assert_eq!(after(0), [left(30), gift_left(40)]);
    assert_eq!(after(1), []);
    assert_eq!(after(21), [left(9)]);
    assert_eq!(after(30), [own(7, 0, 99), gift_left(10)]);
    assert_eq!(after(31), [gift_left(9)]);
    assert_eq!(after(40), [gift(5, 0, HERO, 0)]);
    assert_eq!(after(50), []);
    let own = &mut academy_mut(&mut world, 1).members[1].points[0];
    own.since = now - 60 * 1440;
    assert_eq!(world.kill_bonus(kiro.1, 1.0), KillBonus::default());
    assert_eq!(points(&world, KIRO), [(KIRO, 99)]);
}

/// They outlive the server, and the client is told of them as the character comes in.
#[test]
fn points_are_told_at_every_entry() {
    let (mut world, _) = three();
    let now = unix_now();
    has(&mut world, KIRO, (KIRO, 99), now, 60);
    has(&mut world, KIRO, (HERO, 50), now, 120);
    steps(&mut world, 1);
    let mut world = restart(world);
    let (session, _) = enter(&mut world, "Kiro");
    let mut told = told(&mut world, session);
    told.retain(|(opcode, _)| [0x3C82, 0xB483].contains(opcode));
    assert_eq!(told, [gift(1, 1320, HERO, 50), own(1, 1380, 99)]);
}

/// With level 40 Kiro loses all of them, and gets none any more.
#[test]
fn an_apprentice_that_may_graduate_has_no_points() {
    let (mut world, [_, kiro, _]) = three();
    let now = unix_now();
    // At no full ten minutes, which it would be told of.
    has(&mut world, KIRO, (KIRO, 99), now, 65);
    has(&mut world, KIRO, (HERO, 50), now, 65);
    let c = &mut world.player_mut(kiro.1).unwrap().character;
    (c.level, c.max_level) = (40, 40);
    steps(&mut world, 1);
    let mut told = told(&mut world, kiro.0);
    told.retain(|(opcode, _)| *opcode != 0x3C80);
    assert_eq!(told, [(0x3C82, vec![8]), gift(8, 0, HERO, 0)]);
    assert_eq!(world.kill_bonus(kiro.1, 1.0), KillBonus::default());
    assert_eq!(points(&world, KIRO), []);
}

/// What Kiro gave Hero goes with it.
#[test]
fn a_gift_goes_with_who_gave_it() {
    let (mut world, [hero, ..]) = three();
    has(&mut world, HERO, (KIRO, 50), unix_now(), 60);
    expel(&mut world, hero.0, "Kiro");
    assert_eq!(points(&world, HERO), []);
}
