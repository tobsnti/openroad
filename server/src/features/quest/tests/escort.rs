//! Somebody goes with the hero through a trial, into which another one leads.

use packets::agent::prelude::ChatUpdate;
use packets::agent::scene::QuestScene;

use super::trial::{go, with_world};
use super::*;
use crate::features::quest::journal;
use crate::features::testing::arrive;
use crate::gameworld::GameWorld;
use crate::layer::Layer;
use crate::quests::tests::{given_escort, given_escort_out};
use crate::store::Position;

/// Who goes with the hero, and who attacks them.
const FRIEND: u32 = 14903;
const WEASEL: u32 = 1937;

/// The quest of the merchant, which the hero has then.
const WAY: u32 = 48;

/// The server with the world of the second trial, too.
pub(super) fn with_worlds(quests: RefData) -> RefData {
    let mut refdata = with_world(quests);
    let way = GameWorld {
        name: "INS_FRIEND".to_owned(),
        ..refdata.worlds[&36].clone()
    };
    refdata.worlds.insert(37, way);
    refdata
}

/// The hero has seen what the soldier showed it, and is in the second trial just now.
fn beyond(quests: RefData) -> (World, SessionId, u32) {
    let (mut world, s, _) = hero_among(with_worlds(quests), 5);
    take(&mut world, s);
    go(&mut world, s);
    arrive(&mut world, s);
    steps(&mut world, 2 * STEPS_PER_SECOND);
    let uid = arrive(&mut world, s);
    frames(&mut world, s);
    (world, s, uid)
}

/// The same when its friend has come.
fn on_the_way(quests: RefData) -> (World, SessionId, u32) {
    let (mut world, s, uid) = beyond(quests);
    steps(&mut world, 2 * STEPS_PER_SECOND);
    frames(&mut world, s);
    (world, s, uid)
}

/// The unique id of the friend of the hero `uid`.
fn friend(world: &World, uid: u32) -> Option<u32> {
    let mut its = world.companions_of(uid);
    its.find(|(_, its)| its.ref_id == FRIEND)
        .map(|(uid, _)| uid)
}

/// The quests of the hero `uid` that go on.
fn quests(world: &World, uid: u32) -> Vec<u32> {
    let open = journal::open(world, uid);
    open.map(|(quest, _)| quest.id).collect()
}

/// The place `x` and `z` where the hero `uid` is.
fn beside(world: &World, uid: u32, x: f32, z: f32) -> Position {
    let layer = world.player(uid).unwrap().character.position.layer;
    Position {
        layer,
        ..Position::at(25000, x, 0.0, z)
    }
}

fn key(number: &str) -> String {
    format!("SN_TALK_QNO_CH_SPECIAL_1_{number}")
}

/// The client shows the text `number` of the merchant's quest.
fn reads(number: &str) -> (u16, Vec<u8>) {
    let text = key(number);
    wire(QuestNotice { text })
}

/// So many `minutes` are left for that quest.
fn left(minutes: u32) -> (u16, Vec<u8>) {
    let packed = minutes << 20;
    let blocks = ActiveQuest {
        time_remain: Some(ServerTime { packed }),
        ..Default::default()
    };
    change(WAY, 0x04, blocks)
}

/// What the friend `uid` says in the next `seconds`, and the client of `session` shows.
fn said(world: &mut World, session: SessionId, seconds: u64) -> Vec<(u16, Vec<u8>)> {
    steps(world, seconds * STEPS_PER_SECOND);
    let mut said = frames(world, session);
    said.retain(|(opcode, _)| *opcode == 0x3026);
    said
}

fn says(uid: u32, number: &str) -> (u16, Vec<u8>) {
    wire(ChatUpdate::Npc {
        sender_id: uid,
        message: key(number),
    })
}

/// The hero is paid for the first, and has taken the second.
#[test]
fn a_trial_leads_into_the_next() {
    let (world, _, uid) = beyond(given_escort());
    assert_eq!(quests(&world, uid), [WAY]);
    let first = journal::times(&world, uid, "QNO_CH_SOLDIER_EA1_1");
    assert_eq!(first, Some(1));
    let at = world.player(uid).unwrap().character.position;
    assert_eq!(at.layer, Layer::copy(37, 1));
}

#[test]
fn an_npc_does_not_offer_what_begins_in_a_trial() {
    let (mut world, s, _) = hero_among(with_worlds(given_escort()), 13);
    assert_eq!(talk_to(&mut world, s, MERCHANT), [nothing()]);
}

/// The hero is paid there, and brought back.
#[test]
fn a_friend_brings_the_hero_to_the_end() {
    let (mut world, s, uid) = beyond(given_escort());
    steps(&mut world, 2 * STEPS_PER_SECOND);
    let its = friend(&world, uid).unwrap();
    let mut heard = frames(&mut world, s);
    heard.retain(|(opcode, _)| [0x3026, 0x30D5, 0x30EC].contains(opcode));
    assert_eq!(heard, [says(its, "10"), reads("11"), left(12)]);

    let end = beside(&world, uid, 900.0, 1030.0);
    world.player_mut(uid).unwrap().character.position = end;
    world.companion_mut(its).unwrap().position = end;
    assert_eq!(said(&mut world, s, 6), [says(its, "14"), says(its, "15")]);
    assert_eq!(quests(&world, uid), [WAY]);
    steps(&mut world, 12 * STEPS_PER_SECOND);
    let uid = arrive(&mut world, s);
    assert!(quests(&world, uid).is_empty());
    let paid = journal::times(&world, uid, "QNO_CH_SPECIAL_1");
    assert_eq!(paid, Some(1));
    assert_eq!(friend(&world, uid), None);
    let at = world.player(uid).unwrap().character.position;
    assert_eq!(at, character("", 350.0, 1419.0).position);
}

/// It sees something where it goes to, and the merchant pays.
#[test]
fn a_hero_comes_out_beside_who_pays() {
    let (mut world, s, uid) = on_the_way(given_escort_out());
    let end = beside(&world, uid, 900.0, 1030.0);
    world.player_mut(uid).unwrap().character.position = end;
    steps(&mut world, STEPS_PER_SECOND);
    let scene = QuestScene {
        name: "ROC".to_owned(),
        seconds: 3,
    };
    assert!(frames(&mut world, s).contains(&wire(Packet::QuestScene(scene))));
    steps(&mut world, 3 * STEPS_PER_SECOND);
    let uid = arrive(&mut world, s);
    let at = world.player(uid).unwrap().character.position;
    assert_eq!(at, Position::at(25000, 500.0, 0.0, 1400.0));
    assert_eq!(journal::state(&world, uid, WAY), Some(journal::DONE));
}

/// The soldier shows the hero the same once more then.
#[test]
fn who_loses_the_friend_starts_with_the_first_again() {
    let (mut world, s, uid) = on_the_way(given_escort());
    let its = friend(&world, uid).unwrap();
    world.companion_mut(its).unwrap().hp = 0;
    steps(&mut world, 18 * STEPS_PER_SECOND);
    frames(&mut world, s);
    let uid = arrive(&mut world, s);
    assert!(frames(&mut world, s).contains(&reads("09")));
    assert!(quests(&world, uid).is_empty());
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [offer()]);
}

/// Two weasels come every minute, and the time runs out.
#[test]
fn the_way_takes_no_longer_than_its_time() {
    let (mut world, s, _) = on_the_way(given_escort());
    assert_eq!(told(&mut world, s, 2 * 60), [reads("12"), left(10)]);
    let weasels = world.monsters().filter(|(_, m)| m.ref_id == WEASEL);
    assert_eq!(weasels.count(), 4);
    assert_eq!(told(&mut world, s, 5 * 60), [reads("13"), left(5)]);
    steps(&mut world, (5 * 60 + 2) * STEPS_PER_SECOND);
    let uid = arrive(&mut world, s);
    assert!(quests(&world, uid).is_empty());
}

/// The quest is only there.
#[test]
fn who_leaves_the_trial_gives_it_up() {
    let (mut world, s, _) = on_the_way(given_escort());
    world.disconnect(s);
    let (s, uid) = enter(&mut world, "Hero");
    assert!(quests(&world, uid).is_empty());
    frames(&mut world, s);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [offer()]);
}
