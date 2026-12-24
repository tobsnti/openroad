//! Logging out in-process: 0x7005 counts down five of the character's beats,
//! then 0x300A and the session closes; 0x7006 stops it.

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::ingame::{LogoutRequest, LOGOUT_MODE_EXIT, LOGOUT_MODE_RESTART};
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest};
use packets::Packet;

use crate::refdata::RefData;
use crate::store::{login, Character, MemoryStore, Position, Store};
use crate::world::{Event, Phase, Reason, SessionId, World};

/// Hero, in the game from step 7: its beats fall on steps 37, 67, 97 and so
/// on. What its client was sent so far is dropped.
fn entered() -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    let mut model = vec![String::from("0"); 60];
    (model[1], model[9], model[10], model[11]) =
        ("1907".into(), "1".into(), "1".into(), "0".into());
    (model[46], model[47]) = ("16".into(), "50".into());
    refdata.add_characters(&model.join("\t"));
    let hero = Character {
        id: 0,
        name: "Hero".to_owned(),
        ref_id: 1907,
        scale: 0x22,
        level: 10,
        max_level: 10,
        exp: 0,
        skill_exp: 0,
        gold: 0,
        skill_points: 0,
        strength: 20,
        intellect: 20,
        stat_points: 0,
        hp: 239,
        mp: 239,
        inventory_size: 109,
        masteries: Vec::new(),
        skills: Vec::new(),
        position: Position {
            region: 25000,
            x: 976.0,
            y: -6.0,
            z: 1834.0,
            heading: 0,
        },
        return_point: 2095,
        returned_from: None,
        died_at: None,
        equipment: Vec::new(),
        avatar: Vec::new(),
        bag: Vec::new(),
    };
    let mut store = MemoryStore::default();
    store.add_account("a", "a", vec![hero]);
    let store = Arc::new(store);
    let mut world = World::seeded(store.clone(), refdata, 19);
    for _ in 0..7 {
        world.step();
    }
    let account = login(store.as_ref(), "a", "a").unwrap();
    let characters = store.characters(account);
    let token = world
        .admit(account, "a", characters, store.storage(account))
        .unwrap();
    let s = world.connect();
    let login = AgentLoginRequest {
        token,
        username: "a".to_owned(),
        password: String::new(),
        content_id: 22,
        mac_address: [0; 6],
    };
    send(&mut world, s, Packet::AgentLoginRequest(login));
    world.receive(s, 0x7007, Bytes::from_static(&[0x02]));
    let join = CharacterJoinRequest {
        character_name: "Hero".to_owned(),
    };
    send(&mut world, s, Packet::CharacterJoinRequest(join));
    world.receive(s, 0x3012, Bytes::new());
    world.take_frames(s);
    world.take_events();
    let Some(Phase::Game { uid, .. }) = world.phase(s) else {
        panic!("Hero is in the game");
    };
    (world, s, uid)
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

fn log_out(world: &mut World, session: SessionId, mode: u8) {
    let request = LogoutRequest { mode };
    send(world, session, Packet::LogoutRequest(request));
}

fn frames(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let frames = world.take_frames(session).into_iter();
    frames.map(|f| (f.opcode, f.body.to_vec())).collect()
}

fn steps(world: &mut World, n: u32) {
    for _ in 0..n {
        world.step();
    }
}

/// Asked at step 17, 10 steps into a second, the countdown ends on the fifth
/// beat after, at step 157: 140 steps, 4.67 s, as the vSRO server's 4.04 to
/// 5.15 s. Then the empty 0x300A, once, and the session is closed.
#[test]
fn a_logout_ends_on_the_fifth_beat_with_0x300a_and_a_closed_session() {
    let (mut world, s, _) = entered();
    steps(&mut world, 10);
    log_out(&mut world, s, LOGOUT_MODE_EXIT);
    assert_eq!(frames(&mut world, s), [(0xB005, vec![1, 5, 1])]);
    steps(&mut world, 139);
    assert!(frames(&mut world, s).is_empty());
    assert!(matches!(world.phase(s), Some(Phase::Game { .. })));
    world.step();
    assert_eq!(frames(&mut world, s), [(0x300A, vec![])]);
    assert_eq!(world.phase(s), Some(Phase::Closed));
    assert_eq!(world.take_events(), [Event::Closed(s)]);
    steps(&mut world, 60);
    assert!(frames(&mut world, s).is_empty());
}

/// The answer echoes the mode, here the restart. 0x7006 stops the countdown
/// with `01`; a second finds none, `02 00 00`.
#[test]
fn a_cancel_stops_the_countdown() {
    let (mut world, s, _) = entered();
    log_out(&mut world, s, LOGOUT_MODE_RESTART);
    assert_eq!(frames(&mut world, s), [(0xB005, vec![1, 5, 2])]);
    steps(&mut world, 40);
    world.receive(s, 0x7006, Bytes::new());
    assert_eq!(frames(&mut world, s), [(0xB006, vec![1])]);
    steps(&mut world, 300);
    assert!(frames(&mut world, s).is_empty());
    assert!(matches!(world.phase(s), Some(Phase::Game { .. })));
    world.receive(s, 0x7006, Bytes::new());
    assert_eq!(frames(&mut world, s), [(0xB006, vec![2, 0, 0])]);
}

/// A second request while the countdown runs is not acted on: no answer,
/// and the countdown keeps the first request's end, step 157.
#[test]
fn a_second_request_leaves_the_countdown_alone() {
    let (mut world, s, _) = entered();
    log_out(&mut world, s, LOGOUT_MODE_EXIT);
    frames(&mut world, s);
    steps(&mut world, 40);
    log_out(&mut world, s, LOGOUT_MODE_EXIT);
    assert!(frames(&mut world, s).is_empty());
    let ignored = Event::Rejected {
        session: s,
        opcode: 0x7005,
        len: 1,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [ignored]);
    steps(&mut world, 110);
    assert_eq!(frames(&mut world, s), [(0x300A, vec![])]);
}

/// A teleport ends the countdown: it does not close the session while the
/// client loads, nor after.
#[test]
fn a_teleport_ends_the_countdown() {
    let (mut world, s, uid) = entered();
    log_out(&mut world, s, LOGOUT_MODE_EXIT);
    let here = world.player(uid).unwrap().character.position;
    assert!(crate::features::npc::api::start_teleport(
        &mut world, uid, here
    ));
    steps(&mut world, 200);
    assert!(matches!(world.phase(s), Some(Phase::Teleporting { .. })));
    world.receive(s, 0x34B6, Bytes::new());
    world.receive(s, 0x3012, Bytes::new());
    steps(&mut world, 200);
    assert!(matches!(world.phase(s), Some(Phase::Game { .. })));
}

/// The dead log out as the living do.
#[test]
fn a_dead_character_logs_out() {
    let (mut world, s, uid) = entered();
    assert!(crate::death::kill(&mut world, uid));
    frames(&mut world, s);
    log_out(&mut world, s, LOGOUT_MODE_EXIT);
    assert_eq!(frames(&mut world, s), [(0xB005, vec![1, 5, 1])]);
    steps(&mut world, 150);
    assert_eq!(frames(&mut world, s), [(0x300A, vec![])]);
    assert_eq!(world.phase(s), Some(Phase::Closed));
}
