//! What everyone in the game is told of a unique monster.

use packets::agent::ingame::NoticeUpdate;

use super::hero;
use super::life::die;
use crate::features::jobs::goes_by;
use crate::features::testing::fight::{arena, MANGNYANG};
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{character, frames, opcodes, shard, steps, wire};
use crate::gameworld::GameWorld;
use crate::layer::Layer;
use crate::outfit::SUIT_SLOT;
use crate::store::{Character, Item};

/// The Tiger Woman where [`MANGNYANG`] has the Mangnyang.
const TIGER_WOMAN: &str = "1954\t25000\t979.0\t0.0\t1419.0\r\n";

/// Hero and Rin stand near the monster of `npcpos` and Ovid two regions away.
/// It dies after Hero took the first of `damage` from it and Rin the second,
/// and the next one comes up at once. Hero wears a suit and goes by `alias` if it
/// has one. What the three are sent.
fn hunt(npcpos: &str, damage: [u32; 2], alias: Option<&str>) -> Vec<Vec<(u16, Vec<u8>)>> {
    let mut refdata = arena(npcpos);
    refdata.nests[0].delay = (0, 0);
    add_suits(&mut refdata);
    let mut ovid = character("Ovid", 969.0, 1419.0);
    ovid.position.region += 2;
    let suit = alias.map(|_| Item::one(SUIT_SLOT, SUITS[0]));
    let hero = Character {
        equipment: suit.into_iter().collect(),
        ..hero()
    };
    let cast = vec![hero, character("Rin", 969.0, 1419.0), ovid];
    let (mut world, cast) = shard(refdata, |_| {}, cast);
    if let Some(alias) = alias {
        goes_by(&mut world, cast[0].1, alias);
    }
    let (mob, _) = world.monsters().next().unwrap();
    for ((_, uid), damage) in cast.iter().zip(damage).filter(|(_, damage)| *damage > 0) {
        world.monster_mut(mob).unwrap().hurt(*uid, damage);
    }
    die(&mut world, mob);
    steps(&mut world, 181);
    assert!(world.monsters().any(|(uid, _)| uid != mob));
    let seen = |(session, _)| frames(&mut world, session);
    cast.into_iter().map(seen).collect()
}

/// Rin struck last, but the loot is Hero's: everyone reads that Hero killed the
/// Tiger Woman, and then that she is back. Who sees her is shown her first, as
/// in 64 of 64 captured arrivals [V capture, peer vSRO].
#[test]
fn everyone_is_told_who_killed_a_unique_monster_and_that_it_is_back() {
    let killed = NoticeUpdate::UniqueKilled {
        ref_id: 1954,
        player: "Hero".into(),
    };
    let told = [killed, NoticeUpdate::UniqueAppeared { ref_id: 1954 }].map(wire);
    let seen = hunt(TIGER_WOMAN, [40, 14], None);
    for frames in &seen {
        let notices = frames.iter().filter(|frame| frame.0 == 0x300C);
        assert!(notices.eq(&told), "{frames:?}");
    }
    let back = seen[0].iter().position(|frame| *frame == told[1]).unwrap();
    assert_eq!(seen[0][back - 1].0, 0x3015);
}

/// Who kills it in the suit of a job is named by its alias [F OpenVSRO, e404152d5].
#[test]
fn a_killer_in_the_suit_of_a_job_goes_by_its_alias() {
    let killed = NoticeUpdate::UniqueKilled {
        ref_id: 1954,
        player: "Fox".into(),
    };
    for frames in hunt(TIGER_WOMAN, [40, 14], Some("Fox")) {
        let mut notices = frames.iter().filter(|frame| frame.0 == 0x300C);
        assert_eq!(notices.next(), Some(&wire(killed.clone())), "{frames:?}");
    }
}

/// Nobody is told of an ordinary monster, nor that a unique one died if no
/// character hurt it.
#[test]
fn an_ordinary_monster_and_one_without_a_killer_are_not_told_of() {
    let back = wire(NoticeUpdate::UniqueAppeared { ref_id: 1954 });
    for (npcpos, damage, told) in [
        (MANGNYANG, [40, 14], vec![]),
        (TIGER_WOMAN, [0, 0], vec![back]),
    ] {
        for frames in hunt(npcpos, damage, None) {
            let notices = frames.iter().filter(|frame| frame.0 == 0x300C);
            assert!(notices.eq(&told), "{frames:?}");
        }
    }
}

/// In turn: a copy of a world that is quiet about its unique monsters, and one of another.
#[test]
fn of_a_quiet_world_nobody_is_told() {
    for (quiet, told) in [(true, false), (false, true)] {
        let mut refdata = arena(TIGER_WOMAN);
        let nests = std::mem::take(&mut refdata.nests);
        let world = GameWorld {
            quiet,
            nests,
            ..GameWorld::default()
        };
        refdata.worlds.insert(63, world);
        let (mut world, cast) = shard(refdata, |_| {}, vec![hero()]);
        world.open(Layer::copy(63, 1));
        let sent = opcodes(&frames(&mut world, cast[0].0));
        assert_eq!(sent.contains(&0x300C), told);
    }
}
