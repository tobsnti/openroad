//! A pet and its name.

use packets::agent::character_data::ItemTypeData;

use super::pets::{called, play, refdata, scene, told, FLUTE, SCROLL};
use crate::features::testing::{enter, frames, on_store};

/// Whoever sees it is told the name, and it is the pet's in every session.
#[test]
fn a_pet_has_the_name_that_its_owner_gives_it() {
    let mut scene = scene();
    let [wolf, _] = [FLUTE, SCROLL].map(|slot| called(&mut scene, slot));
    let script = "
        A> 7117 {pet} 0400 4E757269
        A< 30C9 {pet} 05 0400 4E757269
        B< 30C9 {pet} 05 0400 4E757269
    ";
    play(&mut scene, wolf, script);
    scene.world.disconnect(scene.who[0].0);
    let mut world = on_store(scene.world.take_store(), refdata(), |_| {});
    let (hero, uid) = enter(&mut world, "Hero");
    let pets = world.companions_of(uid);
    assert_eq!(
        pets.map(|(_, pet)| &pet.name).collect::<Vec<_>>(),
        ["Nuri", ""]
    );
    let sent = frames(&mut world, hero);
    let ItemTypeData::CosPet { name, .. } = told(&world, &sent, FLUTE) else {
        panic!("the flute calls a pet");
    };
    assert_eq!(name.as_deref(), Some("Nuri"));
}

/// In turn: no name, one of 13 letters, one with a blank, somebody else's pet, a pet
/// that has one, and another pet's.
#[test]
fn a_pet_that_gets_no_name_says_why() {
    let mut scene = scene();
    let [wolf, rabbit] = [FLUTE, SCROLL].map(|slot| called(&mut scene, slot));
    let script = "
        A> 7117 {pet} 0000
        A< B117 02 0500
        A> 7117 {pet} 0D00 4E757269 4E757269 4E757269 4E
        A< B117 02 0500
        A> 7117 {pet} 0500 4E75207269
        A< B117 02 0E44
        B> 7117 {pet} 0400 4E757269
        B< B117 02 0300
        A> 7117 {pet} 0400 4E757269
        A< 30C9 {pet} 05 0400 4E757269
        B< 30C9 {pet} 05 0400 4E757269
        A> 7117 {pet} 0300 426F62
        A< B117 02 0500
    ";
    play(&mut scene, wolf, script);
    play(
        &mut scene,
        rabbit,
        "A> 7117 {pet} 0400 6E757269\nA< B117 02 0F44",
    );
}
