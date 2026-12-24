//! A hurt Mangnyang in-process. It runs 22 units a second and strikes from 20:
//! its attacks reach 10 past its radius of 6 and a character's of 4.

use packets::agent::ingame::{
    ObjectActionRequest, MOTION_STATE_RUN, MOTION_STATE_WALK, STATE_KIND_MOTION,
};
use packets::agent::prelude::MovementRequest;
use packets::Packet;

use super::{distance, hero};
use crate::features::testing::fight::{armed, attack, lair, over};
use crate::features::testing::{frames, send, shard, REGION};
use crate::store::Character;
use crate::walk::in_world;
use crate::world::{SessionId, World};

/// The Mangnyang 10 units east of Hero.
const BESIDE: &str = "1933\t25000\t979.0\t0.0\t1419.0\r\n";

/// The characters of `cast`, armed, in the game beside a Mangnyang whose hits
/// land `casting` ms after its blows; its uid.
fn beside(cast: Vec<Character>, casting: &str) -> (World, Vec<(SessionId, u32)>, u32) {
    let cast = cast.into_iter().map(armed).collect();
    let (world, cast) = shard(lair(BESIDE, casting), |_| {}, cast);
    let mob = world.monsters().next().expect("it is placed").0;
    (world, cast, mob)
}

/// The character of `session` attacks `mob` until it has taken more than
/// `damage` off it, and then no more.
fn hurt(world: &mut World, (session, uid): (SessionId, u32), mob: u32, damage: u32) {
    send(world, session, attack(mob));
    let taken = |world: &World| {
        let by = &world.monster(mob).unwrap().hurt_by;
        by.iter()
            .find(|(by, _)| *by == uid)
            .map_or(0, |(_, sum)| *sum)
    };
    while taken(world) <= damage {
        world.step();
    }
    send(world, session, ObjectActionRequest::Cancel);
    frames(world, session);
}

/// The character of `session` walks to `x` of `region`, on the line where all
/// of them stand.
fn walk_to(world: &mut World, session: SessionId, region: u16, x: i32) {
    let to = MovementRequest::ToLocation {
        region,
        x,
        y: 0,
        z: 1419,
    };
    send(world, session, to);
}

/// Hero hits the Mangnyang and walks 300 units west. It runs after Hero, which
/// it tells once (0x30D0, 0x30BF), to four fifths of its reach from where Hero
/// stands.
#[test]
fn a_monster_runs_after_who_hurt_it() {
    let (mut world, cast, mob) = beside(vec![hero()], "0");
    let (s, hero) = cast[0];
    hurt(&mut world, cast[0], mob, 0);
    walk_to(&mut world, s, REGION, 669);
    let (mut gaits, mut way) = (Vec::new(), Vec::new());
    for (step, packet) in over(&mut world, s, 600) {
        match packet {
            Packet::EntitySpeedUpdate(speeds) => {
                gaits.push((step, speeds.unique_id, speeds.run_speed as u8));
            }
            Packet::EntityStateUpdate(state) if state.kind == STATE_KIND_MOTION => {
                gaits.push((step, state.unique_id, state.value));
            }
            Packet::MovementResponse(to) if to.unique_id == mob => way.push((step, to.x)),
            _ => {}
        }
    }
    let ran = way[0].0;
    assert_eq!(gaits, [(ran, mob, 22), (ran, mob, MOTION_STATE_RUN)]);
    assert_eq!(way.last().unwrap().1, 669 + 16);
    let here = in_world(world.monster(mob).unwrap().position);
    let there = in_world(world.player(hero).unwrap().character.position);
    assert!((distance(here, there) - 16.0).abs() < 0.1, "{here:?}");
}

/// Hero walks 1,500 units away, 50 a second. After 17 s, when the Mangnyang has
/// run 375, the gap is 500 units: it stops (0xB023) and lets go. It stands for
/// 2 to 6 s and walks again, which it tells.
#[test]
fn a_monster_lets_go_of_who_gets_too_far() {
    let (mut world, cast, mob) = beside(vec![hero()], "0");
    let s = cast[0].0;
    hurt(&mut world, cast[0], mob, 0);
    walk_to(&mut world, s, REGION - 1, 1389);
    let mut stopped = None;
    for (step, packet) in over(&mut world, s, 30 * 60) {
        match packet {
            Packet::MovementPositionUpdate(at) if at.unique_id == mob => {
                stopped = Some((step, at.x));
            }
            Packet::EntityStateUpdate(state)
                if (state.kind, state.value) == (STATE_KIND_MOTION, MOTION_STATE_WALK) =>
            {
                let (at, x) = stopped.expect("it stops first");
                assert!((60..=180 + 18).contains(&(step - at)), "{at} {step}");
                assert!((979.0 - x - 375.0).abs() < 10.0, "{x}");
                return;
            }
            _ => {}
        }
    }
    panic!("it does not walk again: {stopped:?}");
}
