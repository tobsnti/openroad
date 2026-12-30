//! How long items wait, in-process. All are potions of vigor, which work whenever they are used,
//! and each row names how long it waits.

use bytes::Bytes;
use packets::agent::prelude::ItemUseRequest;

use super::*;
use crate::features::testing::{
    character, empty_shard, enter, frames, on_store, opcodes, row, send, steps, teleport,
};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::tick::STEPS_PER_SECOND;
use crate::world::SessionId;

/// Two of one group, one that waits alone, and one that waits alone for twenty minutes. Hero has
/// some of each, in the slots from 13 on.
const FIRST: u8 = 13;
const SECOND: u8 = 14;
const LONER: u8 = 15;
const LONGEST: u8 = 16;
const ROWS: [(u8, u32, &str, &str); 4] = [
    (FIRST, 9001, "10000", "COOLTIME:0x000000C9"),
    (SECOND, 9002, "10000", "COOLTIME:0x000000C9"),
    (LONER, 9003, "10000", "COOLTIME:0x00000000"),
    (LONGEST, 9004, "1200000", "COOLTIME:0x00000000"),
];

fn refdata() -> RefData {
    let mut refdata = RefData::default();
    for (_, ref_id, ms, waits) in ROWS {
        let id = ref_id.to_string();
        let kind = [(1, &*id), (9, "3"), (10, "3"), (11, "1"), (12, "3")];
        let params = [(118, "120"), (122, "120"), (126, ms), (127, waits)];
        let potion = row(161, &[&kind[..], &params].concat());
        refdata.add_items(&potion).unwrap();
    }
    refdata
}

/// Hero is in the game, where nothing waits and so its client was told nothing.
fn scene() -> (World, SessionId) {
    let bag = ROWS.map(|(slot, ref_id, ..)| Item::new(slot, ref_id, 5));
    let hero = Character {
        bag: bag.to_vec(),
        ..character("Hero", 969.0, 1419.0)
    };
    let mut world = empty_shard(refdata(), |_| {}, vec![hero]);
    let (hero, _) = enter(&mut world, "Hero");
    assert!(!opcodes(&frames(&mut world, hero)).contains(&0x3077));
    (world, hero)
}

/// Whether the potion in `slot` works. If not, it is refused as one that waits.
fn works(world: &mut World, session: SessionId, slot: u8) -> bool {
    let type_id = 0x18EC;
    send(world, session, ItemUseRequest::Simple { slot, type_id });
    let mut sent = frames(world, session).into_iter();
    let (_, answer) = sent.find(|frame| frame.0 == 0xB04C).expect("an answer");
    assert!(answer[0] == 1 || answer == [2, 0x5B, 0x18], "{answer:?}");
    answer[0] == 1
}

/// Their kind does not wait besides.
#[test]
fn a_group_waits_together_and_the_others_alone() {
    let (mut world, hero) = scene();
    assert!(works(&mut world, hero, FIRST));
    assert!(!works(&mut world, hero, FIRST));
    assert!(!works(&mut world, hero, SECOND));
    assert!(works(&mut world, hero, LONER));
    assert!(!works(&mut world, hero, LONER));
    assert!(works(&mut world, hero, LONGEST));
    steps(&mut world, 10 * STEPS_PER_SECOND - 1);
    assert!(!works(&mut world, hero, SECOND));
    world.step();
    assert!(works(&mut world, hero, SECOND));
    assert!(works(&mut world, hero, LONER));
    assert!(!works(&mut world, hero, LONGEST));
}

/// What `session` was told of the waits that still run: the item and the milliseconds of each.
fn told(world: &mut World, session: SessionId) -> Vec<(u32, u32)> {
    let mut sent = frames(world, session).into_iter();
    let (_, body) = sent.find(|frame| frame.0 == 0x3077).expect("what waits");
    let told = CharacterFinished::try_from(Bytes::from(body)).unwrap();
    assert!(told.skill_cooldowns.is_empty());
    let waits = told.item_cooldowns.into_iter();
    waits.map(|wait| (wait.ref_id, wait.cooldown)).collect()
}

/// A short wait goes along through a teleport, but ends with the visit. A long one outlives the
/// server too, and the client is told of it alone.
#[test]
fn a_long_wait_outlives_the_visit() {
    let (mut world, hero) = scene();
    assert!(works(&mut world, hero, FIRST));
    assert!(works(&mut world, hero, LONGEST));
    teleport(&mut world, hero, 400.0, 1419.0);
    let still = |waits: Vec<(u32, u32)>| {
        let [(9004, left)] = waits[..] else {
            panic!("{waits:?}");
        };
        assert!((1_190_000..=1_200_000).contains(&left), "{left}");
    };
    still(told(&mut world, hero));
    assert!(!works(&mut world, hero, FIRST));
    assert!(!works(&mut world, hero, LONGEST));

    world.disconnect(hero);
    let (hero, _) = enter(&mut world, "Hero");
    still(told(&mut world, hero));
    assert!(works(&mut world, hero, FIRST));

    world.disconnect(hero);
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (hero, _) = enter(&mut world, "Hero");
    still(told(&mut world, hero));
    assert!(!works(&mut world, hero, LONGEST));
}
