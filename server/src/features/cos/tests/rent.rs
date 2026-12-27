//! The rent of a grab pet ends, and an item makes it longer.

use super::super::pets::may_call;
use super::pets::{called, play, scene_with, stored, FLUTE, SCROLL};
use super::*;
use crate::clock::unix_now;
use crate::features::testing::scene::{item, BLADE, POTION};
use crate::world::World;

/// ITEM_COS_P_EXTENSION, for 28 days.
const EXTENSION: u32 = 8985;

/// What it carries is still there when it is called again.
#[test]
fn a_grab_pet_goes_when_its_rent_is_over() {
    let mut scene = scene_with(&[]);
    let pet = called(&mut scene, SCROLL);
    let (hero, uid) = scene.who[0];
    let world = &mut scene.world;
    let rented = stored(world, uid, SCROLL);
    rented.ends = Some(unix_now());
    rented.bag = vec![Item {
        serial: 900,
        ..item(3, POTION, 9)
    }];
    steps(world, 30 * STEPS_PER_SECOND);
    let gone = [
        (0x3040, vec![SCROLL, 0x40, 4]),
        (0x30C9, [&pet.to_le_bytes()[..], &[1]].concat()),
        (0x3016, pet.to_le_bytes().to_vec()),
    ];
    assert_eq!(frames(world, hero), gone);
    let rented = stored(world, uid, SCROLL);
    assert_eq!((rented.is_out, rented.bag.len()), (false, 1));
}

/// In turn: a worn slot, a flute that called a wolf, one that called nothing, what calls
/// no pet at all.
#[test]
fn an_item_makes_the_rent_of_a_grab_pet_alone_longer() {
    let mut scene = scene_with(&[item(13, EXTENSION, 2), item(14, BLADE, 1)]);
    let [_, rabbit] = [FLUTE, SCROLL].map(|slot| called(&mut scene, slot));
    let script = "
        A> 704C 0D EC66 0C
        A< B04C 02 0300
        A> 704C 0D EC66 17
        A< B04C 02 B818
        A> 704C 0D EC66 19
        A< B04C 02 B818
        A> 704C 0D EC66 0E
        A< B04C 02 B818
    ";
    play(&mut scene, rabbit, script);

    let (hero, uid) = scene.who[0];
    let world = &mut scene.world;
    let days = |world: &mut World| {
        let ends = stored(world, uid, SCROLL).ends.unwrap();
        (ends - unix_now()).div_ceil(24 * 60 * 60)
    };
    let extend = |world: &mut World| {
        world.receive(hero, 0x704C, vec![13, 0xEC, 0x66, SCROLL].into());
        frames(world, hero).pop().unwrap()
    };
    let (opcode, told) = extend(world);
    assert_eq!((opcode, &told[..3]), (0x3040, &[SCROLL, 0xC0, 2][..]));
    assert_eq!(days(world), 3 + 28);

    stored(world, uid, SCROLL).ends = Some(1);
    steps(world, 30 * STEPS_PER_SECOND);
    let mut bag = world.player(uid).unwrap().character.bag.iter();
    let scroll = *bag.find(|item| item.slot == SCROLL).unwrap();
    assert_eq!(may_call(world, uid, scroll), Err(0x18A4));
    let (opcode, told) = extend(world);
    assert_eq!((opcode, &told[..3]), (0x3040, &[SCROLL, 0xC0, 3][..]));
    assert_eq!(days(world), 28);
    assert_eq!(may_call(world, uid, scroll), Ok(()));
}
