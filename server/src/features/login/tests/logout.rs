//! Logging out in-process: 0x7005 counts down five of the character's beats,
//! then 0x300A and the session closes; 0x7006 stops it. Who loses its client stays as long.

use bytes::Bytes;
use packets::agent::ingame::{LogoutRequest, LOGOUT_MODE_EXIT, LOGOUT_MODE_RESTART};

use crate::features::combat::api::{engage, kill};
use crate::features::testing::scene::{itemdata, TRADE_GOOD};
use crate::features::testing::transport::{add_suits, add_transport, transport_is_out, SUITS};
use crate::features::testing::{character, empty_shard, enter, frames, send, shard, steps};
use crate::features::travel::api::start_teleport;
use crate::outfit::SUIT_SLOT;
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{Event, Phase, Reason, SessionId, World};

/// Hero, in the game from step 7: its beats fall on steps 37, 67, 97 and so
/// on. What its client was sent so far is dropped.
fn entered() -> (World, SessionId, u32) {
    let hero = character("Hero", 969.0, 1419.0);
    let mut world = empty_shard(RefData::default(), |_| {}, vec![hero]);
    steps(&mut world, 7);
    let (s, uid) = enter(&mut world, "Hero");
    frames(&mut world, s);
    world.take_events();
    (world, s, uid)
}

fn log_out(world: &mut World, session: SessionId, mode: u8) {
    send(world, session, LogoutRequest { mode });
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

/// Hero with its transport beside it, which carries `goods`.
fn trader(goods: Vec<Item>) -> (World, SessionId, u32) {
    let mut refdata = itemdata();
    add_transport(&mut refdata, "99");
    let hero = Character {
        equipment: vec![Item::one(SUIT_SLOT, SUITS[0])],
        ..character("Hero", 969.0, 1419.0)
    };
    let (mut world, who) = shard(refdata, |_| {}, vec![hero]);
    transport_is_out(&mut world, who[0], goods);
    (world, who[0].0, who[0].1)
}

#[test]
fn who_carries_trade_goods_waits_for_a_minute() {
    for (goods, seconds) in [(vec![], 5), (vec![Item::new(0, TRADE_GOOD, 30)], 60)] {
        let (mut world, session, _) = trader(goods);
        log_out(&mut world, session, LOGOUT_MODE_EXIT);
        let answer = (0xB005, vec![1, seconds, 1]);
        assert_eq!(frames(&mut world, session), [answer]);
        steps(&mut world, u64::from(seconds - 1) * STEPS_PER_SECOND);
        assert!(matches!(world.phase(session), Some(Phase::Game { .. })));
        steps(&mut world, STEPS_PER_SECOND);
        assert_eq!(world.phase(session), Some(Phase::Closed));
    }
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
        reason: Reason::Forbidden,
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
    assert!(start_teleport(&mut world, uid, here));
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
    assert!(kill(&mut world, uid));
    frames(&mut world, s);
    log_out(&mut world, s, LOGOUT_MODE_EXIT);
    assert_eq!(frames(&mut world, s), [(0xB005, vec![1, 5, 1])]);
    steps(&mut world, 150);
    assert_eq!(frames(&mut world, s), [(0x300A, vec![])]);
    assert_eq!(world.phase(s), Some(Phase::Closed));
}

/// Kiro looks on as Hero loses its client. Hero stands there for five beats, or for 20 if it
/// was in a fight in the suit of a job, and only then its account is free.
#[test]
fn who_loses_its_client_stands_there_until_its_time_is_up() {
    let suit = vec![Item::one(SUIT_SLOT, SUITS[0])];
    for (equipment, in_a_fight, seconds) in [
        (vec![], true, 5),
        (suit.clone(), false, 5),
        (suit, true, 20),
    ] {
        let mut refdata = RefData::default();
        add_suits(&mut refdata);
        let hero = Character {
            equipment,
            ..character("Hero", 969.0, 1419.0)
        };
        let kiro = character("Kiro", 970.0, 1419.0);
        let (mut world, who) = shard(refdata, |_| {}, vec![hero, kiro]);
        let [(session, uid), (kiro, _)] = [who[0], who[1]];
        let Some(Phase::Game { account, .. }) = world.phase(session) else {
            panic!("Hero is in the game");
        };
        if in_a_fight {
            world.act(|world| engage(world, uid));
        }
        world.hang_up(session);
        steps(&mut world, (seconds - 1) * STEPS_PER_SECOND);
        let gone = (0x3016, uid.to_le_bytes().to_vec());
        assert!(!frames(&mut world, kiro).contains(&gone), "{seconds}");
        assert!(world.connected(account), "{seconds}");
        steps(&mut world, STEPS_PER_SECOND);
        assert!(frames(&mut world, kiro).contains(&gone), "{seconds}");
        assert!(!world.connected(account), "{seconds}");
    }
}

#[test]
fn who_loses_its_client_with_trade_goods_stands_there_for_a_minute() {
    let (mut world, session, uid) = trader(vec![Item::new(0, TRADE_GOOD, 30)]);
    world.hang_up(session);
    steps(&mut world, 59 * STEPS_PER_SECOND);
    assert!(world.player(uid).is_some());
    steps(&mut world, STEPS_PER_SECOND);
    assert!(world.player(uid).is_none());
}

/// Without a client Hero can still be killed. It comes back with two fifths of its 239 HP.
#[test]
fn who_has_lost_its_client_can_die() {
    let (mut world, session, uid) = entered();
    world.hang_up(session);
    assert!(kill(&mut world, uid));
    steps(&mut world, 5 * STEPS_PER_SECOND);
    let (_, uid) = enter(&mut world, "Hero");
    assert_eq!(world.player(uid).unwrap().character.hp, 95);
}

/// Nobody loads another place for it, so a teleport ends its time in the game.
#[test]
fn who_has_lost_its_client_is_gone_with_a_teleport() {
    let (mut world, session, uid) = entered();
    world.hang_up(session);
    let here = world.player(uid).unwrap().character.position;
    assert!(start_teleport(&mut world, uid, here));
    world.step();
    assert!(world.player(uid).is_none());
}
