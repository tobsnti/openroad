//! A character throws something away, in-process.

use packets::agent::entity_spawn::{parse_single_spawn, SingleTail, SpawnKind};
use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::inventory::{GoldDropRequest, InventoryOperationRequest, ItemDropRequest};

use super::{bag, goods, hero, FOR_A_QUEST, POTION, RARE_BLADE};
use crate::features::testing::gold::{add_piles, pickup, LIES};
use crate::features::testing::{character, frames, item_log, send, shard, steps, wire};
use crate::persist::rows::Value;
use crate::store::{Character, Item};
use crate::world::World;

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

/// Hero has 30,000 gold and throws 9,999 and then 10,000 away: two piles, the
/// second an ITEM_ETC_GOLD_03. Each time she is told what is left before the
/// answer. Second picks both up. Only the 10,000 are in the item log.
#[test]
fn gold_thrown_away_is_another_ones() {
    let mut refdata = goods();
    add_piles(&mut refdata);
    let hero = Character {
        gold: 30_000,
        ..hero()
    };
    let cast = vec![hero, character("Second", 979.0, 1419.0)];
    let (mut world, cast) = shard(refdata, |_| {}, cast);
    let [(s, hero), (other, second)] = cast[..] else {
        panic!("two came in");
    };
    for (amount, left, model) in [(9_999_u32, 20_001, 2), (10_000, 10_001, 3)] {
        let gold = GoldDropRequest {
            amount: amount.into(),
        };
        send(&mut world, s, InventoryOperationRequest::DropGold(gold));
        let total = CharacterPointsUpdate::Gold {
            amount: left,
            display: 0,
        };
        let mut told = frames(&mut world, s);
        let (_, fell) = told.remove(0);
        let mut answer = vec![1, 10];
        answer.extend(u64::from(amount).to_le_bytes());
        assert_eq!(told, [wire(total), (0xB034, answer)]);

        let client = world.refdata().spawn_tables();
        let (pile, tail) = parse_single_spawn(&fell, &client).unwrap();
        let from = SingleTail::Item {
            source: 6,
            dropper: Some(hero),
        };
        assert_eq!((pile.ref_id, tail), (model, from));
        send(&mut world, other, pickup(pile.unique_id));
        steps(&mut world, 30);
        frames(&mut world, s);
    }
    assert_eq!(world.player(hero).unwrap().character.gold, 10_001);
    assert_eq!(world.player(second).unwrap().character.gold, 19_999);
    let line = |operation: u8, character: u32| -> Vec<Value> {
        let who = [operation.into(), character.into(), 0_u32.into()];
        [who, [0_u32.into(), 0_u32.into(), 10_000_u64.into()]].concat()
    };
    assert_eq!(item_log(world), [line(34, 1), line(30, 2)]);
}

/// No gold, more than 100,000,000 and more than she has.
#[test]
fn gold_that_cannot_be_thrown_away_is_refused_with_its_code() {
    let mut refdata = goods();
    add_piles(&mut refdata);
    let hero = Character {
        gold: 200_000_000,
        ..hero()
    };
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, hero) = cast[0];
    let mut throw = |world: &mut World, amount| {
        let gold = GoldDropRequest { amount };
        send(world, s, InventoryOperationRequest::DropGold(gold));
        frames(world, s).pop()
    };
    let refused = |code: u16| {
        let [low, high] = code.to_le_bytes();
        Some((0xB034, vec![2, low, high]))
    };
    assert_eq!(throw(&mut world, 0), refused(0x1829));
    assert_eq!(throw(&mut world, 100_000_001), refused(2));
    assert_eq!(throw(&mut world, 1 << 40), refused(2));
    assert_eq!(world.ground_items().count(), 0);
    world.player_mut(hero).unwrap().character.gold = 5;
    assert_eq!(throw(&mut world, 6), refused(0x180F));
}
