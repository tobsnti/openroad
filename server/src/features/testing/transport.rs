//! A transport for tests, and the scroll that calls it.

use packets::agent::pet::PetMountRequest;

use super::scene::TRADE_GOOD;
use super::{frames, row, send};
use crate::outfit::SUIT_SLOT;
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{SessionId, World};

/// COS_T_COW1 of the user's data, a rare one: it walks 24 and runs 36 units a second, and
/// a stable gives 1080 gold for it. Of its 71,000 HP the tests need no more than 1,000.
pub(crate) const COW: u32 = 3915;
/// ITEM_COS_T_COW1, which is for characters of level 60 there and for any here.
pub(crate) const COW_SCROLL: u32 = 3906;

/// The suits of the traders, the thieves and the hunters. A character needs one of the
/// first two for a transport.
pub(crate) const SUITS: [u32; 3] = [201, 202, 203];

pub(crate) fn add_suits(refdata: &mut RefData) {
    for (suit, job) in SUITS.into_iter().zip(["1", "2", "3"]) {
        let type_ids = [(9, "3"), (10, "1"), (11, "7"), (12, job)];
        let suit = suit.to_string();
        let suit = [&[(1, &*suit)][..], &type_ids].concat();
        refdata.add_items(&row(161, &suit)).unwrap();
    }
}

/// Adds these all to `refdata`, with a bag of `slots` slots for an owner of level 10 or 20.
pub(crate) fn add_transport(refdata: &mut RefData, slots: &str) {
    add_suits(refdata);
    add_cow(refdata, slots, "0");
    let type_ids = [(9, "3"), (10, "3"), (11, "3"), (12, "2")];
    let scroll = [
        &[(1, "3906"), (119, "COS_T_COW1"), (121, "xxx")][..],
        &type_ids,
    ]
    .concat();
    refdata.add_items(&row(161, &scroll)).unwrap();
    refdata.add_level_gold("10\t60\t124\n20\t95\t197");
}

/// Adds the transport to `refdata`, with a bag of `slots` slots. It strikes with `attack`, as
/// two of the user's do; 0 is none.
pub(crate) fn add_cow(refdata: &mut RefData, slots: &str, attack: &str) {
    let is = [(1, "3915"), (2, "COS_T_COW1"), (15, "2")];
    let type_ids = [(9, "1"), (10, "2"), (11, "3"), (12, "2")];
    let sells = [(17, "1"), (31, "1080")];
    let has = [(46, "24"), (47, "36"), (59, "1000"), (61, slots), (66, "1")];
    let fights = [(81, "3"), (82, "3000"), (83, attack)];
    let cow = [&is[..], &type_ids, &sells, &has, &fights].concat();
    refdata.add_characters(&row(105, &cow)).unwrap();
}

/// Adds the [`TRADE_GOOD`] that a transport carries.
pub(crate) fn add_trade_good(refdata: &mut RefData) {
    let id = TRADE_GOOD.to_string();
    let good = [(1, &*id), (9, "3"), (10, "3"), (11, "8"), (12, "1")];
    refdata.add_items(&row(161, &good)).unwrap();
}

/// A trade good of the special sale (3-3-8-2), beside the [`TRADE_GOOD`] of the others.
pub(crate) const SPECIAL_GOOD: u32 = 2148;

/// Adds the [`SPECIAL_GOOD`].
pub(crate) fn add_special_good(refdata: &mut RefData) {
    let id = SPECIAL_GOOD.to_string();
    let good = [(1, &*id), (9, "3"), (10, "3"), (11, "8"), (12, "2")];
    refdata.add_items(&row(161, &good)).unwrap();
}

/// The character of `who`, a trader or a thief, calls a transport. It gets a scroll for
/// that in a slot no test has anything in, and does it in a trader's suit, as a thief may
/// only on a battlefield. The transport's unique id.
pub(crate) fn call_transport(world: &mut World, who: (SessionId, u32)) -> u32 {
    const SLOT: u8 = 0x2C;
    let (session, uid) = who;
    let character = &mut world.player_mut(uid).unwrap().character;
    character.bag.push(Item::one(SLOT, COW_SCROLL));
    let suit = vec![Item::one(SUIT_SLOT, SUITS[0])];
    let wears = std::mem::replace(&mut character.equipment, suit);
    world.receive(session, 0x704C, vec![SLOT, 0xEC, 0x11].into());
    world.player_mut(uid).unwrap().character.equipment = wears;
    let transport = world.mount(uid).unwrap().uid;
    frames(world, session);
    transport
}

/// The same, and it gets off again: its transport stands beside it with `goods`.
pub(crate) fn transport_is_out(world: &mut World, who: (SessionId, u32), goods: Vec<Item>) -> u32 {
    let transport = call_transport(world, who);
    let (session, uid) = who;
    let get_off = PetMountRequest {
        mount_state: 0,
        cos_unique_id: transport,
    };
    send(world, session, get_off);
    load(world, uid, &goods);
    frames(world, session);
    transport
}

/// The transport of the character `uid` carries `goods` from now on, each of them with a
/// serial number, as the store asks for.
pub(crate) fn load(world: &mut World, uid: u32, goods: &[Item]) {
    let numbered = goods.iter().map(|item| Item {
        serial: u64::from(uid) << 32 | u64::from(item.slot),
        ..*item
    });
    *world.cargo_mut(uid).unwrap() = numbered.collect();
}
