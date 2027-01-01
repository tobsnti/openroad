//! Login and lobby in-process: the gateway's ticket, the agent's answers.

use bytes::Bytes;
use packets::global::{KeepAlive, ModuleIdentification};

use crate::features::testing::{
    character, choosing, empty_shard, frames, join, listed, log_in, opcodes, send, ticket,
};
use crate::refdata::RefData;
use crate::world::{Event, Phase, Reason, World, LOGIN_STEPS};

/// A world nobody is in yet; Hero has an account of its name.
fn shard() -> World {
    let hero = character("Hero", 969.0, 1419.0);
    empty_shard(RefData::default(), |_| {}, vec![hero])
}

/// [`shard`] and the ticket the gateway would give Hero's client.
fn admitted() -> (World, u32) {
    let mut world = shard();
    let ticket = ticket(&mut world, "Hero");
    (world, ticket)
}

#[test]
fn the_agent_names_itself() {
    let mut world = shard();
    let s = world.connect();
    send(&mut world, s, ModuleIdentification::client());
    let named = (0x2001, b"\x0b\x00AgentServer\x00".to_vec());
    assert_eq!(frames(&mut world, s), [named]);
}

#[test]
fn a_client_with_a_ticket_logs_in_and_lists_its_characters() {
    let mut world = shard();
    let s = choosing(&mut world, "Hero");
    let seen = frames(&mut world, s);
    assert_eq!(opcodes(&seen), [0xA103, 0xB007]);
    assert_eq!(seen[0].1, [0x01]);
    let listed = listed(&seen);
    let listed: Vec<_> = listed.iter().map(|c| (c.name.as_str(), c.level)).collect();
    assert_eq!(listed, [("Hero", 10)]);
    assert_eq!(world.take_events(), []);
}

#[test]
fn a_ticket_is_good_for_one_login() {
    let (mut world, ticket) = admitted();
    log_in(&mut world, ticket, "Hero");
    let second = log_in(&mut world, ticket, "Hero");
    assert_eq!(frames(&mut world, second), [(0xA103, vec![0x02, 0x01])]);
    assert_eq!(world.take_events(), [Event::Closed(second)]);
    assert_eq!(world.phase(second), Some(Phase::Closed));
}

/// A client that comes too late is refused like one without a ticket.
#[test]
fn a_ticket_runs_out() {
    let answer_after = |steps: u64| {
        let (mut world, ticket) = admitted();
        (0..steps).for_each(|_| world.step());
        let s = log_in(&mut world, ticket, "Hero");
        frames(&mut world, s)
    };
    assert_eq!(answer_after(LOGIN_STEPS - 1), [(0xA103, vec![0x01])]);
    assert_eq!(answer_after(LOGIN_STEPS), [(0xA103, vec![0x02, 0x01])]);
}

#[test]
fn a_ticket_is_bound_to_the_name_it_was_issued_for() {
    let (mut world, ticket) = admitted();
    let s = log_in(&mut world, ticket, "someone");
    assert_eq!(frames(&mut world, s), [(0xA103, vec![0x02, 0x01])]);
    assert_eq!(world.phase(s), Some(Phase::Closed));
}

#[test]
fn the_lobby_answers_only_after_login() {
    let mut world = shard();
    let s = world.connect();
    world.receive(s, 0x7007, Bytes::from_static(&[0x02]));
    assert_eq!(frames(&mut world, s), []);
    let rejected = Event::Rejected {
        session: s,
        opcode: 0x7007,
        len: 1,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [rejected]);
}

/// Every phase takes a heartbeat and stays silent: before the login, in the
/// lobby and in the game. Nothing is answered, and nothing is reported as
/// rejected.
#[test]
fn a_heartbeat_is_taken_and_left_unanswered_in_every_phase() {
    let mut world = shard();
    let beat = |world: &mut World, s| {
        frames(world, s);
        world.take_events();
        send(world, s, KeepAlive);
        assert_eq!(frames(world, s), [], "{:?}", world.phase(s));
        assert_eq!(world.take_events(), []);
    };
    let s = world.connect();
    beat(&mut world, s);
    let s = choosing(&mut world, "Hero");
    beat(&mut world, s);
    join(&mut world, s, "Hero");
    world.receive(s, 0x3012, Bytes::new());
    assert!(matches!(world.phase(s), Some(Phase::Game { .. })));
    beat(&mut world, s);
}
