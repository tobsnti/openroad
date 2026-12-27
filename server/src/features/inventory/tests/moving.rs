use packets::agent::prelude::{MovementPositionUpdate, MovementRequest};
use packets::Packet;

use super::*;
use crate::features::combat::api::kill;
use crate::features::testing::{steps, REGION};

/// 40 potions: 10 go to an empty slot of their own, then all of them come back.
/// A stack of 30 fills up to 50 with 20 of them, whatever the request says. The
/// answer names how many went, and is all that is sent.
#[test]
fn a_stack_is_split_and_put_together() {
    let mut s = Scene::new(45, vec![], vec![item(13, POTION, 40), item(20, POTION, 30)]);
    let answer = (0xB034, vec![1, 0, 13, 14, 10, 0, 0]);
    assert_eq!(s.ask(13, 14, 10), [answer]);
    let split = [
        item(13, POTION, 30),
        item(14, POTION, 10),
        item(20, POTION, 30),
    ];
    assert_eq!(s.inventory(), split);
    assert_eq!(s.moved(14, 13, 10), [1, 0, 14, 13, 10, 0, 0]);
    assert_eq!(s.moved(13, 20, 1), [1, 0, 13, 20, 20, 0, 0]);
    let filled = [item(13, POTION, 20), item(20, POTION, 50)];
    assert_eq!(s.inventory(), filled);
}

/// A sword goes to the last slot, and there changes places with the potions.
#[test]
fn what_does_not_stack_changes_places() {
    let mut s = Scene::new(45, vec![], vec![item(13, SWORD, 1), item(20, POTION, 30)]);
    assert_eq!(s.moved(13, 44, 1), [1, 0, 13, 44, 1, 0, 0]);
    assert_eq!(s.moved(20, 44, 30), [1, 0, 20, 44, 30, 0, 0]);
    let swapped = [item(20, SWORD, 1), item(44, POTION, 30)];
    assert_eq!(s.inventory(), swapped);
}

/// What two characters bought stays two stacks, which change places.
#[test]
fn what_two_characters_bought_does_not_stack() {
    let of = |slot, bought_by| Item {
        bought_by,
        ..item(slot, POTION, 10)
    };
    let mut s = Scene::new(45, vec![], vec![of(13, 1), of(20, 2)]);
    assert_eq!(s.moved(13, 20, 10), [1, 0, 13, 20, 10, 0, 0]);
    assert_eq!(s.inventory(), [of(13, 2), of(20, 1)]);
}

/// The refusals of a move, in the original's order: a slot outside the bag or
/// the same twice, an empty one, no amount, more than there is. The dead are
/// refused before all of them.
#[test]
fn a_move_that_cannot_be_is_refused_with_its_code() {
    let potions = item(13, POTION, 40);
    let mut s = Scene::new(45, vec![], vec![potions]);
    let refused = [
        ((13, 45, 1), 0x1806),
        ((13, 13, 0), 0x1806),
        ((14, 15, 0), 0x1809),
        ((13, 14, 0), 0x1829),
        ((13, 14, 41), 0x1814),
    ];
    for ((source, target, amount), code) in refused {
        let [low, high] = u16::to_le_bytes(code);
        let answer = s.moved(source, target, amount);
        assert_eq!(answer, [2, low, high], "{source} to {target}");
    }
    assert!(kill(&mut s.world, s.uid));
    assert_eq!(s.moved(13, 14, 1), [2, 2, 0]);
    assert_eq!(s.inventory(), [potions]);
}

/// A walk ends where the character is when it moves an item, and whoever sees
/// it is told where (0xB023). One that stands is not spoken of.
#[test]
fn a_walk_ends_at_an_operation() {
    let mut s = Scene::new(45, vec![], vec![item(13, SWORD, 1)]);
    let walk = MovementRequest::ToLocation {
        region: REGION,
        x: 1069,
        y: 0,
        z: 1369,
    };
    send(&mut s.world, s.hero, walk);
    steps(&mut s.world, 30);
    frames(&mut s.world, s.hero);
    frames(&mut s.world, s.kiro);
    let at = s.world.player(s.uid).unwrap().character.position;
    assert!(at.x > 970.0 && at.x < 1069.0);
    let stopped = MovementPositionUpdate {
        unique_id: s.uid,
        region: at.region,
        x: at.x,
        y: at.y,
        z: at.z,
        heading: at.heading,
    };
    let (opcode, body) = Packet::from(stopped).into_serialize();
    let stopped = (opcode, body.to_vec());
    let answer = |source, target| (0xB034, vec![1, 0, source, target, 1, 0, 0]);
    assert_eq!(s.ask(13, 14, 1), [stopped.clone(), answer(13, 14)]);
    assert_eq!(frames(&mut s.world, s.kiro), [stopped]);
    steps(&mut s.world, 30);
    assert_eq!(s.world.player(s.uid).unwrap().character.position, at);
    assert_eq!(s.ask(14, 13, 1), [answer(14, 13)]);
}
