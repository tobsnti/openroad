//! Invisible and invincible, in-process: when a game master is, and what comes
//! of it.

use packets::agent::ingame::{
    gm_error, GetUpRequest, GmCommand, GmReport, HwanActionRequest, BODY_STATE_BERSERK,
};
use packets::Packet;

use super::{raise, refdata, told, two};
use crate::features::combat::api::{kill, stands};
use crate::features::testing::fight::{lair, over, MANGNYANG};
use crate::features::testing::{
    arrive, character, frames, horse_row, of, record, send, shard, steps, teleport, HORSE,
};
use crate::mount::Mount;
use crate::refdata::RefData;
use crate::world::{SessionId, World};

/// What the client of `session` was told of the states of bodies and lives.
fn states(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let seen = frames(world, session).into_iter();
    seen.filter(|f| f.0 == 0x30BF).collect()
}

fn body(uid: u32, state: u8) -> (u16, Vec<u8>) {
    (0x30BF, of(uid, &[4, state]))
}

/// Who gets a level is invisible from the next world on, and who loses it is
/// like anybody at once.
#[test]
fn a_game_master_comes_invisible() {
    let (mut world, [(op, uid), (hero, other)]) = two(1);
    assert_eq!(world.body_state(uid), 0);
    let uid = teleport(&mut world, op, 969.0, 1419.0);
    assert_eq!(states(&mut world, op), [body(uid, 4)]);
    let seen = record(&mut world, hero, uid).state.unwrap();
    assert_eq!(seen.body_state, 4);
    raise(&mut world, uid, 2);
    assert_eq!(states(&mut world, hero), []);
    raise(&mut world, uid, 0);
    assert_eq!(states(&mut world, hero), [body(uid, 0)]);

    let other = {
        assert_eq!(world.body_state(other), 0);
        teleport(&mut world, hero, 969.0, 1419.0)
    };
    assert_eq!(states(&mut world, hero), [body(other, 2)]);
    assert_eq!(world.body_state(other), 0);
}

/// The state comes ahead of the answer, as from the vSRO server (`admin6`,
/// 03:48:35 and 03:48:48) [V capture, peer vSRO].
#[test]
fn a_game_master_is_invisible_or_invincible() {
    let (mut world, [(op, uid), (hero, other)]) = two(1);
    let steps = [(14, 4), (15, 3), (15, 0), (15, 3), (14, 4), (14, 0)];
    for (code, state) in steps {
        let command = match code {
            14 => GmCommand::Invisible,
            _ => GmCommand::Invincible,
        };
        send(&mut world, op, command);
        let answer = (0xB010, vec![1, code, 0]);
        assert_eq!(frames(&mut world, op), [body(uid, state), answer]);
        assert_eq!(states(&mut world, hero), [body(uid, state)]);
        assert_eq!(stands(&world, other, uid).is_some(), state == 0);
    }

    let raging = |r: &mut crate::registrar::Registrar| {
        r.dimension("body", |_, _| BODY_STATE_BERSERK);
    };
    let cast = vec![character("Op", 969.0, 1419.0)];
    let (mut world, cast) = shard(RefData::default(), raging, cast);
    raise(&mut world, cast[0].1, 1);
    let refused = told(&mut world, cast[0].0, GmCommand::Invisible);
    assert_eq!(refused, Err(gm_error::BODY_STATE));
}

/// It is refused before the points are asked for.
#[test]
fn a_game_master_gets_into_no_berserk() {
    let (mut world, [(op, _), _]) = two(1);
    for command in [GmCommand::Invisible, GmCommand::Invincible] {
        assert_eq!(told(&mut world, op, command), Ok(GmReport::default()));
        send(&mut world, op, HwanActionRequest::berserk());
        assert_eq!(frames(&mut world, op), [(0xB0A7, vec![2, 3, 0])]);
    }
}

/// How many blows the client of `session` is told of in 120 steps.
fn blows(world: &mut World, session: SessionId) -> usize {
    let seen = over(world, session, 120).into_iter();
    let blow = |packet: &Packet| matches!(packet, Packet::ObjectActionUpdate(_));
    seen.filter(|(_, packet)| blow(packet)).count()
}

#[test]
fn a_monster_lets_go_of_a_game_master() {
    let cast = vec![character("Op", 969.0, 1419.0)];
    let (mut world, cast) = shard(lair(MANGNYANG, "0"), |_| {}, cast);
    let (op, uid) = cast[0];
    raise(&mut world, uid, 1);
    let mob = world.monsters().next().unwrap().0;
    world.act(|world| {
        world.monster_mut(mob).unwrap().hurt(uid, 1);
        world.hurt(uid, mob, 1);
    });
    assert_ne!(blows(&mut world, op), 0);
    send(&mut world, op, GmCommand::Invincible);
    assert_eq!(blows(&mut world, op), 0);
}

/// Not even one that attacks whomever it sees, until he is like anybody.
#[test]
fn no_monster_goes_for_a_game_master() {
    let mut refdata = lair(MANGNYANG, "0");
    let tactics = &mut refdata.nests[0].tactics;
    (tactics.aggressive, tactics.sight) = (true, 300.0);
    let cast = vec![character("Op", 969.0, 1419.0)];
    let (mut world, cast) = shard(refdata, |_| {}, cast);
    let (op, uid) = cast[0];
    raise(&mut world, uid, 1);
    for command in [GmCommand::Invisible, GmCommand::Invincible] {
        send(&mut world, op, command);
        assert_eq!(blows(&mut world, op), 0);
    }
    raise(&mut world, uid, 0);
    assert_ne!(blows(&mut world, op), 0);
}

/// Anybody else is untouchable for a while then, which would end it.
#[test]
fn a_game_master_rises_invisible() {
    let (mut world, [(op, uid), _]) = two(1);
    kill(&mut world, uid);
    send(&mut world, op, GetUpRequest { option: 1 });
    frames(&mut world, op);
    let uid = arrive(&mut world, op);
    let mut seen = states(&mut world, op);
    seen.sort();
    assert_eq!(seen, [(0x30BF, of(uid, &[0, 1])), body(uid, 4)]);
    steps(&mut world, 300);
    assert_eq!(states(&mut world, op), []);
}

#[test]
fn a_horse_is_as_invisible_as_its_rider() {
    let mut refdata = refdata();
    refdata.add_characters(&horse_row()).unwrap();
    let cast = vec![
        character("Op", 969.0, 1419.0),
        character("Hero", 979.0, 1419.0),
    ];
    let (mut world, cast) = shard(refdata, |_| {}, cast);
    let [(op, uid), (hero, _)] = [cast[0], cast[1]];
    raise(&mut world, uid, 1);
    let horse = world.next_uid();
    let mount = Mount {
        uid: horse,
        ref_id: HORSE,
        hp: 983,
    };
    world.set_mount(uid, Some(mount));
    send(&mut world, op, GmCommand::Invisible);
    let both = [body(uid, 4), body(horse, 4)];
    assert_eq!(states(&mut world, hero), both);
    teleport(&mut world, hero, 979.0, 1419.0);
    let seen = record(&mut world, hero, horse).state.unwrap();
    assert_eq!(seen.body_state, 4);
}
