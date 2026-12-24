use packets::agent::inventory::{InventoryMoveRequest, InventoryOperationRequest};

use crate::features::combat::api::kill;
use crate::features::testing::{character, frames, send, shard};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// A potion of which a slot holds 50, and a sword.
const POTION: u32 = 11;
const SWORD: u32 = 107;

fn item(slot: u8, ref_id: u32, count: u16) -> Item {
    Item {
        slot,
        ref_id,
        count,
    }
}

/// Hero in the game with a bag of 13 to 44 that holds `bag`.
fn hero(bag: Vec<Item>) -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    for (id, kind, most) in [(POTION, "3", "50"), (SWORD, "1", "1")] {
        let mut row = vec![String::from("0"); 160];
        row[1] = id.to_string();
        (row[9], row[10], row[57]) = ("3".into(), kind.into(), most.into());
        refdata.add_items(&row.join("\t"));
    }
    let hero = Character {
        bag,
        inventory_size: 45,
        ..character("Hero", 969.0, 1369.0)
    };
    let (world, entered) = shard(refdata, |_| {}, vec![hero]);
    (world, entered[0].0, entered[0].1)
}

/// What the client is answered when it moves `amount` from `source` to
/// `target`: always one 0xB034.
fn moved(world: &mut World, s: SessionId, source: u8, target: u8, amount: u16) -> Vec<u8> {
    let request = InventoryMoveRequest {
        source,
        target,
        amount,
    };
    send(world, s, InventoryOperationRequest::Move(request));
    let frames = frames(world, s);
    assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [0xB034]);
    frames[0].1.clone()
}

/// What lies in the bag, by slot.
fn bag(world: &World, uid: u32) -> Vec<Item> {
    let mut bag = world.player(uid).unwrap().character.bag.clone();
    bag.sort_by_key(|item| item.slot);
    bag
}

/// 40 potions: 10 go to an empty slot of their own, then all of them come back.
/// A stack of 30 fills up to 50 with 20 of them, whatever the request says. The
/// answer names how many went.
#[test]
fn a_stack_is_split_and_put_together() {
    let (mut world, s, uid) = hero(vec![item(13, POTION, 40), item(20, POTION, 30)]);
    assert_eq!(moved(&mut world, s, 13, 14, 10), [1, 0, 13, 14, 10, 0, 0]);
    let split = [
        item(13, POTION, 30),
        item(14, POTION, 10),
        item(20, POTION, 30),
    ];
    assert_eq!(bag(&world, uid), split);
    assert_eq!(moved(&mut world, s, 14, 13, 10), [1, 0, 14, 13, 10, 0, 0]);
    assert_eq!(moved(&mut world, s, 13, 20, 1), [1, 0, 13, 20, 20, 0, 0]);
    let filled = [item(13, POTION, 20), item(20, POTION, 50)];
    assert_eq!(bag(&world, uid), filled);
}

/// A sword goes to the last slot, and there changes places with the potions.
#[test]
fn what_does_not_stack_changes_places() {
    let (mut world, s, uid) = hero(vec![item(13, SWORD, 1), item(20, POTION, 30)]);
    assert_eq!(moved(&mut world, s, 13, 44, 1), [1, 0, 13, 44, 1, 0, 0]);
    assert_eq!(moved(&mut world, s, 20, 44, 30), [1, 0, 20, 44, 30, 0, 0]);
    assert_eq!(bag(&world, uid), [item(20, SWORD, 1), item(44, POTION, 30)]);
}

/// The refusals of a move, in the original's order: a slot outside the bag or
/// the same twice, an empty one, no amount, more than there is. The dead are
/// refused before all of them.
#[test]
fn a_move_that_cannot_be_is_refused_with_its_code() {
    let potions = item(13, POTION, 40);
    let (mut world, s, uid) = hero(vec![potions]);
    let refused = [
        ((13, 45, 1), 0x1806),
        ((13, 13, 0), 0x1806),
        ((14, 15, 0), 0x1809),
        ((13, 14, 0), 0x1829),
        ((13, 14, 41), 0x1814),
    ];
    for ((source, target, amount), code) in refused {
        let [low, high] = u16::to_le_bytes(code);
        let answer = moved(&mut world, s, source, target, amount);
        assert_eq!(answer, [2, low, high], "{source} to {target}");
    }
    assert!(kill(&mut world, uid));
    frames(&mut world, s);
    assert_eq!(moved(&mut world, s, 13, 14, 1), [2, 2, 0]);
    assert_eq!(bag(&world, uid), [potions]);
}
