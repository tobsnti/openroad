//! A trial sends the hero into a world of its own, against the clock.

use packets::agent::ingame::BODY_STATE_BERSERK;
use packets::agent::scene::QuestScene;

use super::snare::{ITEM, LIES};
use super::tools::{bag, cannot, refused, uses, SKIN, TOOL as LETTER};
use super::*;
use crate::features::testing::transport::{add_transport, transport_is_out, SUITS};
use crate::features::testing::{arrive, fight, row};
use crate::gameworld::GameWorld;
use crate::layer::Layer;
use crate::outfit::SUIT_SLOT;
use crate::quests::tests::{given_ghost, given_scene, given_snares, given_trial};
use crate::store::{Item, Position};

/// The foe of the hero, and who comes to help it.
const WOLF: u32 = 5854;
const WEASEL: u32 = 1937;

/// The `quests` with a trial of the soldier, and with the world for it, of which there is
/// one copy at a time.
pub(super) fn with_world(quests: RefData) -> RefData {
    let mut refdata = with_givers(quests);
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
pub(super) fn go(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    talk(world, session);
    let [asks, answer] = ["04", "08"].map(|n| format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{n}"));
    assert_eq!(choose(world, session, 0), [menu(&asks, &[&answer])]);
    choose(world, session, 0)
}

/// The hero has come into the trial just now.
fn inside() -> (World, SessionId, u32) {
    inside_of(with_world(given_trial()))
}

/// The same with the trial of the `refdata`.
fn inside_of(refdata: RefData) -> (World, SessionId, u32) {
    let (mut world, s, _) = candidate(refdata);
    go(&mut world, s);
    let uid = arrive(&mut world, s);
    frames(&mut world, s);
    (world, s, uid)
}

/// The hero has come to where the ghost will be, in a server that also has what `extra`
/// registers. What its client was sent there is still to be read.
fn haunted(extra: fn(&mut Registrar)) -> (World, SessionId, u32) {
    let (mut world, s, _) = hero_with(with_world(given_ghost()), 5, extra);
    take(&mut world, s);
    go(&mut world, s);
    let uid = arrive(&mut world, s);
    (world, s, uid)
}

/// The hero kills the wolf. What its client is told of the quests.
fn wins(world: &mut World, session: SessionId, uid: u32) -> Vec<(u16, Vec<u8>)> {
    let wolf = foes(world, WOLF)[0];
    world.monster_mut(wolf).unwrap().hurt(uid, 1);
    world.act(|world| world.killed(uid, wolf));
    told(world, session, 0)
}

/// The trial is passed, and the soldier pays for it. The clock is gone.
fn passed() -> [(u16, Vec<u8>); 4] {
    let line = line(hunted(1, OBJECTIVE_COMPLETED));
    [line, notice("07"), done(5, SOLDIER), limit(u32::MAX)]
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
    assert_eq!(wins(&mut world, s, uid), passed());
    comes_back(&mut world, s);
}

/// The snare is gone then, but the wolf is not caught. The snares that are left are of no use
/// when the trial is over.
#[test]
fn the_foe_stands_still_in_a_snare() {
    let mut refdata = with_world(given_snares());
    refdata.add_items(&row(161, &ITEM)).unwrap();
    fight::learn(&mut refdata, &LIES.replace("1937", "5854"));
    let (mut world, s, uid) = inside_of(refdata);
    uses(&mut world, s);
    assert_eq!(world.skill_objects().count(), 1);
    assert_eq!(bag(&world, uid), [(LETTER, 2)]);

    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!(world.skill_objects().count(), 0);
    let wolf = foes(&world, WOLF)[0];
    let still = world.monster(wolf).unwrap().still_until - world.steps();
    assert!(
        (8 * STEPS_PER_SECOND..=10 * STEPS_PER_SECOND).contains(&still),
        "{still}"
    );
    assert!(frames(&mut world, s)
        .iter()
        .all(|(opcode, _)| *opcode != 0x330F));

    assert_eq!(wins(&mut world, s, uid), passed());
    assert_eq!(uses(&mut world, s), refused(cannot()));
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
    let lost = [notice("11"), limit(u32::MAX)];
    assert_eq!(told(&mut world, s, 2), lost);
    assert_eq!(told(&mut world, s, 12), []);
    comes_back(&mut world, s);
    go(&mut world, s);
    arrive(&mut world, s);
    frames(&mut world, s);
    assert_eq!(told(&mut world, s, 1), []);
    assert_eq!(told(&mut world, s, 2), [time_left(1)]);
}

#[test]
fn nobody_goes_into_a_trial_in_a_job_suit_or_with_a_transport() {
    let mut refdata = with_world(given_trial());
    add_transport(&mut refdata, "99");
    let (mut world, s, uid) = candidate(refdata);
    let stays = [(0xB04B, vec![1]), notice("09")];
    let worn = &mut world.player_mut(uid).unwrap().character.equipment;
    worn.push(Item::one(SUIT_SLOT, SUITS[0]));
    assert_eq!(go(&mut world, s), stays);

    let worn = &mut world.player_mut(uid).unwrap().character.equipment;
    worn.clear();
    transport_is_out(&mut world, (s, uid), Vec::new());
    assert_eq!(go(&mut world, s), stays);
}

/// A scene comes before the ghost.
#[test]
fn a_scene_comes_before_the_ghost() {
    let (mut world, s, _) = haunted(|_| {});
    let scene = QuestScene {
        name: "ROC".to_owned(),
        seconds: 2,
    };
    let sent = frames(&mut world, s);
    assert!(sent.contains(&wire(Packet::QuestScene(scene))));
    assert_eq!(told(&mut world, s, 1), []);
    assert!(foes(&world, WOLF).is_empty());
    assert_eq!(told(&mut world, s, 2), [time_left(1)]);
    assert_eq!(foes(&world, WOLF).len(), 1);
}

#[test]
fn where_nobody_fights_the_trial_is_passed_after_the_scene() {
    let (mut world, s, _) = inside_of(with_world(given_scene()));
    assert_eq!(told(&mut world, s, 1), []);
    assert_eq!(told(&mut world, s, 1), passed());
    comes_back(&mut world, s);
}

/// The hero has a skin instead of the letter then, and is brought back a little later.
#[test]
fn who_kills_the_ghost_in_berserk_passes_the_trial() {
    let (mut world, s, uid) = haunted(|r| r.dimension("body", |_, _| BODY_STATE_BERSERK));
    told(&mut world, s, 3);
    assert_eq!(bag(&world, uid), [(LETTER, 1)]);
    assert_eq!(wins(&mut world, s, uid), passed());
    assert_eq!(bag(&world, uid), [(SKIN, 1)]);
    assert_eq!(told(&mut world, s, 9), []);
    assert!(world.player(uid).is_some());
    comes_back(&mut world, s);
}

/// It keeps the letter, and the soldier sends it to the ghost again.
#[test]
fn who_kills_the_ghost_without_berserk_has_another_try() {
    let (mut world, s, uid) = haunted(|_| {});
    told(&mut world, s, 3);
    let failed = [notice("11"), limit(u32::MAX)];
    assert_eq!(wins(&mut world, s, uid), failed);
    assert_eq!(told(&mut world, s, 9), []);
    comes_back(&mut world, s);
    go(&mut world, s);
    let uid = arrive(&mut world, s);
    assert_eq!(told(&mut world, s, 3), [time_left(1)]);
    assert_eq!(bag(&world, uid), [(LETTER, 1)]);
}

/// It is not enough to live until the time is up, and who dies does not end it.
#[test]
fn a_ghost_goes_when_the_time_is_up() {
    let (mut world, s, uid) = haunted(|_| {});
    told(&mut world, s, 3);
    world.player_mut(uid).unwrap().dead = true;
    let heard = told(&mut world, s, 59);
    assert_eq!(heard, [notice("10"), time_left(0), limit(u32::MAX)]);
    assert_eq!(bag(&world, uid), [(LETTER, 1)]);
    comes_back(&mut world, s);
}

/// The way to the ghost is open in a job suit, but not with a transport.
#[test]
fn a_hero_goes_to_the_ghost_in_a_job_suit() {
    let ready = || {
        let mut refdata = with_world(given_ghost());
        add_transport(&mut refdata, "99");
        candidate(refdata)
    };
    let (mut world, s, uid) = ready();
    transport_is_out(&mut world, (s, uid), Vec::new());
    let stays = [(0xB04B, vec![1]), notice("09")];
    assert_eq!(go(&mut world, s), stays);

    let (mut world, s, uid) = ready();
    let worn = &mut world.player_mut(uid).unwrap().character.equipment;
    worn.push(Item::one(SUIT_SLOT, SUITS[0]));
    go(&mut world, s);
    let uid = arrive(&mut world, s);
    let at = world.player(uid).unwrap().character.position;
    assert_eq!(at.layer, Layer::copy(36, 1));
}

#[test]
fn a_trial_needs_its_world() {
    let (mut world, s, _) = hero_among(with_givers(given_trial()), 5);
    assert_eq!(talk(&mut world, s), [nothing()]);
}
