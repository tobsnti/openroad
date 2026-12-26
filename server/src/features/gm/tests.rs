//! The commands in-process: who may give which, and what each does.

mod body;
mod monsters;

use bytes::Bytes;
use packets::agent::ingame::{gm_error, GmCommand, GmPlace, GmReport, GmResponse};

use super::level::{least, set, Levels};
use crate::features::combat::api::kill;
use crate::features::testing::{
    arrive, character, choosing, frames, loading, on_store, opcodes, own_record, send, shard,
    REGION,
};
use crate::refdata::RefData;
use crate::world::{Phase, SessionId, World};

/// Jangan's gate (`teleportdata.txt:1`): everybody's return point, at (969, 1369)
/// of [`REGION`].
const GATE: &str = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n";

/// The dungeon in which `GATE_DUNGEON_DH_OUT` lies, at (1011, -862)
/// (`teleportdata.txt:10`).
const DUNGEON: u16 = 0x8001;

fn refdata() -> RefData {
    let mut refdata = RefData::default();
    refdata.add_teleports([GATE, "", ""]).unwrap();
    refdata.regions.extend([REGION, DUNGEON]);
    refdata
}

/// Op, whose account has `level`, and Hero; their sessions and uids.
fn two(level: u8) -> (World, [(SessionId, u32); 2]) {
    let hero = character("Hero", 1000.0, 1450.0);
    let cast = vec![character("Op", 969.0, 1419.0), hero];
    let (mut world, cast) = shard(refdata(), |_| {}, cast);
    raise(&mut world, cast[0].1, level);
    (world, [cast[0], cast[1]])
}

fn raise(world: &mut World, uid: u32, level: u8) {
    world.act(|world| assert!(set(world, uid, level)));
}

/// How `command` of `session` went: what it reports, or why it failed.
fn told(world: &mut World, session: SessionId, command: GmCommand) -> Result<GmReport, u16> {
    let code = command.code();
    send(world, session, command);
    let mut seen = frames(world, session).into_iter();
    let (_, body) = seen.find(|f| f.0 == 0xB010).expect("an answer");
    let answer = GmResponse::try_from(Bytes::from(body)).unwrap();
    if !answer.is_success() {
        return Err(answer.gm_command_id);
    }
    assert_eq!(answer.gm_command_id, code);
    Ok(answer.report)
}

/// The command `code` with fields that name nobody and nothing.
fn vain(code: u16) -> GmCommand {
    let name = || "Nobody".to_owned();
    match code {
        1 => GmCommand::FindUser { name: name() },
        2 => GmCommand::GoTown,
        3 => GmCommand::ToTown { name: name() },
        4 => GmCommand::WorldStatus,
        5 => GmCommand::Stat { name: name() },
        6 => GmCommand::LoadMonster {
            ref_id: 1,
            count: 1,
            rarity: 0,
        },
        7 => GmCommand::MakeItem {
            ref_id: 1,
            value: 1,
        },
        8 => GmCommand::MoveToUser { name: name() },
        12 => GmCommand::Zoe {
            ref_id: 1,
            count: 1,
        },
        13 => GmCommand::Ban { name: name() },
        14 => GmCommand::Invisible,
        15 => GmCommand::Invincible,
        16 => GmCommand::PosTo {
            to: at(0, 0.0, 0.0),
        },
        17 => GmCommand::RecallUser {
            name: name(),
            to: None,
        },
        20 => GmCommand::MobKill {
            unique_id: 1,
            silent: 0,
        },
        command => GmCommand::Other {
            command,
            args: Bytes::new(),
        },
    }
}

fn at(region: u16, x: f32, z: f32) -> GmPlace {
    GmPlace {
        region,
        x,
        y: 0.0,
        z,
        world: 1,
    }
}

fn place(world: &World, uid: u32) -> (u16, f32, f32) {
    let at = world.player(uid).unwrap().character.position;
    (at.region, at.x, at.z)
}

/// The levels are those of the original's table [F OpenVSRO, e404152d5]. A
/// player's account may give no command at all.
#[test]
fn each_command_wants_its_level() {
    let (mut world, [(op, _), (hero, _)]) = two(6);
    let table: [(u8, &[u16]); 4] = [
        (1, &[2, 8, 14, 15, 16, 19, 38, 48, 50, 55]),
        (
            2,
            &[1, 3, 4, 5, 6, 9, 10, 13, 17, 18, 20, 21, 22, 25, 26, 42, 43],
        ),
        (3, &[11]),
        (5, &[7, 12, 27, 28, 29, 30, 31, 32, 33]),
    ];
    for code in 0..=60 {
        let wanted = table.iter().find(|(_, codes)| codes.contains(&code));
        assert_eq!(least(code), wanted.map(|(level, _)| *level), "{code}");
        let refused = Err(gm_error::NOT_ALLOWED);
        assert_eq!(told(&mut world, hero, vain(code)), refused, "{code}");
        let Some((level, _)) = wanted else {
            assert_eq!(told(&mut world, op, vain(code)), refused, "{code}");
            continue;
        };
        let uid = world.uid(op).unwrap();
        raise(&mut world, uid, level - 1);
        assert_eq!(told(&mut world, op, vain(code)), refused, "{code}");
        raise(&mut world, uid, *level);
        assert_ne!(told(&mut world, op, vain(code)), refused, "{code}");
        if world.uid(op).is_err() {
            arrive(&mut world, op);
        }
        let uid = world.uid(op).unwrap();
        raise(&mut world, uid, 6);
    }
}

/// The vSRO server answered 11 so (`admin6`, 2026-08-20 16:45:33)
/// [V capture, peer vSRO].
#[test]
fn a_command_that_nobody_carries_out_is_none() {
    let (mut world, [(op, _), _]) = two(6);
    send(&mut world, op, vain(11));
    assert_eq!(frames(&mut world, op), [(0xB010, vec![2, 5, 0])]);
}

/// The record (0x3013) tells a client whether its account is a game master's.
#[test]
fn the_level_outlives_the_server() {
    let restarted = |mut world: World| on_store(world.take_store(), refdata(), |_| {});
    let marked = |world: &mut World, name: &str| {
        let session = loading(world, name);
        let sent = frames(world, session);
        own_record(world, &sent).extras.unwrap().gm
    };
    let (mut world, [_, (_, hero)]) = two(2);
    world.act(|world| {
        assert!(!set(world, hero, 7));
        assert!(!set(world, 0, 1));
    });
    let mut world = restarted(world);
    assert!(marked(&mut world, "Op"));
    assert!(!marked(&mut world, "Hero"));

    let (mut world, [(_, op), _]) = two(2);
    raise(&mut world, op, 0);
    let world = restarted(world);
    assert_eq!(world.state::<Levels>().0.iter().count(), 0);
}

/// The answer comes before the teleport: its client drops what comes in it.
#[test]
fn a_game_master_goes_home() {
    let (mut world, [(op, _), _]) = two(1);
    send(&mut world, op, GmCommand::GoTown);
    let seen = frames(&mut world, op);
    assert_eq!(seen[0], (0xB010, vec![1, 2, 0]));
    assert_eq!(opcodes(&seen).last(), Some(&0x34B5));
    let op = arrive(&mut world, op);
    assert_eq!(place(&world, op), (REGION, 969.0, 1369.0));
}

/// Whoever is sent home or fetched is not asked, not even whether it is dead.
#[test]
fn a_game_master_moves_others() {
    let name = || "hero".to_owned();
    let (mut world, [(op, op_uid), (hero, uid)]) = two(2);
    kill(&mut world, uid);
    let home = GmCommand::ToTown { name: name() };
    assert_eq!(told(&mut world, op, home), Ok(GmReport::default()));
    let uid = arrive(&mut world, hero);
    assert_eq!(place(&world, uid), (REGION, 969.0, 1369.0));

    let mut fetch = |to: Option<GmPlace>| {
        let fetch = GmCommand::RecallUser { name: name(), to };
        let answer = told(&mut world, op, fetch);
        if answer.is_ok() {
            arrive(&mut world, hero);
        }
        let uid = world.uid(hero).unwrap();
        (answer, place(&world, uid))
    };
    let went = Ok(GmReport::default());
    let to_op = (went.clone(), (REGION, 969.0, 1419.0));
    assert_eq!(fetch(None), to_op);
    let elsewhere = (went, (REGION, 100.0, 200.0));
    assert_eq!(fetch(Some(at(REGION, 100.0, 200.0))), elsewhere);
    let nowhere = (Err(gm_error::PLACE), elsewhere.1);
    assert_eq!(fetch(Some(at(REGION + 1, 1.0, 1.0))), nowhere);
    assert_eq!(world.uid(op), Ok(op_uid));
}

#[test]
fn a_game_master_goes_to_a_character_or_a_place() {
    let (mut world, [(op, _), _]) = two(1);
    let mut go = |command: GmCommand| {
        let answer = told(&mut world, op, command);
        if answer.is_ok() {
            arrive(&mut world, op);
        }
        let uid = world.uid(op).unwrap();
        answer.map(|_| place(&world, uid))
    };
    let name = "Hero".to_owned();
    let beside = go(GmCommand::MoveToUser { name });
    assert_eq!(beside, Ok((REGION, 1000.0, 1450.0)));
    let to = at(REGION, 100.0, 200.0);
    let there = go(GmCommand::PosTo { to });
    assert_eq!(there, Ok((REGION, 100.0, 200.0)));
    let below = at(DUNGEON, 1011.0, -862.0);
    let below = go(GmCommand::PosTo { to: below });
    assert_eq!(below, Ok((DUNGEON, 1011.0, -862.0)));
    for to in [
        at(0, 100.0, 200.0),
        at(REGION + 1, 100.0, 200.0),
        at(REGION, 1920.0, 200.0),
        at(REGION, f32::NAN, 200.0),
        GmPlace { world: 2, ..to },
    ] {
        assert_eq!(go(GmCommand::PosTo { to }), Err(gm_error::PLACE), "{to:?}");
    }
}

#[test]
fn a_game_master_is_told_of_the_others() {
    let (mut world, [(op, _), (_, hero)]) = two(2);
    world.player_mut(hero).unwrap().character.hp = 100;
    let name = || "HERO".to_owned();
    let line = |line: &str| Ok(GmReport::Line(line.into()));
    let found = told(&mut world, op, GmCommand::FindUser { name: name() });
    assert_eq!(found, line("Hero: region 25000, 1000.00 0.00 1450.00"));
    let values = told(&mut world, op, GmCommand::Stat { name: name() });
    assert_eq!(
        values,
        line("Hero: level 10, STR 20, INT 20, HP 100/239, MP 239/239")
    );
    let counts = GmReport::Counts {
        characters: 2,
        others: 0,
        items: 0,
    };
    assert_eq!(told(&mut world, op, GmCommand::WorldStatus), Ok(counts));
    for command in [1, 3, 5, 8, 13, 17] {
        let nobody = told(&mut world, op, vain(command));
        assert_eq!(nobody, Err(gm_error::NOBODY), "{command}");
    }
}

/// The account may come back at once.
#[test]
fn a_game_master_ends_a_connection() {
    let (mut world, [(op, _), (hero, _)]) = two(2);
    let name = "Hero".to_owned();
    let ended = told(&mut world, op, GmCommand::Ban { name });
    assert_eq!(ended, Ok(GmReport::default()));
    assert_eq!(world.phase(hero), Some(Phase::Closed));
    world.disconnect(hero);
    choosing(&mut world, "Hero");
}
