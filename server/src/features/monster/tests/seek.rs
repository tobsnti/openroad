//! Mangnyangs that attack of themselves whoever comes within 100 units of their
//! bodies, which have a radius of 6. Until then they rest.

use std::collections::BTreeSet;

use packets::agent::ingame::ObjectActionUpdate;
use packets::Packet;

use super::fight::{walk_to, BESIDE};
use super::hero;
use crate::features::testing::fight::{lair, over};
use crate::features::testing::{shard, REGION};
use crate::world::{SessionId, World};

/// Hero in the game with those of the rows `npcpos`.
fn hunted(npcpos: &str) -> (World, SessionId) {
    let mut refdata = lair(npcpos, "0");
    for nest in &mut refdata.nests {
        nest.tactics.sight = Some(100.0);
    }
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero()]);
    let uids: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    for uid in uids {
        world.monster_mut(uid).unwrap().rest_until = u64::MAX;
    }
    (world, cast[0].0)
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
    let (mut world, s) = hunted("1933\t25000\t1119.0\t0.0\t1419.0\r\n");
    assert_eq!(blows(&mut world, s, 300), []);
    walk_to(&mut world, s, REGION, 1029);
    assert!(!blows(&mut world, s, 300).is_empty());
}

/// Eight come up beside Hero. For 3 s they do nothing; then, as each looks
/// around every 1.2 s, six go for him and two do not.
#[test]
fn six_new_monsters_attack_after_a_while() {
    let (mut world, s) = hunted(&BESIDE.repeat(8));
    let new_until = world.monsters().next().unwrap().1.new_until;
    let blows = blows(&mut world, s, 240);
    let first = blows[0].0;
    assert!((new_until..=new_until + 9).contains(&first), "{blows:?}");
    let by: BTreeSet<u32> = blows.iter().map(|(_, by)| *by).collect();
    assert_eq!(by.len(), 6, "{blows:?}");
}
