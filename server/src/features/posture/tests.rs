//! Sitting and the gait in-process: what the client asks for, and who sees it.

use packets::agent::entity_spawn::{parse_single_spawn, SpawnedEntity};
use packets::agent::ingame::{
    CharacterActionRequest, EmoteRequest, EntitySpeedUpdate, MovementAngleRequest,
};
use packets::agent::prelude::MovementRequest;

use crate::features::combat::api::strike;
use crate::features::testing::fight::{against, arena, attack, MANGNYANG};
use crate::features::testing::{
    character, frames, of, opcodes, send, shard, steps, teleport, wire, REGION,
};
use crate::refdata::{AttackSkill, RefData};
use crate::world::{Event, Reason, SessionId, World};

/// What a client asks for with 0x704F.
const STAND: u8 = 0;
const WALK: u8 = 2;
const RUN: u8 = 3;
const SIT_STAND: u8 = 4;

/// Hero, and Bystander who sees it; their sessions and uids.
fn two() -> (World, [(SessionId, u32); 2]) {
    let cast = ["Hero", "Bystander"].map(|name| character(name, 969.0, 1419.0));
    let (world, cast) = shard(RefData::default(), |_| {}, cast.to_vec());
    (world, [cast[0], cast[1]])
}

fn ask(world: &mut World, session: SessionId, action: u8) {
    send(world, session, CharacterActionRequest { action });
}

/// A walk to 150 units from where Hero stands.
fn walk() -> MovementRequest {
    MovementRequest::ToLocation {
        region: REGION,
        x: 1119,
        y: 0,
        z: 1419,
    }
}

fn x_of(world: &World, uid: u32) -> f32 {
    world.player(uid).unwrap().character.position.x
}

/// What whoever sees `uid` is told of it: `b7f002000104` for one that sat down
/// (`packet_dump/0x30bf.log`) [V capture, peer vSRO].
fn told(uid: u32, motion: u8) -> (u16, Vec<u8>) {
    (0x30BF, [&uid.to_le_bytes()[..], &[1, motion]].concat())
}

#[test]
fn it_sits_down_and_gets_up() {
    let (mut world, [(hero, uid), (bystander, _)]) = two();
    for (action, motion) in [(SIT_STAND, 4), (SIT_STAND, 0), (SIT_STAND, 4), (STAND, 0)] {
        ask(&mut world, hero, action);
        assert_eq!(frames(&mut world, hero), [told(uid, motion)]);
        assert_eq!(frames(&mut world, bystander), [told(uid, motion)]);
        steps(&mut world, 45);
    }
    ask(&mut world, hero, STAND);
    assert_eq!(frames(&mut world, hero), []);
}

/// The vSRO server did not answer a `02` 1.24 s after it sat down
/// (`packet_dump/c2s/0x704f.log`) [V capture, peer vSRO].
#[test]
fn nothing_else_begins_until_it_sits() {
    let (mut world, [(hero, uid), _]) = two();
    ask(&mut world, hero, SIT_STAND);
    steps(&mut world, 44);
    frames(&mut world, hero);
    for action in [STAND, WALK, RUN, SIT_STAND] {
        ask(&mut world, hero, action);
    }
    steps(&mut world, 1);
    for action in [WALK, RUN] {
        ask(&mut world, hero, action);
    }
    assert_eq!(frames(&mut world, hero), []);
    ask(&mut world, hero, SIT_STAND);
    assert_eq!(frames(&mut world, hero), [told(uid, 0)]);
}

#[test]
fn who_sits_goes_nowhere() {
    let (mut world, [(hero, _), _]) = two();
    let refused = |world: &mut World| {
        frames(world, hero);
        world.take_events();
        send(world, hero, walk());
        send(world, hero, MovementAngleRequest { angle: 1 });
        assert_eq!(frames(world, hero), []);
        let events = world.take_events();
        let forbidden = |event: &Event| matches!(event, Event::Rejected { reason, .. } if *reason == Reason::Forbidden);
        assert_eq!(events.iter().filter(|event| forbidden(event)).count(), 2);
        steps(world, 45);
    };
    ask(&mut world, hero, SIT_STAND);
    refused(&mut world); // it sits down
    refused(&mut world); // it sits
    ask(&mut world, hero, SIT_STAND);
    refused(&mut world); // it gets up
    send(&mut world, hero, walk());
    assert_eq!(opcodes(&frames(&mut world, hero)), [0xB021]);
}

#[test]
fn who_goes_stops_to_sit() {
    let (mut world, [(hero, uid), _]) = two();
    send(&mut world, hero, walk());
    steps(&mut world, 30);
    frames(&mut world, hero);
    ask(&mut world, hero, SIT_STAND);
    assert_eq!(opcodes(&frames(&mut world, hero)), [0xB023, 0x30BF]);
    let at = x_of(&world, uid);
    assert!(at > 1018.0 && at < 1020.0, "{at}");
    steps(&mut world, 30);
    assert_eq!(x_of(&world, uid), at);
}

/// While it sits, the filter refuses it.
#[test]
fn whoever_sees_it_sees_its_emotes() {
    let (mut world, [(hero, uid), (bystander, _)]) = two();
    send(&mut world, hero, EmoteRequest { emote: 6 });
    let shown = (0x3091, [&uid.to_le_bytes()[..], &[6]].concat());
    assert_eq!(frames(&mut world, hero), [shown.clone()]);
    assert_eq!(frames(&mut world, bystander), [shown]);

    ask(&mut world, hero, SIT_STAND);
    frames(&mut world, hero);
    send(&mut world, hero, EmoteRequest { emote: 6 });
    assert_eq!(frames(&mut world, hero), []);
}

/// On the way to a monster out of its reach, and during a swing.
#[test]
fn who_sits_down_gives_up_its_attack() {
    let far = "1933\t25000\t1169.0\t0.0\t1419.0\r\n";
    let ways = [
        (far, vec![0xB074, 0xB023, 0x30BF]),
        (MANGNYANG, vec![0xB074, 0x30BF]),
    ];
    for (place, told) in ways {
        let hero = character("Hero", 969.0, 1419.0);
        let (mut world, hero, uid, monster) = against(arena(place), hero);
        send(&mut world, hero, attack(monster));
        steps(&mut world, 10);
        frames(&mut world, hero);
        ask(&mut world, hero, SIT_STAND);
        assert_eq!(opcodes(&frames(&mut world, hero)), told);
        let at = x_of(&world, uid);
        steps(&mut world, 60);
        assert_eq!((x_of(&world, uid), frames(&mut world, hero)), (at, vec![]));
    }
}

/// A blow does it that deals no damage too. While it still sits down it stays
/// at that, and whoever sees it is only told that it is in a fight.
#[test]
fn a_blow_makes_it_get_up() {
    let hero = character("Hero", 969.0, 1419.0);
    let (mut world, hero, uid, monster) = against(arena(MANGNYANG), hero);
    let blow = |world: &mut World| {
        frames(world, hero);
        strike(world, monster, uid, AttackSkill::default());
        frames(world, hero)
    };
    ask(&mut world, hero, SIT_STAND);
    let fights = (0x30BF, of(uid, &[8, 1]));
    assert_eq!(blow(&mut world)[1..], [fights]);
    steps(&mut world, 45);
    assert_eq!(blow(&mut world)[1..], [told(uid, 0)]);
}

/// The model walks 16 units a second and runs 50.
#[test]
fn it_walks_or_runs_where_it_goes() {
    let (mut world, [(hero, uid), (bystander, _)]) = two();
    let speeds = wire(EntitySpeedUpdate {
        unique_id: uid,
        walk_speed: 16.0,
        run_speed: 50.0,
    });
    ask(&mut world, hero, WALK);
    let walks = [speeds.clone(), told(uid, WALK)];
    assert_eq!(frames(&mut world, hero), walks);
    assert_eq!(frames(&mut world, bystander), walks);
    send(&mut world, hero, walk());
    steps(&mut world, 30);
    assert!((x_of(&world, uid) - 985.0).abs() < 0.1);
    frames(&mut world, hero);
    ask(&mut world, hero, WALK);
    assert_eq!(frames(&mut world, hero), []);
    ask(&mut world, hero, RUN);
    assert_eq!(frames(&mut world, hero), [speeds, told(uid, RUN)]);
    steps(&mut world, 30);
    assert!((x_of(&world, uid) - 1035.0).abs() < 0.1);
}

/// The record (0x3015) of the one other character that `session` was shown.
fn shown(world: &mut World, session: SessionId) -> SpawnedEntity {
    let seen = frames(world, session).into_iter();
    let record = seen.filter(|f| f.0 == 0x3015).last().expect("Hero").1;
    let tables = world.refdata().spawn_tables();
    parse_single_spawn(&record, &tables).unwrap().0
}

/// The motion state and whether it runs, for one that comes while Hero is at
/// something. Who comes while it sits down sees it sit.
#[test]
fn who_comes_later_sees_it() {
    let (mut world, [(hero, _), (bystander, _)]) = two();
    let seen = |world: &mut World| {
        teleport(world, bystander, 979.0, 1419.0);
        let entity = shown(world, bystander);
        let runs = entity.movement.unwrap().move_type;
        (entity.state.unwrap().motion_state, runs)
    };
    assert_eq!(seen(&mut world), (0, 1));
    ask(&mut world, hero, SIT_STAND);
    assert_eq!(seen(&mut world), (4, 1));
    steps(&mut world, 45);
    assert_eq!(seen(&mut world), (4, 1));
    ask(&mut world, hero, SIT_STAND);
    assert_eq!(seen(&mut world), (0, 1));
    steps(&mut world, 45);
    send(&mut world, hero, walk());
    assert_eq!(seen(&mut world), (3, 1));
    ask(&mut world, hero, WALK);
    assert_eq!(seen(&mut world), (2, 0));
}

#[test]
fn it_comes_to_another_place_standing_and_running() {
    let (mut world, [(hero, _), (bystander, _)]) = two();
    ask(&mut world, hero, WALK);
    ask(&mut world, hero, SIT_STAND);
    teleport(&mut world, hero, 979.0, 1419.0);
    let entity = shown(&mut world, bystander);
    assert_eq!(entity.state.unwrap().motion_state, 0);
    assert_eq!(entity.movement.unwrap().move_type, 1);
}

#[test]
fn an_unknown_action_is_not_handled() {
    let (mut world, [(hero, _), _]) = two();
    ask(&mut world, hero, 12);
    assert_eq!(frames(&mut world, hero), []);
    let rejected = Event::Rejected {
        session: hero,
        opcode: 0x704F,
        len: 1,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [rejected]);
}
