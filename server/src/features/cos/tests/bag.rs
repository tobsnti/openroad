//! What a grab pet carries, and what it is set to.

use packets::agent::pet::CosKind;
use packets::Packet;

use super::super::bag::SIZE;
use super::pets::{called, play, refdata, scene, scene_with, stored, FLUTE, SCROLL};
use crate::features::testing::scene::{item, BLADE, POTION, TRADE_GOOD};
use crate::features::testing::{enter, frames, on_store, unnumbered};
use crate::store::Item;

/// An item goes to the slot asked for, or to the first free one if something lies there.
#[test]
fn a_grab_pet_carries_what_its_owner_gives_it() {
    let mut scene = scene_with(&[item(13, POTION, 9), item(14, BLADE, 1)]);
    let rabbit = called(&mut scene, SCROLL);
    let script = "
        A> 7034 1B {pet} 0D 05
        A< B034 01 1B {pet} 0D 05
        A> 7034 1B {pet} 0E 05
        A< B034 01 1B {pet} 0E 00
        A> 7034 10 {pet} 00 1B 0100
        A< B034 01 10 {pet} 00 1B 0100
        A> 7034 1A {pet} 05 17
        A< B034 01 1A {pet} 05 0D
    ";
    play(&mut scene, rabbit, script);
    let uid = scene.who[0].1;
    let carried = &stored(&mut scene.world, uid, SCROLL).bag;
    assert_eq!(unnumbered(carried), [item(27, BLADE, 1)]);
    let mut own = scene.character(0).bag.iter();
    let own = own.find(|held| held.ref_id == POTION).unwrap();
    assert_eq!(unnumbered(&[*own]), [item(13, POTION, 9)]);
}

/// In turn: somebody else's pet, a slot beyond its bag, a worn slot, an item that calls a
/// pet, one that nobody trades, a pet that carries nothing, a slot where nothing lies,
/// and one that is for what is worn.
#[test]
fn what_does_not_go_into_a_pets_bag_or_out_of_it_says_why() {
    let mut scene = scene_with(&[item(13, POTION, 9), item(14, TRADE_GOOD, 1)]);
    let [wolf, rabbit] = [FLUTE, SCROLL].map(|slot| called(&mut scene, slot));
    let script = "
        B> 7034 1B {pet} 0D 00
        B< B034 02 0300
        A> 7034 1B {pet} 0D 1C
        A< B034 02 0200
        A> 7034 1B {pet} 0C 00
        A< B034 02 1118
        A> 7034 1B {pet} 17 00
        A< B034 02 B118
        A> 7034 1B {pet} 0E 00
        A< B034 02 B118
    ";
    play(&mut scene, rabbit, script);
    play(&mut scene, wolf, "A> 7034 1B {pet} 0D 00\nA< B034 02 0300");
    let script = "
        A> 7034 1A {pet} 00 0F
        A< B034 02 1118
        A> 7034 1A {pet} 00 0C
        A< B034 02 0200
        A> 7034 10 {pet} 00 1C 0100
        A< B034 02 0618
    ";
    play(&mut scene, rabbit, script);
    let uid = scene.who[0].1;
    let full = (0..SIZE).map(|slot| Item {
        serial: 1000 + u64::from(slot),
        ..item(slot, POTION, 9)
    });
    stored(&mut scene.world, uid, SCROLL).bag = full.collect();
    play(
        &mut scene,
        rabbit,
        "A> 7034 1B {pet} 0D 00\nA< B034 02 0718",
    );
}

/// Only its owner sets a pet, and to what its kind can be set to.
#[test]
fn a_pet_is_set_to_what_its_owner_asks_for() {
    let mut scene = scene();
    let [wolf, rabbit] = [FLUTE, SCROLL].map(|slot| called(&mut scene, slot));
    let script = "
        A> 7420 {pet} 01 00000000
        A< B420 01 {pet} 01 00000000
        A> 7420 {pet} 02 87000000
        A< B420 02 0300
    ";
    play(&mut scene, wolf, script);
    let script = "
        A> 7420 {pet} 02 87000000
        A< B420 01 {pet} 02 87000000
        B> 7420 {pet} 02 00000000
        B< B420 02 0300
    ";
    play(&mut scene, rabbit, script);
}

/// Its owner is sent both whenever it comes up (0x30C8), also after a new start of the
/// server.
#[test]
fn a_pet_keeps_its_bag_and_what_it_is_set_to() {
    let mut scene = scene_with(&[item(13, POTION, 9)]);
    let rabbit = called(&mut scene, SCROLL);
    let script = "
        A> 7034 1B {pet} 0D 05
        A< B034 01 1B {pet} 0D 05
        A> 7420 {pet} 02 83000000
        A< B420 01 {pet} 02 83000000
    ";
    play(&mut scene, rabbit, script);
    scene.world.disconnect(scene.who[0].0);
    let mut world = on_store(scene.world.take_store(), refdata(), |_| {});
    let (hero, _) = enter(&mut world, "Hero");
    let sent = frames(&mut world, hero);
    let data = sent.into_iter().find(|frame| frame.0 == 0x30C8).unwrap();
    let Ok(Packet::PetData(data)) = Packet::deserialize(0x30C8, data.1.into()) else {
        panic!("the pet comes with its owner");
    };
    let body = data.body(CosKind::GrabPet, world.refdata().items());
    let body = body.expect("the client can read it");
    assert_eq!((body.settings, body.inventory_size), (Some(0x83), SIZE));
    let carried: Vec<_> = body
        .items
        .iter()
        .map(|item| (item.slot, item.ref_id))
        .collect();
    assert_eq!(carried, [(5, POTION)]);
}
