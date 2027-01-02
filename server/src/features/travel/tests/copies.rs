//! The copies of a world: what is in one, who may go in, and how it ends.

use super::super::copies::{close, open, room, way_in};
use crate::features::testing::fight::{lair, MANGNYANG};
use crate::features::testing::{arrive, character, frames, opcodes, shard, steps, teleport};
use crate::features::travel::api::start_teleport;
use crate::gameworld::GameWorld;
use crate::layer::Layer;
use crate::placed::{Dropped, GroundItem};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// Hero and Ada, and beside them a Mangnyang. World 63 has another one there, and may have
/// two copies with one character in each.
fn two() -> (World, [(SessionId, u32); 2]) {
    let mut refdata = lair(MANGNYANG, "0");
    let nests = refdata.nests.clone();
    let world = GameWorld {
        copies: 2,
        players: 1,
        start: Some(nests[0].position),
        warnings: vec![60_000, 30_000],
        nests,
        ..GameWorld::default()
    };
    refdata.worlds.insert(63, world);
    let cast = ["Hero", "Ada"].map(|name| character(name, 969.0, 1419.0));
    let (world, who) = shard(refdata, |_| {}, cast.to_vec());
    (world, who.try_into().expect("two came in"))
}

/// The character `uid` leaves for the copy `layer`; its client has not loaded it yet.
pub(super) fn go_in(world: &mut World, uid: u32, layer: Layer) {
    let there = way_in(world, layer).expect("the data says it");
    assert!(start_teleport(world, uid, there));
}

fn seconds(world: &mut World, n: u64) {
    steps(world, n * STEPS_PER_SECOND);
}

/// How many monsters are in `layer`.
fn monsters(world: &World, layer: Layer) -> usize {
    let monsters = world.monsters();
    monsters.filter(|(_, m)| m.position.layer == layer).count()
}

/// The notices (0x300C) that the client of `session` was sent since the last call.
fn notices(world: &mut World, session: SessionId) -> Vec<Vec<u8>> {
    let mut sent = frames(world, session);
    sent.retain(|(opcode, _)| *opcode == 0x300C);
    sent.into_iter().map(|(_, body)| body).collect()
}

/// Whether the client of `session` was told since the last call to load another place.
fn leaves(world: &mut World, session: SessionId) -> bool {
    opcodes(&frames(world, session)).contains(&0x34B5)
}

#[test]
fn each_copy_has_monsters_of_its_own_and_there_are_only_so_many() {
    let (mut world, _) = two();
    let [first, second] = [1, 2].map(|copy| Layer::copy(63, copy));
    let opened = [63, 63, 63, 64].map(|of| open(&mut world, of, 60_000, 60_000));
    assert_eq!(opened, [Some(first), Some(second), None, None]);
    let layers = [Layer::SHARED, first, second];
    assert_eq!(layers.map(|layer| monsters(&world, layer)), [1, 1, 1]);
    close(&mut world, first);
    seconds(&mut world, 1);
    assert_eq!(layers.map(|layer| monsters(&world, layer)), [1, 0, 1]);
    assert_eq!(open(&mut world, 63, 60_000, 60_000), Some(first));
    assert_eq!(monsters(&world, first), 1);
}

/// Hero is told a minute and half a minute before; Ada, who is outside, is not.
#[test]
fn who_is_inside_is_told_of_the_end_and_goes_back_then() {
    let (mut world, [(h, hero), (a, _)]) = two();
    let before = world.player(hero).unwrap().character.position;
    let copy = open(&mut world, 63, 90_000, 1000).unwrap();
    go_in(&mut world, hero, copy);
    arrive(&mut world, h);
    let none: [Vec<u8>; 0] = [];
    seconds(&mut world, 29);
    assert_eq!(notices(&mut world, h), none);
    for minutes in [1, 0] {
        seconds(&mut world, 2);
        assert_eq!(notices(&mut world, h), [[0x1A, 0x0C, minutes]]);
        seconds(&mut world, 28);
        assert!(!leaves(&mut world, h));
    }
    seconds(&mut world, 2);
    assert!(leaves(&mut world, h));
    let hero = arrive(&mut world, h);
    assert_eq!(world.player(hero).unwrap().character.position, before);
    assert_eq!(notices(&mut world, a), none);
    seconds(&mut world, 1);
    assert_eq!(monsters(&world, copy), 0);
}

/// The time is up while Hero's client loads the copy, which waits for him.
#[test]
fn who_is_on_the_way_in_goes_back_once_it_is_there() {
    let (mut world, [(h, hero), _]) = two();
    let copy = open(&mut world, 63, 60_000, 1000).unwrap();
    go_in(&mut world, hero, copy);
    close(&mut world, copy);
    frames(&mut world, h);
    seconds(&mut world, 5);
    assert_eq!(monsters(&world, copy), 1);
    assert!(!leaves(&mut world, h));
    arrive(&mut world, h);
    seconds(&mut world, 1);
    assert!(leaves(&mut world, h));
    arrive(&mut world, h);
    seconds(&mut world, 1);
    assert_eq!(monsters(&world, copy), 0);
}

#[test]
fn a_copy_that_nobody_is_in_goes_after_a_while() {
    let (mut world, [(h, hero), _]) = two();
    let copy = open(&mut world, 63, 3_600_000, 5000).unwrap();
    go_in(&mut world, hero, copy);
    arrive(&mut world, h);
    seconds(&mut world, 10);
    teleport(&mut world, h, 100.0, 100.0);
    seconds(&mut world, 4);
    assert_eq!(monsters(&world, copy), 1);
    seconds(&mut world, 2);
    assert_eq!(monsters(&world, copy), 0);
}

/// What lies on the ground in a copy goes with it, but not what lies at that place outside.
#[test]
fn what_is_left_in_a_copy_goes_with_it() {
    let (mut world, [(_, hero), _]) = two();
    let outside = world.player(hero).unwrap().character.position;
    let copy = open(&mut world, 63, 60_000, 60_000).unwrap();
    for position in [outside, outside.in_layer(copy)] {
        world.place_ground_item(GroundItem {
            what: Dropped::Gold {
                ref_id: 1,
                amount: 5,
            },
            position,
            owner: None,
            dropper: hero,
            decays: u64::MAX,
        });
    }
    close(&mut world, copy);
    seconds(&mut world, 1);
    let left = world.ground_items().map(|(_, item)| item.position.layer);
    assert_eq!(left.collect::<Vec<_>>(), [Layer::SHARED]);
}

/// Who still loads the copy has its place there.
#[test]
fn a_copy_takes_so_many_characters_and_none_when_its_time_is_up() {
    let (mut world, [(_, hero), _]) = two();
    assert_eq!(room(&world, Layer::copy(63, 1)), None);
    let [full, ended] = [(); 2].map(|()| open(&mut world, 63, 60_000, 60_000).unwrap());
    assert_eq!([full, ended].map(|copy| room(&world, copy)), [Some(1); 2]);
    go_in(&mut world, hero, full);
    close(&mut world, ended);
    assert_eq!(
        [full, ended].map(|copy| room(&world, copy)),
        [Some(0), None]
    );
}
