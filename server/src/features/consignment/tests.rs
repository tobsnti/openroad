//! Hero leaves goods with the keeper of a warehouse, who is the merchant here, and
//! takes back what nobody bought.

mod market;
mod ticket;
mod traders;

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::consignment::{
    consignment_state, ConsignedGood, ConsignmentChange, ConsignmentListRequest,
    ConsignmentListResponse, ConsignmentOffer, ConsignmentRegisterRequest,
    ConsignmentRegisterResponse, ConsignmentUnregisterRequest, ConsignmentUnregisterResponse,
    ConsignmentUpdate, GoodItem, RegisteredGood,
};
use packets::Packet;

use super::goods::{in_days, Good, Goods};
use crate::clock::unix_now;
use crate::features::testing::scene::{
    item, itemdata, BLADE, BOLTS, POTION, RARE_BLADE, TRADE_GOOD,
};
use crate::features::testing::{
    character, choosing, enter, frames, item_log, join, note_items, npc, npc_row, on_store,
    opcodes, pet_is_out, pet_rows, row, send, shard, steps, unnumbered, wire, NotedItems,
};
use crate::held::held_item;
use crate::persist::rows::Value;
use crate::refdata::RefData;
use crate::store::{Character, Item, MemoryStore, BAG_START};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

type Frame = (u16, Vec<u8>);

const KEEPER: u32 = 2013;
/// An item of the item mall.
const MALL_ITEM: u32 = 7;
const PRICE: u64 = 1_000_000;
const MINUTE: u64 = 60 * STEPS_PER_SECOND;

fn refdata() -> RefData {
    let mut refdata = itemdata();
    let type_ids = [(9, "3"), (10, "3"), (11, "1"), (12, "1")];
    let mall_item = [&[(1, "7"), (7, "1"), (16, "1")][..], &type_ids].concat();
    refdata.add_items(&row(161, &mall_item)).unwrap();
    let models = [npc_row(KEEPER, "NPC_CH_WAREHOUSE_M"), pet_rows()];
    refdata.add_characters(&models.join("\n")).unwrap();
    let place = "2013\t25000\t990.0\t0.0\t1419.0";
    refdata.add_npcs(place).unwrap();
    refdata
}

/// Hero has 50000 gold, and three free slots in his bag.
fn hero() -> Character {
    Character {
        gold: 50_000,
        inventory_size: BAG_START + 8,
        equipment: vec![item(6, RARE_BLADE, 1)],
        bag: vec![
            item(13, POTION, 9),
            item(14, BLADE, 1),
            item(15, TRADE_GOOD, 1),
            item(16, MALL_ITEM, 1),
            item(17, BOLTS, 19),
        ],
        ..character("Hero", 969.0, 1419.0)
    }
}

/// A world in which Hero deals with the merchant.
fn dealing() -> (World, SessionId, u32) {
    let (mut world, cast) = shard(refdata(), note_items, vec![hero()]);
    let (session, uid) = cast[0];
    talk(&mut world, session);
    (world, session, uid)
}

fn talk(world: &mut World, session: SessionId) {
    let keeper = npc(world, KEEPER).to_le_bytes();
    world.receive(session, 0x7045, Bytes::copy_from_slice(&keeper));
    let option = [&keeper[..], &[0x23]].concat();
    world.receive(session, 0x7046, option.into());
}

/// All that the client is sent for `request`.
fn ask(world: &mut World, session: SessionId, request: impl Into<Packet>) -> Vec<Frame> {
    frames(world, session);
    send(world, session, request);
    frames(world, session)
}

fn offer(slot: u8, ref_id: u32, pieces: u32) -> ConsignmentOffer {
    ConsignmentOffer {
        slot,
        pieces,
        ref_id,
        kind: 0,
        price: PRICE,
    }
}

/// Hero leaves his blade as good 1 and his potions as good 2.
fn two_goods() -> ConsignmentRegisterRequest {
    let offers = vec![offer(14, BLADE, 1), offer(13, POTION, 9)];
    ConsignmentRegisterRequest { offers }
}

fn take_back(id: u32) -> ConsignmentUnregisterRequest {
    ConsignmentUnregisterRequest::One { id }
}

/// The answer that `goods` are back in the bag.
fn returned(world: &World, goods: &[(u32, Item)]) -> Frame {
    let record = |(id, item): &(u32, Item)| GoodItem {
        id: *id,
        item: held_item(item, world).unwrap(),
    };
    let goods: Vec<GoodItem> = goods.iter().map(record).collect();
    let answer = ConsignmentUnregisterResponse::returned(&goods, world.refdata().items());
    wire(answer.unwrap())
}

fn not_returned(code: u16) -> [Frame; 1] {
    [wire(ConsignmentUnregisterResponse::Refused { code })]
}

/// A blade that somebody of `account` left as good `id`.
fn blade(id: u32, account: u32, state: u8) -> Good {
    let held = Item {
        serial: 1000 + u64::from(id),
        ..item(0, BLADE, 1)
    };
    Good {
        account,
        seller: "Hero".to_owned(),
        ref_id: BLADE,
        pieces: 1,
        item: (state != consignment_state::SOLD).then_some(held),
        price: PRICE,
        deposit: 10_000,
        selling_fee: 30_000,
        state,
        ends: u32::MAX,
    }
}

fn is_there(world: &mut World, id: u32, good: Good) {
    world.state_mut::<Goods>().0.insert(id, good);
}

fn hero_of(world: &World, uid: u32) -> &Character {
    &world.player(uid).unwrap().character
}

/// The merchant takes the items and one of every hundred of their prices, and
/// the item log has a line of each.
#[test]
fn the_merchant_takes_the_items_and_the_deposit() {
    let (mut world, session, uid) = dealing();
    let answer = ask(&mut world, session, two_goods());
    assert_eq!(opcodes(&answer), [0x304E, 0xB508]);
    let goods = world.state::<Goods>().of(1);
    let (serials, ends): (Vec<u64>, Vec<u32>) = goods
        .map(|(_, good)| (good.item.unwrap().serial, good.ends))
        .unzip();
    assert!(ends.iter().all(|ends| in_days(3) - ends < 60));
    let told = |id: u32, slot, ref_id| RegisteredGood {
        slot,
        state: consignment_state::FOR_SALE,
        id,
        ref_id,
        deposit: 10_000,
        selling_fee: 30_000,
        ends: ends[0],
    };
    let goods = vec![told(1, 14, BLADE), told(2, 13, POTION)];
    let expected = wire(ConsignmentRegisterResponse::Registered { goods });
    assert_eq!(answer[1], expected);

    let player = hero_of(&world, uid);
    let kept = (player.gold, unnumbered(&player.bag));
    assert_eq!(kept, (30_000, hero().bag[2..].to_vec()));
    let hero = u64::from(player.id);
    let noted = &world.state::<NotedItems>().0;
    assert_eq!(noted[..], [(BLADE, -1), (POTION, -9)]);
    let lines = [
        [0x2B, hero, 0, 0, 0, 20_000],
        [0xA3, hero, 0, serials[0], BLADE.into(), 1],
        [0xA3, hero, 0, serials[1], POTION.into(), 9],
    ];
    let lines = lines.map(|line: [u64; 6]| line.map(Value::from).to_vec());
    assert_eq!(item_log(world), lines);
}

/// Kiro, of the same account, finds Hero's goods on a later server, and takes the
/// blade back.
#[test]
fn the_goods_belong_to_the_account_on_a_later_server_too() {
    let mut store = MemoryStore::default();
    let kiro = character("Kiro", 969.0, 1419.0);
    store.add_account("Hero", "", vec![hero(), kiro]);
    let mut world = on_store(Arc::new(store), refdata(), |_| {});
    let (session, _) = enter(&mut world, "Hero");
    talk(&mut world, session);
    ask(&mut world, session, two_goods());
    let left: Vec<Good> = world
        .state::<Goods>()
        .of(1)
        .map(|(_, good)| good.clone())
        .collect();

    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let session = choosing(&mut world, "Hero");
    join(&mut world, session, "Kiro");
    world.receive(session, 0x3012, Bytes::new());
    let entry = |id: u32, ref_id, pieces| ConsignedGood {
        id,
        state: consignment_state::FOR_SALE,
        ref_id,
        pieces,
        price: PRICE,
        deposit: 10_000,
        selling_fee: 30_000,
        ends: left[0].ends,
    };
    let goods = vec![entry(1, BLADE, 1), entry(2, POTION, 9)];
    let list = ask(&mut world, session, ConsignmentListRequest);
    assert_eq!(list, [wire(ConsignmentListResponse::Goods { goods })]);

    talk(&mut world, session);
    let answer = ask(&mut world, session, take_back(1));
    let held = Item {
        slot: 13,
        ..left[0].item.unwrap()
    };
    assert_eq!(answer, [returned(&world, &[(1, held)])]);
    let uid = world.uid(session).unwrap();
    assert_eq!(hero_of(&world, uid).bag, [held]);
}

/// Each thing that keeps an item from the merchant, in the original's order, and
/// one bad offer keeps all. Nothing is taken then.
#[test]
fn what_the_merchant_does_not_take_is_refused_with_its_code() {
    let (mut world, session, uid) = dealing();
    let priced = |price| ConsignmentOffer {
        price,
        ..offer(14, BLADE, 1)
    };
    let refused = |world: &mut World, offers: Vec<ConsignmentOffer>, code: u16| {
        let answer = ask(world, session, ConsignmentRegisterRequest { offers });
        let expected = wire(ConsignmentRegisterResponse::Refused { code });
        assert_eq!(answer, [expected], "{code:#06x}");
    };
    for (offers, code) in [
        (vec![], 2),
        (vec![offer(21, BLADE, 1)], 0x700F),
        (vec![offer(18, BLADE, 1)], 3),
        (vec![offer(14, POTION, 1)], 3),
        (vec![offer(16, MALL_ITEM, 1)], 0x700A),
        (vec![offer(15, TRADE_GOOD, 1)], 0x7010),
        (vec![offer(6, RARE_BLADE, 1)], 0x700C),
        (vec![priced(0)], 0x701C),
        (vec![priced(10_000_000_000)], 0x701C),
        (vec![offer(13, POTION, 8)], 0x7018),
        (vec![priced(PRICE), priced(PRICE)], 3),
        (vec![priced(5_000_100)], 0x7008),
        (vec![priced(PRICE), offer(13, POTION, 8)], 0x7018),
    ] {
        refused(&mut world, offers, code);
    }
    let player = hero_of(&world, uid);
    let kept = (player.gold, unnumbered(&player.bag));
    assert_eq!(kept, (50_000, hero().bag));

    for id in 101..110 {
        is_there(&mut world, id, blade(id, 1, consignment_state::SOLD));
    }
    refused(&mut world, two_goods().offers, 0x7017);
    pet_is_out(&mut world, uid, 14);
    refused(&mut world, vec![priced(PRICE)], 0x7022);
}

/// Without the merchant there is only the list.
#[test]
fn a_character_that_does_not_deal_with_the_merchant_is_refused() {
    let (mut world, cast) = shard(refdata(), |_| {}, vec![hero()]);
    let session = cast[0].0;
    is_there(&mut world, 1, blade(1, 1, consignment_state::EXPIRED));
    let code = 0x7009;
    let answer = ask(&mut world, session, two_goods());
    assert_eq!(
        answer,
        [wire(ConsignmentRegisterResponse::Refused { code })]
    );
    for request in [take_back(1), ConsignmentUnregisterRequest::AllExpired] {
        let answer = ask(&mut world, session, request);
        assert_eq!(answer, not_returned(code));
    }
}

/// Hero takes back what is still for sale. The deposit is lost. What is not his,
/// not there or sold he does not get, and nothing into a full bag.
#[test]
fn a_good_comes_back_without_its_deposit() {
    let (mut world, session, uid) = dealing();
    is_there(&mut world, 101, blade(101, 2, consignment_state::EXPIRED));
    is_there(&mut world, 102, blade(102, 1, consignment_state::SOLD));
    for (id, code) in [(100, 3), (101, 3), (102, 0x7020)] {
        let answer = ask(&mut world, session, take_back(id));
        assert_eq!(answer, not_returned(code), "good {id}");
    }

    ask(&mut world, session, two_goods());
    let hero = &mut world.player_mut(uid).unwrap().character;
    hero.inventory_size = BAG_START + 1;
    let potions = world.state::<Goods>().0.get(2).unwrap().item.unwrap();
    let potions = Item {
        slot: 13,
        ..potions
    };
    let answer = ask(&mut world, session, take_back(2));
    assert_eq!(answer, [returned(&world, &[(2, potions)])]);
    let answer = ask(&mut world, session, take_back(1));
    assert_eq!(answer, not_returned(0x700E));

    let hero = hero_of(&world, uid);
    assert_eq!((hero.gold, hero.bag.last()), (30_000, Some(&potions)));
    let hero = u64::from(hero.id);
    assert_eq!(world.state::<NotedItems>().0.last(), Some(&(POTION, 9)));
    let line = [0xA4, hero, 0, potions.serial, POTION.into(), 9];
    let line = line.map(Value::from).to_vec();
    assert_eq!(item_log(world).last(), Some(&line));
}

/// All that expired comes back at once, the oldest first, as far as the bag has
/// room.
#[test]
fn what_expired_comes_back_as_far_as_there_is_room() {
    let (mut world, session, uid) = dealing();
    let all = || ConsignmentUnregisterRequest::AllExpired;
    is_there(&mut world, 100, blade(100, 1, consignment_state::FOR_SALE));
    assert_eq!(ask(&mut world, session, all()), not_returned(0x701F));
    for id in 101..105 {
        is_there(&mut world, id, blade(id, 1, consignment_state::EXPIRED));
    }
    let answer = ask(&mut world, session, all());
    let held = |id: u32, slot| {
        let held = blade(id, 1, consignment_state::EXPIRED).item.unwrap();
        (id, Item { slot, ..held })
    };
    let goods = [held(101, 18), held(102, 19), held(103, 20)];
    assert_eq!(answer, [returned(&world, &goods)]);
    assert_eq!(hero_of(&world, uid).bag.len(), 8);
    assert_eq!(ask(&mut world, session, all()), not_returned(0x701F));
    let left = world.state::<Goods>().of(1).map(|(id, _)| id);
    assert_eq!(left.collect::<Vec<_>>(), [100, 104]);
}

/// What nobody bought in time waits 28 more days for the seller and is gone then.
/// His client hears of both.
#[test]
fn time_ends_the_sale_and_then_takes_the_good_away() {
    let (mut world, session, _) = dealing();
    ask(&mut world, session, two_goods());
    let news = |world: &mut World| {
        steps(world, MINUTE);
        let mut sent = frames(world, session);
        sent.retain(|(opcode, _)| *opcode == 0x350D);
        sent
    };
    assert_eq!(news(&mut world), []);
    for (state, days) in [
        (consignment_state::EXPIRED, 28),
        (consignment_state::GONE, 0),
    ] {
        let now = u32::try_from(unix_now()).unwrap();
        let good = world.state_mut::<Goods>().0.get_mut(1);
        good.unwrap().ends = now;
        let change = ConsignmentChange {
            id: 1,
            ref_id: BLADE,
            state,
            ends: now + days * 24 * 60 * 60,
        };
        let goods = vec![change];
        assert_eq!(news(&mut world), [wire(ConsignmentUpdate { goods })]);
    }
    let left = world.state::<Goods>().of(1).map(|(id, _)| id);
    assert_eq!(left.collect::<Vec<_>>(), [2]);
}

/// Each request is one order for the store, which it does whole or not at all:
/// whenever the server stops, an item is in the bag or with the merchant, and the
/// deposits are paid for goods that are there.
#[test]
fn the_store_has_all_of_a_request_or_nothing() {
    let (mut world, session, _) = dealing();
    let store = world.take_store();
    // What the next server finds if this one stops now: the gold, what is in the bag
    // and what is with the merchant.
    let stored = || {
        let mut next = on_store(store.clone(), refdata(), |_| {});
        let (_, uid) = enter(&mut next, "Hero");
        let hero = hero_of(&next, uid);
        let mut bag: Vec<u32> = hero.bag.iter().map(|item| item.ref_id).collect();
        bag.sort_unstable();
        let goods = next.state::<Goods>().0.iter();
        let goods = goods.map(|(_, good)| good.item.unwrap().ref_id);
        (hero.gold, bag, goods.collect::<Vec<_>>())
    };
    let mut before = (
        50_000,
        vec![POTION, MALL_ITEM, BLADE, TRADE_GOOD, BOLTS],
        vec![],
    );
    let left = (
        30_000,
        vec![MALL_ITEM, TRADE_GOOD, BOLTS],
        vec![BLADE, POTION],
    );
    let back = (
        30_000,
        vec![MALL_ITEM, BLADE, TRADE_GOOD, BOLTS],
        vec![POTION],
    );
    for ((opcode, body), after) in [(wire(two_goods()), left), (wire(take_back(1)), back)] {
        world.receive(session, opcode, body.into());
        let orders = world.take_orders();
        assert_eq!((orders.len(), stored()), (1, before));
        for order in orders {
            order.run(&*store).unwrap();
        }
        assert_eq!(stored(), after);
        before = after;
    }
}
