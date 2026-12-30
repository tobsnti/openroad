//! What an item does for a wolf that lost HP or died.

use super::pets::{call, called, play, scene_with, stored, FLUTE, SCROLL};
use super::*;
use crate::features::testing::scene::item;

/// ITEM_ETC_COS_HP_POTION_01, ITEM_COS_P_REVIVAL and ITEM_COS_P_CURE_ALL_01.
const POTION: u32 = 2143;
const GRASS: u32 = 7552;
const PILL: u32 = 9226;

/// In turn: a pet that is not there, a grab pet, and the wolf, with as much as its owner
/// would get himself. He waits 1.1 s for the next one.
#[test]
fn a_potion_heals_a_wolf() {
    let mut scene = scene_with(&[item(13, POTION, 9)]);
    let [wolf, rabbit] = [FLUTE, SCROLL].map(|slot| called(&mut scene, slot));
    let companion = scene.world.companion_mut(wolf).unwrap();
    (companion.hp, companion.data.max_hp) = (10, 1317);
    let script = "
        A> 704C 0D EC20 01000000
        A< B04C 02 7118
        A> 704C 0D EC20 {pet}
        A< B04C 02 0300
    ";
    play(&mut scene, rabbit, script);
    let script = "
        A> 704C 0D EC20 {pet}
        A< B04C 01 0D 0800 EC20
        A< 305C {pet} 5F080000
        A< 3057 {pet} 2000 05 CC010000 00000000
        B< 305C {pet} 5F080000
        A> 704C 0D EC20 {pet}
        A< B04C 02 5B18
    ";
    play(&mut scene, wolf, script);

    let hero = scene.who[0].0;
    steps(&mut scene.world, 33);
    frames(&mut scene.world, hero);
    let again = [&[13, 0xEC, 0x20][..], &wolf.to_le_bytes()].concat();
    scene.world.receive(hero, 0x704C, again.into());
    let told = frames(&mut scene.world, hero);
    assert_eq!(told[0], (0xB04C, vec![1, 13, 7, 0, 0xEC, 0x20]));
}

/// In turn: a pet that is not there, a grab pet, and the wolf. The next one need not wait.
#[test]
fn a_pill_is_for_a_wolf() {
    let mut scene = scene_with(&[item(13, PILL, 9)]);
    let [wolf, rabbit] = [FLUTE, SCROLL].map(|slot| called(&mut scene, slot));
    let script = "
        A> 704C 0D 6C39 01000000
        A< B04C 02 0300
        A> 704C 0D 6C39 {pet}
        A< B04C 02 0300
    ";
    play(&mut scene, rabbit, script);
    let script = "
        A> 704C 0D 6C39 {pet}
        A< B04C 01 0D 0800 6C39
        A< 305C {pet} 0A240000
        B< 305C {pet} 0A240000
        A> 704C 0D 6C39 {pet}
        A< B04C 01 0D 0700 6C39
        A< 305C {pet} 0A240000
        B< 305C {pet} 0A240000
    ";
    play(&mut scene, wolf, script);
}

/// In turn: one that lives, a flute that called none, a slot outside the bag, and a dead
/// one, which starved. That gets up when it is called, with all its HP, and is not weak.
#[test]
fn grass_of_life_wakes_a_dead_wolf_alone() {
    let mut scene = scene_with(&[item(13, GRASS, 2)]);
    let wolf = called(&mut scene, FLUTE);
    let script = "
        A> 704C 0D EC30 17
        A< B04C 02 0300
        A> 704C 0D EC30 19
        A< B04C 02 0300
        A> 704C 0D EC30 0C
        A< B04C 02 0618
    ";
    play(&mut scene, wolf, script);

    let (hero, uid) = scene.who[0];
    let companion = scene.world.companion_mut(wolf).unwrap();
    (companion.hp, companion.hgp) = (0, 0);
    steps(&mut scene.world, 1);
    let refused = [(0xB04C, vec![2, 0xA4, 0x18])];
    assert_eq!(call(&mut scene.world, hero, FLUTE), refused);
    frames(&mut scene.world, scene.who[1].0);
    let script = "
        A> 704C 0D EC30 17
        A< B04C 01 0D 0100 EC30
        A< 305C {A} 801D0000
        A< 3040 17 40 03
        B< 305C {A} 801D0000
    ";
    play(&mut scene, wolf, script);
    assert_eq!(stored(&mut scene.world, uid, FLUTE).hgp, 3_000);
    let woken = called(&mut scene, FLUTE);
    assert_eq!(scene.world.companion(woken).unwrap().hp, 360);
}
