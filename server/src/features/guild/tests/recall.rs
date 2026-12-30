//! The master calls the guild with a scroll.

use super::*;
use crate::clock::unix_now;
use crate::features::guild::recall::{Recall, Recalls};
use crate::features::testing::scene::item;
use crate::features::testing::{frames, row, teleport};

/// `ITEM_ETC_GUILD_RECALL`, as in the user's itemdata: an hour, 30 s, level 5.
const RECALL: u32 = 9267;
const SLOT: u8 = 20;

pub(super) fn add_scroll(refdata: &mut RefData) {
    let kind = [(1, "9267"), (9, "3"), (10, "3"), (11, "12"), (12, "3")];
    let terms = [(118, "3600000"), (120, "30000"), (122, "5")];
    let scroll = row(161, &[&kind[..], &terms].concat());
    refdata.add_items(&scroll).unwrap();
}

/// [`two`] with a guild of level 5, off the battlefield. Each of the three has two scrolls.
fn with_scrolls() -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast, _) = two();
    roster::guild_mut(&mut world, 1).level = 5;
    for (_, uid) in cast {
        let character = &mut world.player_mut(uid).unwrap().character;
        character.position.region = REGION + 1;
        character.bag.push(item(SLOT, RECALL, 2));
    }
    (world, cast)
}

/// `session` uses its scroll; what its client is told of that. It is not asked to come.
fn use_scroll(world: &mut World, session: SessionId) -> Vec<u8> {
    world.receive(session, 0x704C, vec![SLOT, 0x6C, 0x1E].into());
    let mut sent = frames(world, session);
    sent.retain(|(opcode, _)| [0x7030, 0xB04C].contains(opcode));
    let [(0xB04C, answer)] = &sent[..] else {
        panic!("{sent:?}");
    };
    answer.clone()
}

/// Rin is in no guild. The next scroll works an hour later, also after a restart, and the client
/// is told so whenever Hero comes into the world.
#[test]
fn a_scroll_calls_the_guild_once_in_an_hour() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = with_scrolls();
    let one_left = [1, SLOT, 1, 0, 0x6C, 0x1E];
    assert_eq!(use_scroll(&mut world, hero), one_left);
    let question = (0x7030, vec![1, 0, 0, 0, 1, 0, 0, 0, 30, 0, 0, 0]);
    let asked = [kiro, rin].map(|session| frames(&mut world, session).contains(&question));
    assert_eq!(asked, [true, false]);
    assert_eq!(use_scroll(&mut world, hero), refusal(0x185B));
    teleport(&mut world, hero, 400.0, 1419.0);
    let told = frames(&mut world, hero).into_iter();
    let mut told = told.filter(|(opcode, _)| *opcode == 0x320C);
    let (_, wait) = told.next().expect("how long it waits");
    let left = u32::from_le_bytes(wait[2..].try_into().unwrap());
    assert_eq!(wait[..2], [2, 3]);
    assert!((3_590..=3_600).contains(&left), "{left}");

    let mut world = restart(world);
    let recalls = &mut world.state_mut::<Recalls>().0;
    let left = recalls.get(1).unwrap().again - unix_now();
    assert!((3_590..=3_600).contains(&left), "{left}");
}

#[test]
fn a_scroll_works_again_when_the_hour_is_over() {
    let (mut world, [(hero, _), ..]) = with_scrolls();
    let last = Recall { again: unix_now() };
    world.state_mut::<Recalls>().0.insert(1, last);
    assert_eq!(use_scroll(&mut world, hero)[0], 1);
}

#[test]
fn only_the_master_of_a_high_guild_calls_it() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = with_scrolls();
    assert_eq!(use_scroll(&mut world, rin), refusal(0x4C0D));
    assert_eq!(use_scroll(&mut world, kiro), refusal(0x18BC));
    roster::guild_mut(&mut world, 1).level = 4;
    assert_eq!(use_scroll(&mut world, hero), refusal(0x18BC));
}

#[test]
fn nobody_is_called_to_a_battlefield() {
    let (mut world, [(hero, uid), ..]) = with_scrolls();
    let character = &mut world.player_mut(uid).unwrap().character;
    character.position.region = REGION;
    assert_eq!(use_scroll(&mut world, hero), refusal(0x18C2));
}
