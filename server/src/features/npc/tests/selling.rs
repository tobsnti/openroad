//! Selling at the potion merchant and buying back.

use packets::agent::prelude::{
    InventoryOperationRequest, SelectEntityRequest, StoreBuyBackRequest, StoreSellRequest,
};

use super::{npc, npc_row, open_store};
use crate::features::testing::{
    character, frames, note_items, pet_is_out, pet_rows, send, shard, teleport, unnumbered,
    NotedItems,
};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// A herb of which a slot holds 50, a sword, and a thing that no store takes.
const HERB: u32 = 5;
const SWORD: u32 = 107;
const KEEPSAKE: u32 = 200;

struct Scene {
    world: World,
    s: SessionId,
    uid: u32,
    merchant: u32,
}

impl Scene {
    /// Hero with 1000 gold and `bag` in a bag of five slots, at the potion
    /// merchant, whom his client selected.
    fn new(bag: Vec<Item>) -> Scene {
        let mut refdata = RefData::default();
        let merchant = npc_row(2005, "NPC_CH_POTION", "xxx");
        refdata.add_characters(&merchant).unwrap();
        refdata.add_characters(&pet_rows()).unwrap();
        open_store(&mut refdata, "NPC_CH_POTION");
        refdata
            .add_npcs("2005\t25000\t990.0\t0.0\t1419.0\r\n")
            .unwrap();
        for (id, group, most, sells, price) in [
            (HERB, 3, 50, 1, 9),
            (SWORD, 1, 1, 1, 427),
            (KEEPSAKE, 3, 1, 0, 9),
        ] {
            let mut row = vec![0; 161];
            (row[1], row[9], row[10], row[11], row[12]) = (id, 3, group, 9, 1);
            (row[17], row[31], row[57]) = (sells, price, most);
            let row: Vec<String> = row.iter().map(u32::to_string).collect();
            refdata.add_items(&row.join("\t")).unwrap();
        }
        let hero = Character {
            gold: 1000,
            bag,
            inventory_size: 18,
            ..character("Hero", 969.0, 1419.0)
        };
        let (world, cast) = shard(refdata, note_items, vec![hero]);
        let mut scene = Scene {
            merchant: npc(&world, 2005),
            world,
            s: cast[0].0,
            uid: cast[0].1,
        };
        scene.select();
        scene
    }

    fn select(&mut self) {
        let unique_id = self.merchant;
        send(&mut self.world, self.s, SelectEntityRequest { unique_id });
        frames(&mut self.world, self.s);
    }

    fn sell(&mut self, slot: u8, quantity: u16) -> Vec<(u16, Vec<u8>)> {
        let request = StoreSellRequest {
            slot,
            quantity,
            npc_unique_id: self.merchant,
        };
        let request = InventoryOperationRequest::Sell(request);
        send(&mut self.world, self.s, request);
        frames(&mut self.world, self.s)
    }

    fn buy_back(&mut self, index: u8) -> Vec<(u16, Vec<u8>)> {
        let npc_unique_id = self.merchant;
        let request = StoreBuyBackRequest {
            npc_unique_id,
            index,
        };
        send(&mut self.world, self.s, request);
        frames(&mut self.world, self.s)
    }

    fn character(&mut self) -> &mut Character {
        &mut self.world.player_mut(self.uid).unwrap().character
    }

    fn bag(&self) -> &[Item] {
        &self.world.player(self.uid).unwrap().character.bag
    }
}

fn herbs(slot: u8, count: u16) -> Item {
    Item::new(slot, HERB, count)
}

/// 0x304E with `amount`.
fn gold(amount: u64) -> (u16, Vec<u8>) {
    (0x304E, [&[1], &amount.to_le_bytes()[..], &[0]].concat())
}

fn refused(opcode: u16, code: u16) -> [(u16, Vec<u8>); 1] {
    let [low, high] = code.to_le_bytes();
    [(opcode, vec![2, low, high])]
}

/// Ten of forty herbs bring ten times their price: the new gold, then the
/// answer, as the vSRO server's sale (2026-08-11, `0xb034.log:5`). They come
/// back for the same gold to the first free slot, and not to the stack, as an
/// item with a number of its own. The modules hear of both.
#[test]
fn what_is_sold_can_be_bought_back() {
    let mut hero = Scene::new(vec![herbs(13, 40)]);
    let npc = hero.merchant.to_le_bytes();
    let sold = [&[1, 9, 13, 10, 0], &npc[..], &[1]].concat();
    assert_eq!(hero.sell(13, 10), [gold(1090), (0xB034, sold)]);
    assert_eq!(unnumbered(hero.bag()), [herbs(13, 30)]);
    let back = vec![1, 34, 14, 0, 10, 0];
    assert_eq!(hero.buy_back(0), [gold(1000), (0xB034, back)]);
    assert_eq!(unnumbered(hero.bag()), [herbs(13, 30), herbs(14, 10)]);
    assert_eq!([0, 1].map(|n| hero.bag()[n].serial), [1, 2]);
    assert_eq!(hero.buy_back(0), refused(0xB168, 0x18D3));
    let noted = &hero.world.state::<NotedItems>().0;
    assert_eq!(noted, &[(HERB, -10), (HERB, 10)]);
}

/// The list keeps the last five, and a teleport does not end it. The first of
/// six sales is gone; the second is the oldest then, and the others move up
/// when it is bought back.
#[test]
fn the_last_five_sales_can_be_bought_back() {
    let mut hero = Scene::new(vec![herbs(13, 50)]);
    let numbers = (1..=6).map(|n| hero.sell(13, n)[1].1[9]);
    assert_eq!(numbers.collect::<Vec<_>>(), [1, 2, 3, 4, 5, 5]);
    hero.uid = teleport(&mut hero.world, hero.s, 969.0, 1419.0);
    frames(&mut hero.world, hero.s);
    hero.select();
    let mut count = |index| hero.buy_back(index)[1].1[4];
    assert_eq!([count(0), count(0), count(2)], [2, 3, 6]);
}

/// The refusals of a sale and of buying back, with the original's codes.
#[test]
fn a_sale_that_cannot_be_is_refused_with_its_code() {
    let (keepsake, caller) = (Item::one(14, KEEPSAKE), Item::one(16, SWORD));
    let mut hero = Scene::new(vec![herbs(13, 40), keepsake, caller]);
    pet_is_out(&mut hero.world, hero.uid, 16);
    for (slot, quantity, code) in [
        (13, 0, 0x1829),
        (6, 1, 0x183F),
        (18, 1, 0x1806),
        (15, 1, 0x1809),
        (16, 1, 0x18B7),
        (14, 1, 0x183B),
        (13, 51, 0x1815),
        (13, 41, 0x1814),
    ] {
        let answer = hero.sell(slot, quantity);
        assert_eq!(answer, refused(0xB034, code), "{quantity} of {slot}");
    }
    assert_eq!(unnumbered(hero.bag()), [herbs(13, 40), keepsake, caller]);

    hero.sell(13, 40);
    hero.character().gold = 359;
    assert_eq!(hero.buy_back(0), refused(0xB168, 0x180F));
    hero.character().gold = 360;
    hero.character().bag = (13..18).map(|slot| herbs(slot, 1)).collect();
    assert_eq!(hero.buy_back(0), refused(0xB168, 0x1807));
}

/// He deals only with the NPC he selected last, near him: any other is refused
/// before his bag is looked at.
#[test]
fn the_merchant_must_be_selected_and_near() {
    let mut hero = Scene::new(vec![]);
    let known = hero.merchant;
    hero.merchant = 9999;
    assert_eq!(hero.sell(13, 1), refused(0xB034, 0));
    hero.merchant = known;
    assert_eq!(hero.sell(13, 1), refused(0xB034, 0x1809));
    hero.world.select(hero.s, hero.uid);
    assert_eq!(hero.sell(13, 1), refused(0xB034, 0x1C0D));
    assert_eq!(hero.buy_back(0), refused(0xB168, 0x1C0D));
    hero.character().position.x = 689.0;
    assert_eq!(hero.sell(13, 1), refused(0xB034, 4));
}
