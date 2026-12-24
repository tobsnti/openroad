//! A character throws something away, in-process.

use packets::agent::entity_spawn::{parse_single_spawn, SingleTail, SpawnKind};
use packets::agent::inventory::{InventoryOperationRequest, ItemDropRequest};

use super::{bag, goods, hero, FOR_A_QUEST, POTION, RARE_BLADE};
use crate::features::testing::gold::{pickup, LIES};
use crate::features::testing::{character, frames, item_log, send, shard, steps};
use crate::persist::rows::Value;
use crate::store::{Character, Item};

fn throw_away(slot: u8) -> InventoryOperationRequest {
    InventoryOperationRequest::Drop(ItemDropRequest { slot })
}

/// Hero throws a worn blade away. She and Second are shown it 8 to 20 units from
/// her, dropped by her (source 6) and kept for nobody, and it lies for 180 s.
/// Second picks it up and has it as it was, with its number. The item log has a
/// line for either.
#[test]
fn what_one_throws_away_another_picks_up() {
    let blade = Item {
        wear: 9,
        ..Item::one(20, RARE_BLADE)
    };
    let hero = Character {
        bag: vec![blade],
        ..hero()
    };
    let cast = vec![hero, character("Second", 979.0, 1419.0)];
    let (mut world, cast) = shard(goods(), |_| {}, cast);
    let [(s, hero), (other, second)] = cast[..] else {
        panic!("two came in");
    };
    let blade = bag(&world, hero)[0];
    assert_ne!(blade.serial, 0);
    send(&mut world, s, throw_away(20));
    let mut told = frames(&mut world, s);
    assert_eq!(told.pop(), Some((0xB034, vec![1, 7, 20])));
    let seen = frames(&mut world, other);
    assert_eq!(told, seen);
    assert_eq!(bag(&world, hero), []);

    let client = world.refdata().spawn_tables();
    let (shown, tail) = parse_single_spawn(&seen[0].1, &client).unwrap();
    let from = SingleTail::Item {
        source: 6,
        dropper: Some(hero),
    };
    assert_eq!((shown.ref_id, tail), (RARE_BLADE, from));
    assert!(matches!(shown.kind, SpawnKind::Item { owner: None, .. }));
    let at = world.player(hero).unwrap().character.position;
    let apart = (shown.position.x - at.x).hypot(shown.position.z - at.z);
    assert!((8.0..=20.0).contains(&apart), "{apart}");
    let decays = world.ground_item(shown.unique_id).unwrap().decays;
    assert_eq!(decays, world.steps() + LIES);

    send(&mut world, other, pickup(shown.unique_id));
    steps(&mut world, 30);
    assert_eq!(bag(&world, second), [Item { slot: 13, ..blade }]);
    let line = |operation: u8, character: u32| -> Vec<Value> {
        let who = [operation.into(), character.into(), 0_u32.into()];
        let what = [blade.serial.into(), RARE_BLADE.into(), 1_u64.into()];
        [who, what].concat()
    };
    assert_eq!(item_log(world), [line(31, 1), line(30, 2)]);
}

/// What cannot be thrown away, in the original's order: what is worn, a slot
/// behind the bag, an empty one, and an item that nobody may throw away. The bag
/// stays as it is.
#[test]
fn what_cannot_be_thrown_away_is_refused_with_its_code() {
    let held = [Item::new(13, POTION, 30), Item::new(14, FOR_A_QUEST, 5)];
    let hero = Character {
        bag: held.to_vec(),
        ..hero()
    };
    let (mut world, cast) = shard(goods(), |_| {}, vec![hero]);
    let (s, hero) = cast[0];
    let before = bag(&world, hero);
    for (slot, code) in [(6, 0x186D_u16), (109, 0x1806), (15, 0x1809), (14, 0x1838)] {
        send(&mut world, s, throw_away(slot));
        let [low, high] = code.to_le_bytes();
        let refused = (0xB034, vec![2, low, high]);
        assert_eq!(frames(&mut world, s), [refused], "slot {slot}");
    }
    assert_eq!(bag(&world, hero), before);
}
