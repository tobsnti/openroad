//! Silk and what it buys, in-process.

use bytes::Bytes;
use packets::agent::inventory::{InventoryOperationResponse, InventoryOperationResult};
use packets::agent::prelude::{
    InventoryOperationRequest, MallBuyRequest, SilkHistoryRequest, SilkHistoryResponse, SilkUpdate,
};

use super::api::grant;
use super::silk::Silk;
use crate::features::combat::api::kill;
use crate::features::testing::client::refusal;
use crate::features::testing::{
    character, enter, frames, item_log, on_store, row, send, shard, unnumbered, wire,
};
use crate::persist::rows::Value;
use crate::refdata::RefData;
use crate::store::{Character, Item, BAG_START};
use crate::world::{SessionId, World};

const CHAT: u32 = 1;
const SCROLL: u32 = 2;

/// The mall's group with two of its shops. The second one sells packages of eleven
/// global chats for 20 silk, scrolls for 3 each, and a pine that it sold in one
/// winter alone.
fn refdata() -> RefData {
    let mut refdata = RefData::default();
    for (id, code) in [("1", "CHAT"), ("2", "SCROLL"), ("3", "PINE")] {
        let item = [(1, id), (2, code), (9, "3"), (10, "3"), (57, "50")];
        refdata.add_items(&row(161, &item)).unwrap();
    }
    let group = "1\t15\t1051\tGROUP_MALL\txxx";
    let shops = "1\t15\tGROUP_MALL\tMALL_ARCHEMY\n1\t15\tGROUP_MALL\tMALL_CONSUME";
    refdata
        .add_shops([
            group,
            shops,
            "1\t15\tMALL_CONSUME\tPAGE",
            "1\t15\t1\tTAB\tPAGE\tSN_TAB",
            "1\t15\tTAB\tCHATS\t0\n1\t15\tTAB\tSCROLLS\t1\n1\t15\tTAB\tPINES\t2",
            "1\t15\tCHATS\tCHAT\t0\t0\t11\n1\t15\tSCROLLS\tSCROLL\t0\t0\t0\n\
             1\t15\tPINES\tPINE\t0\t0\t1",
            "1\t15\tCHATS\t2\t0\t20\n1\t15\tSCROLLS\t2\t0\t3\n1\t15\tPINES\t2\t0\t2",
        ])
        .unwrap();
    let period = "1\t15\tGROUP_MALL\tPINES\t2010-12-26 10:00:00\t2011-01-30 10:00:00\t0";
    refdata.add_mall([group, shops, "", period]).unwrap();
    refdata
}

/// Hero with `silk` on his account and `room` slots in his bag.
fn hero(silk: [u32; 3], room: u8) -> (World, SessionId, u32) {
    let hero = Character {
        inventory_size: BAG_START + room,
        ..character("Hero", 969.0, 1419.0)
    };
    let (mut world, cast) = shard(refdata(), |_| {}, vec![hero]);
    let (session, uid) = cast[0];
    world.act(|world| assert!(grant(world, uid, silk)));
    frames(&mut world, session);
    (world, session, uid)
}

/// `quantity` of the package in `slot` of the shop that sells something.
fn package(slot: u8, package: &str, quantity: u16) -> MallBuyRequest {
    MallBuyRequest {
        group: 1051,
        shop: 1,
        tab: 0,
        slot,
        package: package.to_owned(),
        quantity,
        points: 0,
        package_id: 0,
    }
}

fn buy(world: &mut World, session: SessionId, request: MallBuyRequest) -> Vec<(u16, Vec<u8>)> {
    let request = InventoryOperationRequest::BuyFromMall(request);
    send(world, session, request);
    frames(world, session)
}

fn balance(own: u32, gift: u32, point: u32) -> (u16, Vec<u8>) {
    wire(SilkUpdate { own, gift, point })
}

/// The balance comes before the answer [F OpenVSRO, e404152d5]. Each package of
/// chats is a stack of its own, and three scrolls are one.
#[test]
fn silk_buys_packages() {
    let (mut world, session, uid) = hero([50, 7, 0], 9);
    let bought = |slot, destinations: &[u8], quantity| {
        wire(InventoryOperationResponse {
            result: 1,
            operation: Some(InventoryOperationResult::BuyFromMall {
                group: 1051,
                shop: 1,
                tab: 0,
                slot,
                destinations: destinations.to_vec(),
                quantity,
            }),
            error: None,
        })
    };
    let told = buy(&mut world, session, package(0, "CHATS", 2));
    assert_eq!(told, [balance(10, 7, 0), bought(0, &[13, 14], 2)]);
    let told = buy(&mut world, session, package(1, "SCROLLS", 3));
    assert_eq!(told, [balance(1, 7, 0), bought(1, &[15], 3)]);
    let bag = &world.player(uid).unwrap().character.bag;
    let lies = [
        Item::new(13, CHAT, 11),
        Item::new(14, CHAT, 11),
        Item::new(15, SCROLL, 3),
    ];
    assert_eq!(unnumbered(bag), lies);
    let lines = bag.iter().map(|item| {
        let (ref_id, count) = (item.ref_id.into(), item.count.into());
        [35, 1, 0, item.serial, ref_id, count].map(Value::from)
    });
    let lines: Vec<_> = lines.map(Vec::from).collect();
    assert_eq!(item_log(world), lines);
}

/// A buy is refused for the first of its reasons, and nothing is paid
/// [F OpenVSRO, e404152d5]. The bag has room for one thing.
#[test]
fn a_buy_is_refused_for_the_first_of_its_reasons() {
    let (mut world, session, uid) = hero([19, 1000, 1000], 1);
    let chats = |quantity| package(0, "CHATS", quantity);
    let cases = [
        (
            MallBuyRequest {
                group: 1,
                ..chats(9)
            },
            2,
        ),
        (
            MallBuyRequest {
                shop: 0,
                ..chats(9)
            },
            2,
        ),
        (MallBuyRequest { tab: 1, ..chats(0) }, 0x1806),
        (package(3, "CHATS", 0), 2),
        (package(3, "CHATS", 9), 0x1809),
        (package(0, "SCROLLS", 9), 0x18AB),
        (chats(6), 2),
        (package(1, "SCROLLS", 51), 2),
        (chats(5), 0x1807),
        (package(2, "PINES", 1), 0x18AA),
        (
            MallBuyRequest {
                points: 20,
                ..chats(1)
            },
            2,
        ),
        (chats(1), 0x1880),
    ];
    for (request, code) in cases {
        let told = buy(&mut world, session, request.clone());
        assert_eq!(told, [(0xB034, refusal(code))], "{request:?}");
    }
    assert!(world.player(uid).unwrap().character.bag.is_empty());
}

/// Who is dead does nothing else with the inventory [F OpenVSRO, e404152d5].
#[test]
fn the_dead_buy_too() {
    let (mut world, session, uid) = hero([3, 0, 0], 1);
    world.act(|world| assert!(kill(world, uid)));
    frames(&mut world, session);
    buy(&mut world, session, package(1, "SCROLLS", 1));
    assert_eq!(world.player(uid).unwrap().character.bag.len(), 1);
}

/// Of each kind of silk that comes the client is told how much, and then what the
/// account has. A server that starts later on the same store knows all of it.
#[test]
fn granted_silk_outlives_the_server() {
    let hero = character("Hero", 969.0, 1419.0);
    let (mut world, cast) = shard(refdata(), |_| {}, vec![hero]);
    let (session, uid) = cast[0];
    world.act(|world| {
        assert!(!grant(world, 0, [1, 1, 1]));
        assert!(grant(world, uid, [500, 0, 0]));
        assert!(grant(world, uid, [30, 6, 4]));
    });
    let notice = |body: [u8; 6]| (0x3154, body.to_vec());
    let told = [
        notice([2, 0, 244, 1, 0, 0]),
        balance(500, 0, 0),
        notice([2, 0, 30, 0, 0, 0]),
        notice([1, 1, 6, 0, 0, 0]),
        notice([4, 2, 4, 0, 0, 0]),
        balance(530, 6, 4),
    ];
    assert_eq!(frames(&mut world, session), told);

    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (session, _) = enter(&mut world, "Hero");
    assert!(frames(&mut world, session).contains(&balance(530, 6, 4)));
    assert_eq!(world.state::<Silk>().grants.iter().count(), 4);
}

/// The first list has the account's own silk, the second its gift silk.
#[test]
fn the_history_goes_back_as_far_as_it_is_asked() {
    let (mut world, session, uid) = hero([500, 6, 0], 1);
    world.act(|world| {
        assert!(grant(world, uid, [30, 0, 0]));
        let week = 7 * 24 * 60 * 60;
        let first = world.state_mut::<Silk>().grants.get_mut(1).unwrap();
        first.at -= week + 1;
    });
    frames(&mut world, session);
    let mut asked = |list, period| {
        send(&mut world, session, SilkHistoryRequest { list, period });
        let answers = frames(&mut world, session).into_iter();
        let entries = answers.map(|(opcode, body)| {
            assert_eq!(opcode, 0xB11A);
            let answer = SilkHistoryResponse::try_from(Bytes::from(body)).unwrap();
            assert_eq!((answer.list, answer.result), (list, 0));
            answer.entries
        });
        let amounts = entries.map(|entries| entries.iter().map(|entry| entry.amount).collect());
        amounts.collect::<Vec<Vec<u32>>>()
    };
    assert_eq!(asked(1, 2), [vec![30]]);
    assert_eq!(asked(1, 3), [vec![30, 500]]);
    assert_eq!(asked(2, 1), [vec![6]]);
    assert!(asked(1, SilkHistoryRequest::CANCEL).is_empty());
}
