//! The hints for new players, in-process.

use packets::agent::guide::{GameGuideFlagRequest, GameGuideFlagResponse};
use packets::Packet;

use super::Hints;
use crate::features::testing::{
    character, frames, loading, on_store, own_record, send, shard, teleport,
};
use crate::refdata::RefData;
use crate::store::{AccountId, Character};
use crate::world::{SessionId, World};

fn standing(name: &str) -> Character {
    character(name, 969.0, 1419.0)
}

/// What `session` is told when its client wants to show the hints `flags`.
fn show(world: &mut World, session: SessionId, flags: u64) -> Vec<(u16, Vec<u8>)> {
    send(world, session, GameGuideFlagRequest { flags });
    frames(world, session)
}

fn told(flags: u64) -> Vec<(u16, Vec<u8>)> {
    let answer = Packet::GameGuideFlagResponse(GameGuideFlagResponse::Seen { flags });
    let (opcode, body) = answer.into_serialize();
    vec![(opcode, body.to_vec())]
}

/// The hints in the record `session` was just sent.
fn seen(world: &mut World, session: SessionId) -> u64 {
    let sent = frames(world, session);
    own_record(world, &sent).extras.unwrap().guide_flag
}

/// Each character its own, and whatever became of the server.
#[test]
fn what_hints_a_character_has_seen_comes_with_its_record() {
    let cast = vec![standing("Hero"), standing("Kiro")];
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
    let a = cast[0].0;
    for flags in [1 << 0, 1 << 27, 1 << 0] {
        assert_eq!(show(&mut world, a, flags), told(flags));
    }
    teleport(&mut world, a, 969.0, 1419.0);
    assert_eq!(seen(&mut world, a), 1 << 27 | 1 << 0);
    show(&mut world, a, 1 << 4);

    let mut world = on_store(world.take_store(), RefData::default(), |_| {});
    let (a, b) = (loading(&mut world, "Hero"), loading(&mut world, "Kiro"));
    assert_eq!(seen(&mut world, a), 1 << 27 | 1 << 4 | 1 << 0);
    assert_eq!(seen(&mut world, b), 0);
}

/// A client can ask for all 64 bits, and the store takes no more than 28.
#[test]
fn a_bit_that_stands_for_no_hint_is_dropped() {
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![standing("Hero")]);
    let a = cast[0].0;
    assert_eq!(show(&mut world, a, 1 << 28), told(0));
    assert_eq!(show(&mut world, a, u64::MAX), told((1 << 28) - 1));
}

/// The store would refuse to erase Hero with a row left.
#[test]
fn an_erased_character_leaves_no_hints() {
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![standing("Hero")]);
    let (a, uid) = cast[0];
    show(&mut world, a, 1);
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(a);
    world.act(|world| world.erase_character(AccountId(1), &character));
    let world = on_store(world.take_store(), RefData::default(), |_| {});
    assert_eq!(world.state::<Hints>().0.iter().count(), 0);
}
