//! Buying at an NPC's store.

use packets::agent::prelude::{
    InventoryOperationRequest, SelectEntityRequest, StoreBuyRequest, TokenBuyRequest,
};

use super::{npc, npc_row};
use crate::features::testing::{character, frames, opcodes, row, send, shard, unnumbered};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// The keeper of the warehouse in Jangan, who has the honour store.
const KEEPER: u32 = 2013;
const BLADE: u32 = 107;
/// Of which a slot holds 50.
const HERB: u32 = 5;
const COIN: u32 = 25834;

/// Where the keeper sells the blade for arena coins and for gold alone, and the herb.
const BLADES_FOR_COINS: u8 = 3;
const BLADES: u8 = 4;
const HERBS: u8 = 5;

/// The keeper sells one blade in five packages, by the flag of what each costs
/// besides 2,700,000 gold: 1000 honour points, as the honour blade does
/// (refpricepolicyofitem.txt:9 and 10), as many guild points, 3 tokens or 3 arena
/// coins, and a price of 0, of which a vSRO server's own table is full
/// (`docs/formats/shops.md`). A herb costs 9 gold.
fn refdata() -> RefData {
    let mut refdata = RefData::default();
    let keeper = npc_row(KEEPER, "NPC_CH_WAREHOUSE_M", "xxx");
    refdata.add_characters(&keeper).unwrap();
    refdata
        .add_npcs("2013\t25000\t990.0\t0.0\t1419.0\r\n")
        .unwrap();
    let blade = [(1, "107"), (2, "BLADE"), (9, "3"), (10, "1"), (57, "1")];
    let herb = [(1, "5"), (2, "HERB"), (9, "3"), (10, "3"), (57, "50")];
    let coin = [
        (1, "25834"),
        (2, "ITEM_ETC_ARENA_COIN"),
        (9, "3"),
        (10, "3"),
        (57, "200"),
    ];
    for item in [blade, herb, coin] {
        refdata.add_items(&row(161, &item)).unwrap();
    }
    let packages = |line: fn(usize, u32, u32) -> String, herb: &str| {
        let costs = [(32, 1000), (8, 1000), (64, 3), (1024, 3), (4, 0)];
        let costs = costs.into_iter().enumerate();
        let blades = costs.map(|(slot, (flag, price))| line(slot, flag, price));
        blades.chain([herb.into()]).collect::<Vec<_>>().join("\n")
    };
    refdata
        .add_shops([
            "1\t15\t1\tGROUP\tNPC_CH_WAREHOUSE_M",
            "1\t15\tGROUP\tSTORE",
            "1\t15\tSTORE\tPAGE",
            "1\t15\t1\tTAB\tPAGE\tSN_TAB",
            &packages(
                |slot, flag, _| format!("1\t15\tTAB\tBLADE_{flag}\t{slot}"),
                "1\t15\tTAB\tHERBS\t5",
            ),
            &packages(
                |_, flag, _| format!("1\t15\tBLADE_{flag}\tBLADE\t0\t0\t115"),
                "1\t15\tHERBS\tHERB\t0\t0\t0",
            ),
            &packages(
                |_, flag, price| {
                    let gold = format!("1\t15\tBLADE_{flag}\t1\t0\t2700000");
                    format!("{gold}\n1\t15\tBLADE_{flag}\t{flag}\t0\t{price}")
                },
                "1\t15\tHERBS\t1\t0\t9",
            ),
        ])
        .unwrap();
    refdata
}

struct Scene {
    world: World,
    s: SessionId,
    uid: u32,
    keeper: u32,
}

impl Scene {
    /// Hero with `gold`, `bag` and `room` slots for it, at the keeper.
    fn new(gold: u64, bag: Vec<Item>, room: u8) -> Scene {
        let hero = Character {
            gold,
            bag,
            inventory_size: 13 + room,
            ..character("Hero", 969.0, 1419.0)
        };
        let (world, cast) = shard(refdata(), |_| {}, vec![hero]);
        Scene {
            keeper: npc(&world, KEEPER),
            world,
            s: cast[0].0,
            uid: cast[0].1,
        }
    }

    fn select(&mut self) {
        let unique_id = self.keeper;
        send(&mut self.world, self.s, SelectEntityRequest { unique_id });
        frames(&mut self.world, self.s);
    }

    fn buy(&mut self, tab: u8, slot: u8, quantity: u16) -> Vec<(u16, Vec<u8>)> {
        self.ask(InventoryOperationRequest::Buy, tab, slot, quantity)
    }

    fn buy_for_tokens(&mut self, slot: u8, quantity: u16) -> Vec<(u16, Vec<u8>)> {
        let buy = |buy| InventoryOperationRequest::BuyForTokens(TokenBuyRequest(buy));
        self.ask(buy, 0, slot, quantity)
    }

    fn ask(
        &mut self,
        buy: fn(StoreBuyRequest) -> InventoryOperationRequest,
        tab: u8,
        slot: u8,
        quantity: u16,
    ) -> Vec<(u16, Vec<u8>)> {
        let request = buy(StoreBuyRequest {
            tab,
            slot,
            quantity,
            npc_unique_id: self.keeper,
        });
        send(&mut self.world, self.s, request);
        frames(&mut self.world, self.s)
    }

    /// What Hero has: his gold and his bag.
    fn has(&self) -> (u64, Vec<Item>) {
        let hero = &self.world.player(self.uid).unwrap().character;
        (hero.gold, unnumbered(&hero.bag))
    }
}

fn refused(code: u16) -> [(u16, Vec<u8>); 1] {
    let [low, high] = code.to_le_bytes();
    [(0xB034, vec![2, low, high])]
}

/// A buy is refused for the first of its reasons in the original's order
/// [F OpenVSRO, e404152d5]. The bag has room for one thing, and that counts
/// ahead of the gold, which is enough for no blade. The first one costs honour
/// points as well, which count behind the gold.
#[test]
fn a_buy_is_refused_for_the_first_of_its_reasons() {
    let mut scene = Scene::new(100, vec![], 1);
    assert_eq!(scene.buy(1, 9, 0), refused(0x1829));
    assert_eq!(scene.buy(1, 9, 1), refused(0x1C0D), "nobody is selected");
    scene.select();
    for (tab, slot, quantity, code) in [
        (1, 9, 1, 0x1806),
        (0, 9, 1, 0x1809),
        (0, HERBS, 51, 2),
        (0, BLADES, 6, 2),
        (0, BLADES, 5, 0x1807),
        (0, 0, 1, 0x180F),
    ] {
        let buy = scene.buy(tab, slot, quantity);
        assert_eq!(buy, refused(code), "{quantity} of tab {tab}, slot {slot}");
    }
    assert_eq!(scene.has(), (100, vec![]));
}

/// Herbs come as a stack of their own, though the one in the bag has room for
/// them, and blades one by one, each into the first free slot.
#[test]
fn a_stack_comes_whole_and_blades_come_one_by_one() {
    let bag = vec![Item::new(13, HERB, 10), Item::one(15, BLADE)];
    let mut scene = Scene::new(6_000_000, bag.clone(), 10);
    scene.select();
    let herbs = scene.buy(0, HERBS, 20);
    let blades = scene.buy(0, BLADES, 2);
    assert_eq!(opcodes(&herbs), [0x304E, 0xB034]);
    assert_eq!(herbs[1].1, [1, 8, 0, HERBS, 1, 14, 20, 0, 0, 0, 0, 0]);
    let bought = [&[1, 8, 0, BLADES, 2, 16, 17, 2, 0], &[0; 8][..]].concat();
    assert_eq!(blades[1].1, bought);
    let new = [
        Item::new(14, HERB, 20),
        Item::one(16, BLADE),
        Item::one(17, BLADE),
    ];
    assert_eq!(scene.has(), (599_820, [bag, new.to_vec()].concat()));
}

/// Who has the gold but too little of what else a good costs is refused with the
/// original's code for what is missing [F OpenVSRO, e404152d5], and keeps gold and
/// bag.
#[test]
fn who_has_the_gold_is_told_what_else_a_good_costs() {
    let bag = vec![Item::new(13, COIN, 2)];
    let mut scene = Scene::new(3_000_000, bag.clone(), 2);
    scene.select();
    for (slot, code) in [(0, 0x18D4), (1, 0x18C4)] {
        assert_eq!(scene.buy(0, slot, 1), refused(code), "slot {slot}");
    }
    for (slot, code) in [(2, 0x184A), (BLADES_FOR_COINS, 0x184D)] {
        let buy = scene.buy_for_tokens(slot, 1);
        assert_eq!(buy, refused(code), "slot {slot}");
    }
    assert_eq!(scene.has(), (3_000_000, bag));
}

/// Arena coins are taken from the lowest slot on, and the answer tells what is left
/// of each of their stacks. The blades lie in slots that were free before: the first
/// stack of coins is gone only after them [F OpenVSRO, e404152d5].
#[test]
fn a_good_for_coins_takes_them_out_of_the_bag() {
    let bag = vec![Item::new(15, COIN, 5), Item::new(13, COIN, 4)];
    let mut scene = Scene::new(6_000_000, bag, 10);
    scene.select();
    let blades = scene.buy_for_tokens(BLADES_FOR_COINS, 2);
    assert_eq!(opcodes(&blades), [0x304E, 0xB034]);
    let bought = [1, 43, 0, BLADES_FOR_COINS, 2, 14, 16, 2, 0];
    let left = [2, 13, 0, 0, 15, 3, 0];
    assert_eq!(blades[1].1, [&bought[..], &left, &[0; 8]].concat());
    let bag = vec![
        Item::new(15, COIN, 3),
        Item::one(14, BLADE),
        Item::one(16, BLADE),
    ];
    assert_eq!(scene.has(), (600_000, bag));
}

/// What costs tokens is bought with the operation for them alone, and nothing else
/// is [F OpenVSRO, e404152d5].
#[test]
fn tokens_have_a_buy_of_their_own() {
    let mut scene = Scene::new(6_000_000, vec![Item::new(13, COIN, 9)], 10);
    scene.select();
    assert_eq!(scene.buy(0, BLADES_FOR_COINS, 1), refused(2));
    assert_eq!(scene.buy_for_tokens(HERBS, 1), refused(2));
}
