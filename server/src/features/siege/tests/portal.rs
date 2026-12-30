//! The way back to the fortress of Jangan, and the ways out of it that are shut in a war.

use packets::agent::cape::{cape_error, CapeRequest, CapeResponse};
use packets::agent::ingame::LogoutRequest;
use packets::agent::prelude::ItemUseRequest;
use packets::agent::siege_request::{SiegeReturnRequest, SiegeReturnResponse};
use packets::agent::wait::WaitUpdate;

use super::build::SCROLL;
use super::rise::sides;
use super::structures::{OUTSIDE, REVIVAL};
use super::*;
use crate::features::testing::steps;
use crate::store::Item;
use crate::tick::STEPS_PER_SECOND;

/// The gate building before the fortress.
const BEFORE_IT: u32 = 23269;

/// What the client of `session` is refused its way with, or nothing if it is on it.
fn asks(world: &mut World, session: SessionId, fortress_id: u32) -> Vec<(u16, Vec<u8>)> {
    frames(world, session);
    send(world, session, SiegeReturnRequest { fortress_id });
    let mut answers = frames(world, session);
    answers.retain(|(opcode, _)| *opcode == 0xB05D);
    answers
}

fn refusal(code: u16) -> Vec<(u16, Vec<u8>)> {
    vec![wire(SiegeReturnResponse::of(Err(code)))]
}

/// Zoe's guild holds nothing.
#[test]
fn a_guild_goes_back_to_its_fortress_and_not_again_for_ten_minutes() {
    let (mut world, [hero, _, zoe, _]) = siege();
    let [hero, zoe] = [hero.0, zoe.0];
    assert_eq!(asks(&mut world, zoe, 1), refusal(0x7C07));
    assert_eq!(asks(&mut world, hero, 0), refusal(1));

    send(&mut world, hero, SiegeReturnRequest { fortress_id: 1 });
    let waits = wire(WaitUpdate::Penalty {
        penalty: WaitUpdate::FORTRESS,
        seconds: 600,
    });
    assert!(frames(&mut world, hero).contains(&waits));
    let uid = arrive(&mut world, hero);
    let at = world.player(uid).unwrap().character.position;
    assert_eq!((at.region, at.x, at.z), (REVIVAL, 795.0, 1407.0));

    let left = 599 * STEPS_PER_SECOND;
    steps(&mut world, left);
    assert_eq!(asks(&mut world, hero, 1), refusal(0x7C08));
    steps(&mut world, STEPS_PER_SECOND);
    assert_eq!(asks(&mut world, hero, 1), []);
    arrive(&mut world, hero);
}

/// Zoe uses a scroll, asks for the logout and for a cape, and then loses its connection.
#[test]
fn nobody_gets_out_of_a_war_but_by_its_gates() {
    let (mut world, [_, _, (zoe, uid)]) = sides();
    let character = &mut world.player_mut(uid).unwrap().character;
    character.bag.push(Item::one(13, SCROLL));
    character.return_point = BEFORE_IT;
    frames(&mut world, zoe);
    let slot = 13;
    let type_id = 0x09EC;
    send(&mut world, zoe, ItemUseRequest::Simple { slot, type_id });
    send(&mut world, zoe, LogoutRequest { mode: 1 });
    send(&mut world, zoe, CapeRequest { cape: 1 });
    let code = cape_error::ON;
    let refused = [
        (0xB04C, vec![2, 0xEB, 0x18]),
        (0xB005, vec![2, 1, 8]),
        wire(CapeResponse::Refused { code }),
    ];
    assert_eq!(frames(&mut world, zoe), refused);

    world.disconnect(zoe);
    let (_, uid) = enter(&mut world, "Zoe");
    let at = world.player(uid).unwrap().character.position;
    assert_eq!(at.region, OUTSIDE);
}
