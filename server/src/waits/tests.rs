//! How long items and skills wait, in-process. The items are potions of vigor, which work whenever
//! they are used, and each row names how long it waits. The skills are buffs that are cast at once.

use bytes::Bytes;
use packets::agent::prelude::ItemUseRequest;

use super::*;
use crate::features::testing::fight::{cast, learn};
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

/// Two of the group 20 and one of none, all with buffs of their own. The first waits for five
/// minutes, the others for 5 s.
const GREAT: u32 = 7001;
const ITS_LIKE: u32 = 7002;
const PLAIN: u32 = 7003;
const SKILLS: &str = "\
    7001 701 1 1 0 0 300000 335544398 0 dura 1000 hst2 48\n\
    7002 702 1 1 0 0 5000 335544399 0 dura 1000 hst2 48\n\
    7003 703 1 1 0 0 5000 80 0 dura 1000 hst2 48";

fn refdata() -> RefData {
    let mut refdata = RefData::default();
    learn(&mut refdata, SKILLS);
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
        skills: vec![GREAT, ITS_LIKE, PLAIN],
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

/// Whether `session` casts `skill`. If not, it is refused as one that cools down.
fn casts(world: &mut World, session: SessionId, skill: u32) -> bool {
    send(world, session, cast(skill));
    let mut sent = frames(world, session).into_iter();
    let (_, answer) = sent.find(|frame| frame.0 == 0xB070).expect("an answer");
    assert!(answer[0] == 1 || answer == [2, 5, 0x30], "{answer:?}");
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

/// What `session` was told of the waits that still run, for items and for skills: the number and
/// the milliseconds of each.
fn told(world: &mut World, session: SessionId) -> [Vec<(u32, u32)>; 2] {
    let mut sent = frames(world, session).into_iter();
    let (_, body) = sent.find(|frame| frame.0 == 0x3077).expect("what waits");
    let told = CharacterFinished::try_from(Bytes::from(body)).unwrap();
    [told.item_cooldowns, told.skill_cooldowns].map(|waits| {
        let waits = waits.into_iter();
        waits.map(|wait| (wait.ref_id, wait.cooldown)).collect()
    })
}

/// `waits` is `id` alone, which began to wait for `ms` within the last ten seconds.
fn still(waits: &[(u32, u32)], id: u32, ms: u32) {
    let [(waiting, left)] = *waits else {
        panic!("{waits:?}");
    };
    assert_eq!(waiting, id);
    assert!((ms - 10_000..=ms).contains(&left), "{left}");
}

/// A short wait goes along through a teleport, but ends with the visit. A long one outlives the
/// server too, and the client is told of it alone.
#[test]
fn a_long_wait_outlives_the_visit() {
    let (mut world, hero) = scene();
    assert!(works(&mut world, hero, FIRST));
    assert!(works(&mut world, hero, LONGEST));
    teleport(&mut world, hero, 400.0, 1419.0);
    let [items, skills] = told(&mut world, hero);
    still(&items, 9004, 1_200_000);
    assert_eq!(skills, []);
    assert!(!works(&mut world, hero, FIRST));
    assert!(!works(&mut world, hero, LONGEST));

    world.disconnect(hero);
    let (hero, _) = enter(&mut world, "Hero");
    still(&told(&mut world, hero)[0], 9004, 1_200_000);
    assert!(works(&mut world, hero, FIRST));

    world.disconnect(hero);
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (hero, _) = enter(&mut world, "Hero");
    still(&told(&mut world, hero)[0], 9004, 1_200_000);
    assert!(!works(&mut world, hero, LONGEST));
}

/// The same is true of skills, and a skill of a group waits for the others of it.
#[test]
fn a_skill_waits_with_its_group() {
    let (mut world, hero) = scene();
    assert!(casts(&mut world, hero, GREAT));
    assert!(!casts(&mut world, hero, ITS_LIKE));
    assert!(casts(&mut world, hero, PLAIN));
    teleport(&mut world, hero, 400.0, 1419.0);
    let [items, skills] = told(&mut world, hero);
    assert_eq!(items, []);
    still(&skills, GREAT, 300_000);
    assert!(!casts(&mut world, hero, ITS_LIKE));
    assert!(!casts(&mut world, hero, PLAIN));

    world.disconnect(hero);
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (hero, _) = enter(&mut world, "Hero");
    still(&told(&mut world, hero)[1], GREAT, 300_000);
    assert!(!casts(&mut world, hero, ITS_LIKE));
    assert!(casts(&mut world, hero, PLAIN));
}
