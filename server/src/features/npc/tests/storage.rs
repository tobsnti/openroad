//! Putting items and gold into the storage at a warehouse, and taking them out.

use packets::agent::prelude::{
    InventoryOperationRequest, ItemUseRequest, SelectEntityRequest, StorageDataRequest,
    StorageGoldPutRequest, StorageGoldTakeRequest, StorageMoveRequest, StoragePutRequest,
    StorageTakeRequest, TalkRequest,
};

use super::{npc, npc_row};
use crate::blue::tests::blue;
use crate::features::testing::{
    character, enter, frames, note_items, on_store, pet_is_out, pet_rows, send, shard, teleport,
    unnumbered, NotedItems,
};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// A herb of which a slot holds 50 and that costs 3 to store, a sword that
/// costs nothing, and a thing that may not be stored.
const HERB: u32 = 5;
const SWORD: u32 = 107;
const KEEPSAKE: u32 = 200;
/// ITEM_MALL_WAREHOUSE_ADDITION and ITEM_MALL_INVENTORY_ADDITION.
const MORE_STORAGE: u32 = 24366;
const MORE_BAG: u32 = 24365;

/// The items, a warehouse and a potion seller.
fn data() -> RefData {
    let mut refdata = RefData::default();
    refdata.add_characters(&pet_rows()).unwrap();
    for (id, name) in [(2005, "NPC_CH_POTION"), (2013, "NPC_CH_WAREHOUSE_M")] {
        refdata.add_characters(&npc_row(id, name, "xxx")).unwrap();
        let place = format!("{id}\t25000\t990.0\t0.0\t1419.0\r\n");
        refdata.add_npcs(&place).unwrap();
    }
    for (id, kind, most, stored, fee, params) in [
        (HERB, [3, 6, 2], 50, 0x80, 3, [0, 0]),
        (SWORD, [1, 6, 2], 1, 0xFF, 0, [0, 0]),
        (KEEPSAKE, [1, 6, 2], 1, 0x7F, 0, [0, 0]),
        (MORE_STORAGE, [3, 13, 17], 1, 0xFF, 0, [30, 1]),
        (MORE_BAG, [3, 13, 17], 1, 0xFF, 0, [32, 0]),
    ] {
        let mut row = vec![0; 161];
        (row[1], row[9]) = (id, 3);
        row[10..13].copy_from_slice(&kind);
        (row[19], row[30], row[57]) = (stored, fee, most);
        [row[118], row[120]] = params;
        let row: Vec<String> = row.iter().map(u32::to_string).collect();
        refdata.add_items(&row.join("\t")).unwrap();
    }
    refdata
}

struct Scene {
    world: World,
    s: SessionId,
    uid: u32,
    keeper: u32,
}

impl Scene {
    /// Hero with 1000 gold and `bag` in a bag of the slots 13 to 17, at a
    /// warehouse, whose keeper his client selected.
    fn new(bag: Vec<Item>) -> Scene {
        let hero = Character {
            gold: 1000,
            bag,
            inventory_size: 18,
            ..character("Hero", 969.0, 1419.0)
        };
        let (world, cast) = shard(data(), note_items, vec![hero]);
        Scene::at_warehouse(world, cast[0])
    }

    fn at_warehouse(world: World, (s, uid): (SessionId, u32)) -> Scene {
        let mut scene = Scene {
            keeper: npc(&world, 2013),
            world,
            s,
            uid,
        };
        scene.select();
        scene
    }

    fn select(&mut self) {
        let unique_id = self.keeper;
        send(&mut self.world, self.s, SelectEntityRequest { unique_id });
        frames(&mut self.world, self.s);
    }

    fn open(&mut self, npc_unique_id: u32) -> Vec<(u16, Vec<u8>)> {
        let request = StorageDataRequest {
            npc_unique_id,
            unknown: 0,
        };
        send(&mut self.world, self.s, request);
        frames(&mut self.world, self.s)
    }

    /// His client opens the storage and its window.
    fn opened(mut self) -> Scene {
        self.open(self.keeper);
        let menu = TalkRequest {
            unique_id: self.keeper,
            talk_flag: 3,
        };
        send(&mut self.world, self.s, menu);
        frames(&mut self.world, self.s);
        self
    }

    /// He uses the item for more slots that lies in `slot`.
    fn add_slots(&mut self, slot: u8) -> Vec<(u16, Vec<u8>)> {
        let type_id = 0x8EEC;
        let used = ItemUseRequest::Simple { slot, type_id };
        send(&mut self.world, self.s, used);
        frames(&mut self.world, self.s)
    }

    fn ask(&mut self, request: InventoryOperationRequest) -> Vec<(u16, Vec<u8>)> {
        send(&mut self.world, self.s, request);
        frames(&mut self.world, self.s)
    }

    fn put(&mut self, source: u8, target: u8) -> Vec<(u16, Vec<u8>)> {
        let npc_unique_id = self.keeper;
        self.ask(InventoryOperationRequest::InventoryToStorage(
            StoragePutRequest {
                source,
                target,
                npc_unique_id,
            },
        ))
    }

    fn take(&mut self, source: u8, target: u8) -> Vec<(u16, Vec<u8>)> {
        let npc_unique_id = self.keeper;
        self.ask(InventoryOperationRequest::StorageToInventory(
            StorageTakeRequest {
                source,
                target,
                npc_unique_id,
            },
        ))
    }

    fn shift(&mut self, source: u8, target: u8, amount: u16) -> Vec<(u16, Vec<u8>)> {
        let npc_unique_id = self.keeper;
        self.ask(InventoryOperationRequest::StorageToStorage(
            StorageMoveRequest {
                source,
                target,
                amount,
                npc_unique_id,
            },
        ))
    }

    fn put_gold(&mut self, amount: u64) -> Vec<(u16, Vec<u8>)> {
        let request = StorageGoldPutRequest { amount };
        self.ask(InventoryOperationRequest::InventoryGoldToStorage(request))
    }

    fn take_gold(&mut self, amount: u64) -> Vec<(u16, Vec<u8>)> {
        let request = StorageGoldTakeRequest { amount };
        self.ask(InventoryOperationRequest::StorageGoldToInventory(request))
    }

    /// What lies in the bag and in the storage, by slot.
    fn items(&self) -> (Vec<Item>, Vec<Item>) {
        let mut bag = self.world.player(self.uid).unwrap().character.bag.clone();
        let mut stored = self.world.storage(self.uid).unwrap().items.clone();
        bag.sort_by_key(|item| item.slot);
        stored.sort_by_key(|item| item.slot);
        (bag, stored)
    }
}

fn herbs(slot: u8, count: u16) -> Item {
    Item::new(slot, HERB, count)
}

fn gold(amount: u64) -> (u16, Vec<u8>) {
    (0x304E, [&[1], &amount.to_le_bytes()[..], &[0]].concat())
}

fn refused(code: u16) -> [(u16, Vec<u8>); 1] {
    let [low, high] = code.to_le_bytes();
    [(0xB034, vec![2, low, high])]
}

/// Ten herbs go in for 3 gold each and a sword for the least fee, 1. Where the
/// slot asked for is taken, the first free one is. A teleport keeps the storage
/// open, and both come out again for nothing, as the items they were. The
/// modules hear of each.
#[test]
fn an_item_goes_in_for_a_fee_and_comes_out_again() {
    let sword = Item {
        variance: 5,
        ..blue(14, SWORD, &[(11, 3)])
    };
    let mut hero = Scene::new(vec![herbs(13, 10), sword]).opened();
    let [herbs, sword] = hero.items().0[..] else {
        panic!("two items");
    };
    let put = |source, slot| (0xB034, vec![1, 2, source, slot]);
    assert_eq!(hero.put(13, 7), [gold(970), put(13, 7)]);
    assert_eq!(hero.put(14, 7), [gold(969), put(14, 0)]);
    let stored = vec![Item { slot: 0, ..sword }, Item { slot: 7, ..herbs }];
    assert_eq!(hero.items(), (vec![], stored));

    hero.uid = teleport(&mut hero.world, hero.s, 969.0, 1419.0);
    frames(&mut hero.world, hero.s);
    hero.select();
    let took = |source, slot| (0xB034, vec![1, 3, source, slot]);
    assert_eq!(hero.take(7, 15), [took(7, 15)]);
    assert_eq!(hero.take(0, 15), [took(0, 13)]);
    let bag = vec![Item { slot: 13, ..sword }, Item { slot: 15, ..herbs }];
    assert_eq!(hero.items(), (bag, vec![]));
    let noted = &hero.world.state::<NotedItems>().0;
    assert_eq!(noted, &[(HERB, -10), (SWORD, -1), (HERB, 10), (SWORD, 1)]);
}

/// Inside the storage a stack joins another and items change places, but a part
/// of a stack does not go to an empty slot.
#[test]
fn items_move_inside_the_storage() {
    let bag = vec![herbs(13, 40), herbs(14, 30), Item::one(15, SWORD)];
    let mut hero = Scene::new(bag).opened();
    for slot in 13..16 {
        hero.put(slot, slot - 13);
    }
    let moved = |source, target, amount| (0xB034, vec![1, 1, source, target, amount, 0]);
    assert_eq!(hero.shift(1, 0, 30), [moved(1, 0, 10)]);
    assert_eq!(hero.shift(2, 0, 1), [moved(2, 0, 1)]);
    assert_eq!(hero.shift(1, 149, 20), [moved(1, 149, 20)]);
    let stored = vec![Item::one(0, SWORD), herbs(2, 50), herbs(149, 20)];
    assert_eq!(unnumbered(&hero.items().1), stored);
    assert_eq!(hero.shift(149, 1, 5), refused(5));
    assert_eq!(hero.shift(149, 150, 20), refused(0x1806));
}

/// Gold goes in and out while the keeper's menu is open.
#[test]
fn gold_goes_in_and_out() {
    let mut hero = Scene::new(vec![]).opened();
    let answer = |kind, amount: u64| {
        let amount = amount.to_le_bytes();
        (0xB034, [&[1, kind], &amount[..]].concat())
    };
    assert_eq!(hero.put_gold(600), [gold(400), answer(12, 600)]);
    assert_eq!(hero.take_gold(100), [gold(500), answer(11, 100)]);
    assert_eq!(hero.world.storage(hero.uid).unwrap().gold, 500);
    assert_eq!(hero.put_gold(501), refused(0x180F));
    assert_eq!(hero.take_gold(501), refused(0x180F));
    assert_eq!(hero.take_gold(0), refused(0x1829));
}

/// Only a warehouse near by opens the storage.
#[test]
fn the_storage_opens_only_at_a_warehouse_near_by() {
    let mut hero = Scene::new(vec![]);
    let (keeper, seller) = (hero.keeper, npc(&hero.world, 2005));
    assert_eq!(hero.open(9999), [(0xB03C, vec![2, 0, 0])]);
    assert_eq!(hero.open(seller), [(0xB03C, vec![2, 0x0F, 0x1C])]);
    let hero_there = hero.world.player_mut(hero.uid).unwrap();
    hero_there.character.position.x = 689.0;
    assert_eq!(hero.open(keeper), [(0xB03C, vec![2, 4, 0])]);
}

/// The refusals of putting in and taking out, with the original's codes. The
/// vSRO server refused what may not be stored twice with 0x1843.
#[test]
fn what_cannot_be_stored_is_refused_with_its_code() {
    let mut hero = Scene::new(vec![herbs(13, 1)]);
    assert_eq!(hero.put(13, 0), refused(3), "the storage is not open");
    assert_eq!(hero.put_gold(1), refused(3));

    let (keepsake, caller) = (Item::one(14, KEEPSAKE), Item::one(16, SWORD));
    let mut hero = Scene::new(vec![herbs(13, 40), keepsake, caller]).opened();
    pet_is_out(&mut hero.world, hero.uid, 16);
    assert_eq!(hero.put(6, 0), refused(5), "worn");
    assert_eq!(hero.put(15, 0), refused(0x1809));
    assert_eq!(hero.put(14, 0), refused(0x1843));
    assert_eq!(hero.put(16, 0), refused(0x18B2), "its pet is out");
    assert_eq!(hero.put(13, 150), refused(3));
    hero.world.player_mut(hero.uid).unwrap().character.gold = 119;
    assert_eq!(hero.put(13, 0), refused(0x180F), "the fee is 120");
    assert_eq!(hero.take(0, 13), refused(0x1809));
    let (bag, stored) = hero.items();
    assert_eq!(unnumbered(&bag), [herbs(13, 40), keepsake, caller]);
    assert_eq!(stored, []);

    let mut hero = Scene::new((13..18).map(|slot| herbs(slot, 1)).collect()).opened();
    hero.put(13, 0);
    hero.take(0, 13);
    hero.put(17, 0);
    let c = &mut hero.world.player_mut(hero.uid).unwrap().character;
    c.bag.push(herbs(17, 1));
    assert_eq!(hero.take(0, 13), refused(0x1807), "the bag is full");
}

/// The storage of an account grows by 30 slots with each item, to 210, and stays that
/// large. The bag does not grow.
#[test]
fn a_storage_gets_more_slots() {
    let mut bag: Vec<Item> = (13..16).map(|slot| Item::one(slot, MORE_STORAGE)).collect();
    bag.extend([Item::one(16, MORE_BAG), herbs(17, 1)]);
    let mut hero = Scene::new(bag).opened();
    assert_eq!(hero.put(17, 179), refused(3));
    assert!(hero.add_slots(13).contains(&(0x3092, vec![2, 180])));
    let put = (0xB034, vec![1, 2, 17, 179]);
    assert_eq!(hero.put(17, 179), [gold(997), put]);
    assert!(hero.add_slots(14).contains(&(0x3092, vec![2, 210])));

    let no_more = [(0xB04C, vec![2, 0xFE, 0x18])];
    assert_eq!(hero.add_slots(15), no_more);
    assert_eq!(hero.add_slots(16), no_more);
    let left = [Item::one(15, MORE_STORAGE), Item::one(16, MORE_BAG)];
    assert_eq!(unnumbered(&hero.items().0), left);

    hero.world.disconnect(hero.s);
    let mut world = on_store(hero.world.take_store(), data(), |_| {});
    let entered = enter(&mut world, "Hero");
    let mut hero = Scene::at_warehouse(world, entered);
    let opened = hero.open(hero.keeper);
    let slots = opened.iter().find(|(opcode, _)| *opcode == 0x3049);
    assert_eq!(slots.map(|(_, body)| body[0]), Some(210));
}
