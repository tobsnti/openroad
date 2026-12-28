//! The honor rank of an academy, and the list of the best.

use packets::agent::academy::AcademyRankingRequest;

use super::*;
use crate::features::academy::honor::rank_of;
use crate::features::testing::fight::{arena, learn};
use crate::features::testing::{enter, steps};

/// The academy `number` has `rating` points, and is ranked by them from midnight on.
fn is_rated(world: &mut World, number: u32, rating: i32) {
    academy_mut(world, number).rating = rating;
}

fn a_night_goes_by(world: &mut World) {
    world.state_mut::<Academies>().ranking.day = 0;
    steps(world, 1);
}

/// 0x7478 from `session`: what `npc` has of the best academies.
fn read_list(world: &mut World, session: SessionId, npc: u32) -> Vec<u8> {
    send(world, session, AcademyRankingRequest { npc_unique_id: npc });
    let mut answers = testing::frames(world, session);
    answers.retain(|(opcode, _)| *opcode == 0xB478);
    answers.pop().expect("an answer").1
}

/// A line of the list: the academy of `leader`, with nobody who graduated and no guild.
fn line(place: u8, rank: u8, leader: &str, level: u8) -> Vec<u8> {
    let head = [&[place, 0, 0, 0, rank][..], &text(leader)].concat();
    [&head[..], &[level, level, 0, 0, 0, 0], &text("")].concat()
}

/// 0x3C80 type 12: the academy has another honor rank.
fn has_rank(rank: u8) -> (u16, Vec<u8>) {
    update(12, &[rank])
}

/// Hero's academy needs more than 10 points. Rin's has more than it, and both have the best
/// rank until Hero's loses points.
#[test]
fn an_academy_has_honor_from_the_next_night_on() {
    let (mut world, [(hero, _), (kiro, _), (rin, rin_uid)], npc) = two();
    select(&mut world, hero, npc);
    roster::found(&mut world, rin_uid);
    is_rated(&mut world, 1, 10);
    a_night_goes_by(&mut world);
    assert_eq!(read_list(&mut world, hero, npc), [1, 0]);

    is_rated(&mut world, 1, 11);
    is_rated(&mut world, 2, 12);
    steps(&mut world, 1);
    assert_eq!(read_list(&mut world, hero, npc), [1, 0]);
    a_night_goes_by(&mut world);
    for session in [hero, kiro, rin] {
        assert_eq!(told(&mut world, session), [has_rank(1)]);
    }
    let lines = [line(1, 1, "Rin", 45), line(2, 1, "Hero", 60)].concat();
    let list = [&[1, 2][..], &lines].concat();
    assert_eq!(read_list(&mut world, hero, npc), list);

    is_rated(&mut world, 1, 10);
    a_night_goes_by(&mut world);
    assert_eq!(told(&mut world, kiro), [has_rank(5)]);
    assert_eq!(told(&mut world, rin), []);
}

/// 51 academies with the same points, the oldest first.
#[test]
fn the_place_makes_the_rank_and_50_have_one() {
    let cast = (1..=51).map(|n| character(&format!("P{n}"), 900.0, 1419.0));
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast.collect());
    for (_, uid) in cast {
        let number = roster::found(&mut world, uid);
        is_rated(&mut world, number, 11);
    }
    a_night_goes_by(&mut world);
    let places = [1, 5, 6, 15, 16, 30, 31, 50, 51];
    let ranks = places.map(|place| rank_of(&world, place));
    assert_eq!(ranks, [1, 1, 2, 2, 3, 3, 4, 4, 5]);
}

/// Hero has not selected the keeper.
#[test]
fn only_a_keeper_has_the_list() {
    let (mut world, [(hero, _), ..], npc) = town();
    assert_eq!(read_list(&mut world, hero, npc), refusal(3));
}

/// The record of the academy says its rank, right after its number and its date.
#[test]
fn the_next_server_ranks_the_academies_as_it_starts() {
    let (mut world, ..) = two();
    is_rated(&mut world, 1, 11);
    steps(&mut world, 1);
    let mut world = restart(world);
    steps(&mut world, 1);
    let (hero, _) = enter(&mut world, "Hero");
    let (opcode, academy) = &told(&mut world, hero)[0];
    assert_eq!((*opcode, academy[20]), (0x3C81, 1));
}

/// SKILL_TC_COPPER_BUFF_01, SILVER, GOLD and CROWN, rows of the user's skilldata as [`learn`]
/// takes them.
const BUFFS: &str = "\
    12000 811 1 1 0 0 1000 0 0 nbuf hr 0 10\n\
    12001 812 1 1 0 0 1000 0 0 nbuf hst3 20\n\
    12002 813 1 1 0 0 1000 0 0 nbuf dru 5 5 odar 15 5\n\
    12003 814 1 1 0 0 1000 0 0 nbuf hwir 120";

/// Who gets the buff of which skill in the next second (0xB0BD), and how many buffs end
/// (0xB072), as `session` is told.
fn buffs(world: &mut World, session: SessionId) -> (Vec<(u32, u32)>, usize) {
    steps(world, 30);
    let told = testing::frames(world, session);
    let of = |kind| told.iter().filter(move |(opcode, _)| *opcode == kind);
    let number = |body: &[u8]| u32::from_le_bytes(body.try_into().unwrap());
    let begun = of(0xB0BD).map(|(_, body)| (number(&body[..4]), number(&body[4..8])));
    (begun.collect(), of(0xB072).count())
}

/// The first rank has the buffs of all four. Kiro is an apprentice, and has none.
#[test]
fn the_honor_of_an_academy_strengthens_its_leader() {
    let mut refdata = arena("");
    learn(&mut refdata, BUFFS);
    let two = ["Hero", "Kiro"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, two) = shard(refdata, |_| {}, two.into());
    let (hero, kiro) = (two[0], two[1]);
    roster::found(&mut world, hero.1);
    comes(&mut world, hero.0, kiro);
    assert_eq!(buffs(&mut world, kiro.0), (vec![], 0));
    is_rated(&mut world, 1, 11);
    a_night_goes_by(&mut world);
    let all = [12000, 12001, 12002, 12003].map(|skill| (hero.1, skill));
    assert_eq!(buffs(&mut world, kiro.0), (all.into(), 0));
    is_rated(&mut world, 1, 10);
    a_night_goes_by(&mut world);
    assert_eq!(buffs(&mut world, kiro.0), (vec![], 4));
}
