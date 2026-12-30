//! What clients leave with the server, in-process.

use packets::agent::character_data::ClientSettingsSave::{self, AutoPotion, Reset};
use packets::agent::character_data::Hotkey;

use super::Settings;
use crate::features::testing::{
    character, frames, loading, on_store, own_record, send, shard, teleport,
};
use crate::refdata::RefData;
use crate::store::{AccountId, Character};
use crate::world::{SessionId, World};

fn standing(name: &str) -> Character {
    character(name, 969.0, 1419.0)
}

/// A skill, as it lies on a slot.
const SKILL: u8 = 73;

/// A command for a summon, as it lies on a slot [F OpenVSRO, e404152d5].
const COMMAND: u8 = 37;

fn puts(slot: u8, content_kind: u8, data: u32) -> ClientSettingsSave {
    ClientSettingsSave::Hotkey {
        slot,
        content_kind,
        data,
    }
}

/// The mark, the slots and the words for the potions in the record `session` was
/// just sent.
fn left(world: &mut World, session: SessionId) -> (u8, Vec<(u8, u8, u32)>, [u16; 4]) {
    let sent = frames(world, session);
    let extras = own_record(world, &sent).extras.unwrap();
    let slot = |held: &Hotkey| (held.slot, held.kind, held.data);
    let slots = extras.hotkeys.iter().map(slot).collect();
    let delay = extras.auto_potion_delay.into();
    let words = [extras.auto_hp, extras.auto_mp, extras.auto_universal, delay];
    (extras.settings_mark, slots, words)
}

/// Each character its own, and whatever became of the server. A new one has mark
/// 0, and slot 51 is one too many. The server keeps what lies on a slot without
/// asking what it is, a command for a summon too.
#[test]
fn what_a_client_left_comes_with_the_record() {
    let cast = vec![standing("Hero"), standing("Kiro")];
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
    let a = cast[0].0;
    teleport(&mut world, a, 969.0, 1419.0);
    assert_eq!(left(&mut world, a), (0, vec![], [0; 4]));

    let potions = AutoPotion {
        hp: 0xB211,
        mp: 0x014A,
        universal: 0x004A,
        delay: 5,
    };
    let bar = [
        puts(50, 70, 13),
        puts(1, SKILL, 1374),
        puts(2, COMMAND, 6),
        puts(51, SKILL, 1),
    ];
    for saved in [Reset { mark: 7 }, potions].into_iter().chain(bar) {
        send(&mut world, a, saved);
    }
    teleport(&mut world, a, 969.0, 1419.0);
    let words = [0xB211, 0x014A, 0x004A, 5];
    let slots = vec![(1, SKILL, 1374), (2, COMMAND, 6), (50, 70, 13)];
    assert_eq!(left(&mut world, a), (7, slots, words));
    send(&mut world, a, puts(50, 0, 0));

    let mut world = on_store(world.take_store(), RefData::default(), |_| {});
    let (a, b) = (loading(&mut world, "Hero"), loading(&mut world, "Kiro"));
    let slots = vec![(1, SKILL, 1374), (2, COMMAND, 6)];
    assert_eq!(left(&mut world, a), (7, slots, words));
    assert_eq!(left(&mut world, b), (0, vec![], [0; 4]));
}

#[test]
fn a_reset_voids_what_was_left() {
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![standing("Hero")]);
    let a = cast[0].0;
    let potions = AutoPotion {
        hp: 1,
        mp: 2,
        universal: 3,
        delay: 4,
    };
    for saved in [puts(1, SKILL, 1374), potions, Reset { mark: 7 }] {
        send(&mut world, a, saved);
    }
    teleport(&mut world, a, 969.0, 1419.0);
    assert_eq!(left(&mut world, a), (7, vec![], [0; 4]));
}

/// The store would refuse to erase Hero with a row left.
#[test]
fn an_erased_character_leaves_nothing() {
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![standing("Hero")]);
    let (a, uid) = cast[0];
    send(&mut world, a, puts(1, SKILL, 1374));
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(a);
    world.act(|world| world.erase_character(AccountId(1), &character));
    let world = on_store(world.take_store(), RefData::default(), |_| {});
    assert_eq!(world.state::<Settings>().0.iter().count(), 0);
}
