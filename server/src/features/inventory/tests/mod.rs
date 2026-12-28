//! Hero with things on and in the bag, and Kiro who sees it.

mod costume;
mod hammer;
mod moving;
mod wearing;

use packets::agent::inventory::{InventoryMoveRequest, InventoryOperationRequest};

use crate::features::testing::{character, frames, send, shard, unnumbered};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

const POTION: u32 = 11;
const HAMMER: u32 = 12;
const ARROWS: u32 = 62;
const SWORD: u32 = 107;
const OTHER_SWORD: u32 = 108;
const SPEAR: u32 = 109;
const BOW: u32 = 110;
const SHIELD: u32 = 111;
const HELMET: u32 = 120;
const OTHER_HELMET: u32 = 121;
const GARMENT: u32 = 122;
const RING: u32 = 130;
const FOR_MEN: u32 = 140;
const FOR_LEVEL_11: u32 = 141;
const FOR_EUROPEANS: u32 = 142;
const FOR_ROGUES_OR_CLERICS: u32 = 143;
const DRESS: u32 = 150;
const PLAIN_DRESS: u32 = 151;
const WINGS: u32 = 152;
const FLAG: u32 = 153;
const HAT_FOR_MEN: u32 = 154;

/// The itemdata columns of what an item takes and is.
const RACE: usize = 14;
const REPAIRED: usize = 22;
const LEVEL_KIND: usize = 32;
const STACK: usize = 57;
const SEX: usize = 58;
const DURABILITY: usize = 63;
const DEFENCE: usize = 65;
const TWO_HANDED: usize = 93;
const CHILD_ITEM_COUNT: usize = 159;

type Columns = &'static [(usize, u32)];

/// An item, its TypeIDs 2 to 4, and the columns that set it apart. Every race
/// and both sexes may wear it unless they say otherwise.
const ITEMS: [(u32, [u32; 3], Columns); 21] = [
    (POTION, [3, 1, 1], &[(STACK, 50)]),
    (HAMMER, [3, 13, 7], &[(STACK, 50)]),
    (ARROWS, [3, 4, 1], &[(STACK, 250)]),
    (SWORD, [1, 6, 2], &[(REPAIRED, 1), (DURABILITY, 42)]),
    (OTHER_SWORD, [1, 6, 2], &[]),
    (SPEAR, [1, 6, 4], &[(TWO_HANDED, 1)]),
    (BOW, [1, 6, 6], &[(TWO_HANDED, 1)]),
    (SHIELD, [1, 4, 1], &[]),
    (HELMET, [1, 3, 1], &[(DEFENCE, 100)]),
    (OTHER_HELMET, [1, 2, 1], &[(DEFENCE, 200)]),
    (GARMENT, [1, 1, 3], &[]),
    (RING, [1, 5, 3], &[]),
    (FOR_MEN, [1, 3, 1], &[(SEX, 1)]),
    (
        FOR_LEVEL_11,
        [1, 6, 2],
        &[(LEVEL_KIND, 1), (LEVEL_KIND + 1, 11)],
    ),
    (FOR_EUROPEANS, [1, 6, 2], &[(RACE, 1)]),
    (
        FOR_ROGUES_OR_CLERICS,
        [1, 6, 2],
        &[
            (LEVEL_KIND, 0x203),
            (LEVEL_KIND + 1, 5),
            (LEVEL_KIND + 2, 0x206),
            (LEVEL_KIND + 3, 5),
        ],
    ),
    (DRESS, [1, 13, 2], &[(CHILD_ITEM_COUNT, 1)]),
    (PLAIN_DRESS, [1, 13, 2], &[]),
    (WINGS, [1, 13, 3], &[]),
    (FLAG, [1, 13, 4], &[]),
    (HAT_FOR_MEN, [1, 13, 1], &[(SEX, 1)]),
];

fn item(slot: u8, ref_id: u32, count: u16) -> Item {
    Item::new(slot, ref_id, count)
}

/// Hero of level 10, whose model is a Chinese woman's, and Kiro beside her.
struct Scene {
    world: World,
    hero: SessionId,
    uid: u32,
    kiro: SessionId,
}

impl Scene {
    /// Hero wears `equipment` and has `bag` in her bag, whose slots end before
    /// `size`.
    fn new(size: u8, equipment: Vec<Item>, bag: Vec<Item>) -> Scene {
        Scene::within(RefData::default(), |_| {}, size, equipment, bag)
    }

    /// [`Scene::new`] with what else is in `refdata`, and what `extra` registers.
    fn within(
        mut refdata: RefData,
        extra: impl FnOnce(&mut Registrar),
        size: u8,
        equipment: Vec<Item>,
        bag: Vec<Item>,
    ) -> Scene {
        for (id, [group, family, part], columns) in ITEMS {
            let mut row = vec![0; 160];
            (row[1], row[9], row[10]) = (id, 3, group);
            (row[11], row[12]) = (family, part);
            (row[RACE], row[SEX], row[STACK]) = (3, 2, 1);
            for (column, value) in columns {
                row[*column] = *value;
            }
            let row: Vec<String> = row.iter().map(u32::to_string).collect();
            refdata.add_items(&row.join("\t")).unwrap();
        }
        let hero = Character {
            equipment,
            bag,
            inventory_size: size,
            ..character("Hero", 969.0, 1369.0)
        };
        let kiro = character("Kiro", 979.0, 1369.0);
        let (world, entered) = shard(refdata, extra, vec![hero, kiro]);
        Scene {
            world,
            hero: entered[0].0,
            uid: entered[0].1,
            kiro: entered[1].0,
        }
    }

    /// Hero's client asks to move `amount` from `source` to `target`; what it
    /// is sent.
    fn ask(&mut self, source: u8, target: u8, amount: u16) -> Vec<(u16, Vec<u8>)> {
        let request = InventoryMoveRequest {
            source,
            target,
            amount,
        };
        let request = InventoryOperationRequest::Move(request);
        send(&mut self.world, self.hero, request);
        frames(&mut self.world, self.hero)
    }

    /// The answer to it, a 0xB034 and always the last frame.
    fn moved(&mut self, source: u8, target: u8, amount: u16) -> Vec<u8> {
        let (opcode, body) = self.ask(source, target, amount).pop().expect("an answer");
        assert_eq!(opcode, 0xB034);
        body
    }

    /// Everything Hero has, by slot.
    fn inventory(&self) -> Vec<Item> {
        let c = &self.world.player(self.uid).unwrap().character;
        let mut items = [&c.equipment[..], &c.bag[..]].concat();
        items.sort_by_key(|item| item.slot);
        unnumbered(&items)
    }
}
