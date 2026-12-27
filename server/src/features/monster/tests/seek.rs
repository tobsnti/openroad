//! Mangnyangs that attack of themselves whoever comes within 100 units of their
//! bodies, which have a radius of 6. Until then they rest.

use std::collections::BTreeSet;

use bytes::Bytes;
use packets::agent::ingame::ObjectActionUpdate;
use packets::agent::party::PartyCreationRequest;
use packets::Packet;

use super::fight::{walk_to, BESIDE};
use super::hero;
use crate::features::testing::fight::{cast, lair, learn_one, over};
use crate::features::testing::{character, send, shard, steps, REGION};
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

/// The characters of `cast` in the game with those of the rows `npcpos`.
fn hunted(npcpos: &str, cast: Vec<Character>) -> (World, Vec<(SessionId, u32)>) {
    hunted_in(lair(npcpos, "0"), cast)
}

fn hunted_in(mut refdata: RefData, cast: Vec<Character>) -> (World, Vec<(SessionId, u32)>) {
    for nest in &mut refdata.nests {
        nest.tactics.sight = 100.0;
        nest.tactics.aggressive = true;
    }
    let (mut world, cast) = shard(refdata, |_| {}, cast);
    let uids: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    for uid in uids {
        world.monster_mut(uid).unwrap().rest_until = u64::MAX;
    }
    (world, cast)
}

/// Who strikes Hero over `steps` steps, with the step.
fn blows(world: &mut World, session: SessionId, steps: u64) -> Vec<(u64, u32)> {
    let start = world.steps();
    let blow = |(step, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. }) => {
            Some((start + step, source))
        }
        _ => None,
    };
    let seen = over(world, session, steps).into_iter();
    seen.filter_map(blow).collect()
}

/// It leaves Hero alone while he stands 150 units away, and runs at him and
/// strikes when he comes within 90.
#[test]
fn a_monster_attacks_who_comes_in_sight() {
    let (mut world, cast) = hunted("1933\t25000\t1119.0\t0.0\t1419.0\r\n", vec![hero()]);
    let s = cast[0].0;
    assert_eq!(blows(&mut world, s, 300), []);
    walk_to(&mut world, s, REGION, 1029);
    assert!(!blows(&mut world, s, 300).is_empty());
}

/// It passes Hero by while a buff hides him from its kind, 1 for a common one, up to its
/// level.
#[test]
fn a_monster_passes_by_who_is_hidden_from_it() {
    for (from, hidden) in [("1 1", true), ("1 0", false), ("2 1", false)] {
        let mut refdata = lair("1933\t25000\t1119.0\t0.0\t1419.0\r\n", "0");
        let hides = format!("155 302 1 2 0 0 0 0 0 dura 60000 pola {from}");
        let skills = vec![learn_one(&mut refdata, &hides, false)];
        let (mut world, all) = hunted_in(refdata, vec![Character { skills, ..hero() }]);
        let (s, hero) = all[0];
        send(&mut world, s, cast(155));
        steps(&mut world, 30);
        walk_to(&mut world, s, REGION, 1029);
        let struck = blows(&mut world, s, 300).iter().any(|(_, by)| *by != hero);
        assert_eq!(struck, !hidden, "{from}");
    }
}

/// Eight come up beside Hero. For 3 s they do nothing; then, as each looks
/// around every 1.2 s, six go for him and two do not.
#[test]
fn six_new_monsters_attack_after_a_while() {
    let (mut world, cast) = hunted(&BESIDE.repeat(8), vec![hero()]);
    let s = cast[0].0;
    let new_until = world.monsters().next().unwrap().1.new_until;
    let blows = blows(&mut world, s, 240);
    let first = blows[0].0;
    assert!((new_until..=new_until + 9).contains(&first), "{blows:?}");
    let by: BTreeSet<u32> = blows.iter().map(|(_, by)| *by).collect();
    assert_eq!(by.len(), 6, "{blows:?}");
}

/// Hero is in a party of two with `setup` and stands 150 units from the first
/// Mangnyang, which does not see him. He hurts it; which of those that stand
/// `at` so many units behind it strike him then.
fn strikers(at: &[u32], setup: u8) -> Vec<usize> {
    let row = |at: &u32| format!("1933\t25000\t{}.0\t0.0\t1419.0\r\n", 1119 + at);
    let rows: String = at.iter().map(row).collect();
    let (mut world, cast) = hunted(&rows, vec![hero(), character("Second", 969.0, 1419.0)]);
    let [(s, hero), (other, second)] = cast[..] else {
        panic!("two came in");
    };
    let unique_id = second;
    send(&mut world, s, PartyCreationRequest { unique_id, setup });
    world.receive(other, 0x3080, Bytes::from_static(&[1, 1]));
    let mobs: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    world.hurt(hero, mobs[0], 1);
    let blows = blows(&mut world, s, 300);
    let by: BTreeSet<u32> = blows.iter().map(|(_, by)| *by).collect();
    let nth = |by| mobs.iter().position(|mob| *mob == by);
    by.into_iter().filter_map(nth).collect()
}

/// It sees 106 units, but only 0.6 of that for a party whose attacker is nine
/// levels above it. As many of the nearest join in as the party has members
/// near, where that shares its EXP.
#[test]
fn a_party_draws_others_into_its_fight() {
    assert_eq!(strikers(&[0, 50, 20, 30], 1), [0, 2, 3]);
    assert_eq!(strikers(&[0, 70, 30], 1), [0, 2]);
    assert_eq!(strikers(&[0, 20, 30], 0), [0]);
}
