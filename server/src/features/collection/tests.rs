//! The collection book, as the client of who uses the talismans is told of it.

use packets::agent::character_data::CollectedTalismans;
use packets::agent::prelude::ItemUseRequest;

use super::Books;
use crate::features::testing::{
    character, frames, loading, on_store, own_record, row, send, shard, teleport,
};
use crate::refdata::RefData;
use crate::store::{AccountId, Character, Item};
use crate::world::{SessionId, World};

const TEARS: u32 = 33893;
const MASK: u32 = 33895;
/// A talisman of no theme.
const STRAY: u32 = 33999;

/// The theme 2 with the tears in slot 1 and the mask in slot 3.
fn refdata() -> RefData {
    let talisman = |(id, code): (u32, &str)| {
        let id = id.to_string();
        let type_ids = [(9, "3"), (10, "3"), (11, "12"), (12, "5")];
        row(161, &[&[(1, &*id), (2, code)], &type_ids[..]].concat())
    };
    let rows = [(TEARS, "TEARS"), (MASK, "MASK"), (STRAY, "STRAY")].map(talisman);
    let book = [
        "1\t2\tTHEME\tx\tx\tx\t8",
        "1\tTEARS\tx\tTHEME\t2\t1\tx\tx\n1\tMASK\tx\tTHEME\t2\t3\tx\tx",
    ];
    let mut refdata = RefData::default();
    refdata.add_items(&rows.join("\n")).unwrap();
    refdata.add_collection_book(book).unwrap();
    refdata
}

/// Hero, with each of the items `held` and how many of it from slot 13 on.
fn hero(held: &[(u32, u16)]) -> Character {
    let bag = (13..).zip(held);
    Character {
        bag: bag
            .map(|(slot, &(ref_id, count))| Item::new(slot, ref_id, count))
            .collect(),
        ..character("Hero", 969.0, 1419.0)
    }
}

/// The client of `session` uses what lies in `slot`; what it is told.
fn uses(world: &mut World, session: SessionId, slot: u8) -> Vec<(u16, Vec<u8>)> {
    frames(world, session);
    let type_id = 0x2E6C;
    send(world, session, ItemUseRequest::Simple { slot, type_id });
    frames(world, session)
}

/// The talismans in the record that `session` was just sent, by theme and slot.
fn book(world: &mut World, session: SessionId) -> Vec<(u32, u32)> {
    let sent = frames(world, session);
    let themes = own_record(world, &sent).collection.unwrap().themes;
    let held = themes.into_iter().flat_map(CollectedTalismans::held);
    held.collect()
}

/// Each character has its own book, and whatever became of the server.
#[test]
fn a_used_talisman_is_in_the_book_from_then_on() {
    let cast = vec![
        hero(&[(MASK, 2), (TEARS, 1)]),
        character("Kiro", 969.0, 1419.0),
    ];
    let (mut world, cast) = shard(refdata(), |_| {}, cast);
    let a = cast[0].0;
    teleport(&mut world, a, 969.0, 1419.0);
    assert_eq!(book(&mut world, a), []);

    let told = uses(&mut world, a, 13);
    assert_eq!(told[0], (0xB04C, vec![1, 13, 1, 0, 0x6C, 0x2E]));
    let told = uses(&mut world, a, 14);
    assert_eq!(told[0], (0xB04C, vec![1, 14, 0, 0, 0x6C, 0x2E]));
    teleport(&mut world, a, 969.0, 1419.0);
    assert_eq!(book(&mut world, a), [(2, 1), (2, 3)]);

    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (a, b) = (loading(&mut world, "Hero"), loading(&mut world, "Kiro"));
    assert_eq!(book(&mut world, a), [(2, 1), (2, 3)]);
    assert_eq!(book(&mut world, b), []);
}

#[test]
fn a_talisman_that_cannot_be_entered_stays_in_the_bag() {
    let held = [(MASK, 2), (STRAY, 1)];
    let (mut world, cast) = shard(refdata(), |_| {}, vec![hero(&held)]);
    let (a, uid) = cast[0];
    uses(&mut world, a, 13);

    let refused = |code: u16| vec![(0xB04C, [&[2], &code.to_le_bytes()[..]].concat())];
    assert_eq!(uses(&mut world, a, 13), refused(0x1818), "it is there");
    assert_eq!(uses(&mut world, a, 14), refused(2), "it has no slot");
    let bag = &world.player(uid).unwrap().character.bag;
    let left: Vec<(u32, u16)> = bag.iter().map(|item| (item.ref_id, item.count)).collect();
    assert_eq!(left, [(MASK, 1), (STRAY, 1)]);
}

/// The store would refuse to erase Hero with a row left.
#[test]
fn an_erased_character_leaves_no_book() {
    let (mut world, cast) = shard(refdata(), |_| {}, vec![hero(&[(MASK, 1)])]);
    let (a, uid) = cast[0];
    uses(&mut world, a, 13);
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(a);
    world.act(|world| world.erase_character(AccountId(1), &character));
    let world = on_store(world.take_store(), refdata(), |_| {});
    assert_eq!(world.state::<Books>().0.iter().count(), 0);
}
