//! The honor rank of an academy, and the list of the best.

use packets::agent::academy::AcademyRankingRequest;

use super::*;
use crate::features::academy::honor::rank_of;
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
    let mut world = restart(world);
    steps(&mut world, 1);
    let (hero, _) = enter(&mut world, "Hero");
    let (opcode, academy) = &told(&mut world, hero)[0];
    assert_eq!((*opcode, academy[20]), (0x3C81, 1));
}
