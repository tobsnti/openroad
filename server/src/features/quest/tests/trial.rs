//! A trial sends the hero into a world of its own, against the clock.

use packets::agent::ingame::ServerTime;

use super::*;
use crate::features::testing::arrive;
use crate::features::testing::transport::{add_suits, SUITS};
use crate::gameworld::GameWorld;
use crate::layer::Layer;
use crate::outfit::SUIT_SLOT;
use crate::quests::tests::given_trial;
use crate::store::{Item, Position};
use crate::tick::STEPS_PER_SECOND;

/// The foe of the hero, and who comes to help it.
const WOLF: u32 = 5854;
const WEASEL: u32 = 1937;

/// The quests with the trial of the soldier, and with the world for it, of which there is
/// one copy at a time.
fn with_world() -> RefData {
    let mut refdata = with_givers(given_trial());
    let world = GameWorld {
        name: "INS_QNO_CH_SOLDIER_EA1_1".to_owned(),
        copies: 1,
        players: 1,
        start: Some(Position::at(25000, 900.0, 0.0, 1400.0)),
        ..GameWorld::default()
    };
    refdata.worlds.insert(36, world);
    refdata
}

/// A hero that took the quest of the soldier.
fn candidate(refdata: RefData) -> (World, SessionId, u32) {
    let (mut world, s, uid) = hero_among(refdata, 5);
    take(&mut world, s);
    (world, s, uid)
}

/// The hero asks the soldier for the trial. What its client is sent for that.
fn go(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    talk(world, session);
    let [asks, answer] = ["04", "08"].map(|n| format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{n}"));
    assert_eq!(choose(world, session, 0), [menu(&asks, &[&answer])]);
    choose(world, session, 0)
}

/// The hero has come into the trial just now.
fn inside() -> (World, SessionId, u32) {
    let (mut world, s, _) = candidate(with_world());
    go(&mut world, s);
    let uid = arrive(&mut world, s);
    frames(&mut world, s);
    (world, s, uid)
}

/// What the client of `session` is told of its quests in the next `seconds`.
fn told(world: &mut World, session: SessionId, seconds: u64) -> Vec<(u16, Vec<u8>)> {
    steps(world, seconds * STEPS_PER_SECOND);
    let mut told = frames(world, session);
    told.retain(|(opcode, _)| [0x30D5, 0x30EC].contains(opcode));
    told
}

fn notice(number: &str) -> (u16, Vec<u8>) {
    let text = format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{number}");
    wire(QuestNotice { text })
}

/// The client shows that so many `minutes` are left.
fn time_left(minutes: u32) -> (u16, Vec<u8>) {
    let packed = minutes << 20;
    let blocks = ActiveQuest {
        time_remain: Some(ServerTime { packed }),
        ..Default::default()
    };
    change(5, 0x04, blocks)
}

/// The trial is passed, and the soldier pays for it.
fn passed() -> [(u16, Vec<u8>); 3] {
    let line = line(hunted(1, OBJECTIVE_COMPLETED));
    [line, notice("07"), done(5, SOLDIER)]
}

/// The monsters of `kind` in the copy.
fn foes(world: &World, kind: u32) -> Vec<u32> {
    let monsters = world.monsters();
    let there = monsters.filter(|(_, m)| m.position.layer == Layer::copy(36, 1));
    let foes = there.filter(|(_, m)| m.ref_id == kind);
    foes.map(|(uid, _)| uid).collect()
}

/// The hero is brought back to where it went from, and the copy goes.
fn comes_back(world: &mut World, session: SessionId) {
    steps(world, 3 * STEPS_PER_SECOND);
    let uid = arrive(world, session);
    let at = world.player(uid).unwrap().character.position;
    assert_eq!(at, character("", 350.0, 1419.0).position);
    steps(world, 2 * STEPS_PER_SECOND);
    assert!(foes(world, WOLF).is_empty() && foes(world, WEASEL).is_empty());
}

#[test]
fn who_kills_the_foe_passes_the_trial() {
    let (mut world, s, uid) = inside();
    assert_eq!(told(&mut world, s, 1), []);
    assert_eq!(told(&mut world, s, 2), [time_left(1)]);
    let wolf = foes(&world, WOLF)[0];
    world.monster_mut(wolf).unwrap().hurt(uid, 1);
    world.act(|world| world.killed(uid, wolf));
    let mut heard = frames(&mut world, s);
    heard.retain(|(opcode, _)| [0x30D5, 0x30EC].contains(opcode));
    assert_eq!(heard, passed());
    comes_back(&mut world, s);
}

/// Weasels come for the first half of the time, one every ten seconds.
#[test]
fn who_lives_when_the_time_is_up_passes_the_trial() {
    let (mut world, s, _) = inside();
    let mut helpers = Vec::new();
    let mut heard = Vec::new();
    for _ in 0..6 {
        heard.extend(told(&mut world, s, 10));
        helpers.push(foes(&world, WEASEL).len());
    }
    assert_eq!(helpers, [1, 2, 3, 3, 3, 3]);
    assert_eq!(foes(&world, WOLF).len(), 1);
    assert_eq!(heard, [time_left(1), notice("10"), time_left(0)]);
    assert_eq!(told(&mut world, s, 3), passed());
    comes_back(&mut world, s);
}

/// The hero reads that it lost and is brought back a little later. The soldier sends it
/// again, and the clock starts anew.
#[test]
fn who_dies_has_another_try() {
    let (mut world, s, uid) = inside();
    told(&mut world, s, 3);
    world.player_mut(uid).unwrap().dead = true;
    assert_eq!(told(&mut world, s, 2), [notice("11")]);
    assert_eq!(told(&mut world, s, 12), []);
    comes_back(&mut world, s);
    go(&mut world, s);
    arrive(&mut world, s);
    frames(&mut world, s);
    assert_eq!(told(&mut world, s, 1), []);
    assert_eq!(told(&mut world, s, 2), [time_left(1)]);
}

#[test]
fn nobody_goes_into_a_trial_in_a_job_suit() {
    let mut refdata = with_world();
    add_suits(&mut refdata);
    let (mut world, s, uid) = candidate(refdata);
    let worn = &mut world.player_mut(uid).unwrap().character.equipment;
    worn.push(Item::one(SUIT_SLOT, SUITS[0]));
    assert_eq!(go(&mut world, s), [(0xB04B, vec![1]), notice("09")]);
}

#[test]
fn a_trial_needs_its_world() {
    let (mut world, s, _) = hero_among(with_givers(given_trial()), 5);
    assert_eq!(talk(&mut world, s), [nothing()]);
}
