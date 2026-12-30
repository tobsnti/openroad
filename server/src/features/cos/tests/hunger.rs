//! A wolf that gets hungry, and what fills it.

use packets::agent::character_data::COS_STATE_DEAD;

use super::battle::told;
use super::pets::{called, play, scene_with, stored, FLUTE, SCROLL};
use crate::features::testing::scene::item;
use crate::features::testing::steps;

/// ITEM_COS_P_HGP_POTION_01.
const FOOD: u32 = 7553;

/// 3 s take 1 of its 3,000. Its owner is told, and it withstands half as much then. With
/// nothing left it dies.
#[test]
fn a_hungry_wolf_is_weak_and_dies_in_the_end() {
    let mut scene = scene_with(&[]);
    let wolf = called(&mut scene, FLUTE);
    let (hero, uid) = scene.who[0];
    let world = &mut scene.world;
    let strong = world.companion(wolf).unwrap().data;
    world.companion_mut(wolf).unwrap().hgp = 3_000;
    steps(world, 90);
    let hungry = [&wolf.to_le_bytes()[..], &[4, 0xB7, 0x0B]].concat();
    assert_eq!(told(world, hero, 0x30C9), [hungry]);

    let companion = world.companion_mut(wolf).unwrap();
    assert_eq!(companion.data.defense, strong.defense / 2.0);
    companion.hgp = 1;
    steps(world, 91);
    assert_eq!(stored(world, uid, FLUTE).state(), COS_STATE_DEAD);
}

/// In turn: a grab pet, a wolf that is full, and a hungry one.
#[test]
fn food_fills_a_wolf() {
    let mut scene = scene_with(&[item(13, FOOD, 9)]);
    let [wolf, rabbit] = [FLUTE, SCROLL].map(|slot| called(&mut scene, slot));
    let script = "
        A> 704C 0D EC48 {pet}
        A< B04C 02 0300
    ";
    play(&mut scene, rabbit, script);
    let script = "
        A> 704C 0D EC48 {pet}
        A< B04C 02 B318
    ";
    play(&mut scene, wolf, script);
    scene.world.companion_mut(wolf).unwrap().hgp = 2_500;
    let script = "
        A> 704C 0D EC48 {pet}
        A< B04C 01 0D 0800 EC48
        A< 305C {pet} 811D0000
        A< 30C9 {pet} 04 AC0D
        B< 305C {pet} 811D0000
    ";
    play(&mut scene, wolf, script);
}
