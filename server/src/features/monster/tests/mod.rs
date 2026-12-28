mod fight;
mod life;
mod raid;
mod recovery;
mod seek;
mod unique;
mod walls;

use std::collections::BTreeMap;

use crate::features::testing::fight::arena;
use crate::features::testing::{character, frames, opcodes, shard, REGION};
use crate::store::{Character, Position};
use crate::walk::{in_world, span, Point};
use crate::world::{SessionId, World};

fn hero() -> Character {
    character("Hero", 969.0, 1419.0)
}

/// Hero in the game among the monsters of the rows `npcpos`.
fn among(npcpos: &str) -> (World, SessionId) {
    let (world, cast) = shard(arena(npcpos), |_| {}, vec![hero()]);
    (world, cast[0].0)
}

/// A Mangnyang and a Tiger Woman near Hero walk steps of 46 to 124 units for ten
/// minutes. One that gets 250 units from its row runs back, to between a third
/// and two thirds of that.
#[test]
fn monsters_near_a_character_wander_around_their_rows() {
    let rows = "1933\t25000\t900.0\t0.0\t1400.0\r\n1954\t25000\t1000.0\t0.0\t1500.0\r\n";
    let (mut world, _) = among(rows);
    let mut last: BTreeMap<u32, Point> = BTreeMap::new();
    let (mut steps, mut runs) = (0, 0);
    for _ in 0..10 * 60 * 30 {
        world.step();
        for (uid, monster) in world.monsters() {
            let home = in_world(monster.home);
            // It decides every 300 ms and walks up to 20 units a second.
            let away = span(in_world(monster.position), home);
            assert!(away < 250.0 + 6.1, "{away}");
            let Some(way) = monster.walk else {
                continue;
            };
            if last.insert(uid, way.from) == Some(way.from) {
                continue;
            }
            if monster.running {
                runs += 1;
                let ends = span(way.to, home);
                assert!((83.3..166.7).contains(&ends), "{ends}");
            } else {
                steps += 1;
                let length = span(way.from, way.to);
                assert!((45.9..124.1).contains(&length), "{length}");
            }
        }
    }
    assert_eq!(last.len(), 2, "both wander");
    assert!(steps > 2 * 30 && runs > 2, "{steps} {runs}");
}

/// Monsters are awake for two regions around Hero, farther than it sees. One
/// whose row lies at the edge of sight and that strayed 700 units out of it comes
/// back within ten minutes, alone; one three regions away does not move.
#[test]
fn a_monster_that_walked_out_of_sight_walks_back_in() {
    let rows = "1933\t25000\t1560.0\t0.0\t1400.0\r\n1933\t25003\t100.0\t0.0\t100.0\r\n";
    let (mut world, s) = among(rows);
    let uids: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    let [edge, beyond] = uids[..] else {
        panic!("two monsters are placed");
    };
    let bed = world.monster(beyond).unwrap().position;
    let out = Position {
        region: REGION + 1,
        x: 340.0,
        y: 0.0,
        z: 1400.0,
        heading: 0,
    };
    assert!(world.walk_monster(edge, in_world(out), 8.0));
    while world.monster(edge).unwrap().walk.is_some() {
        world.step();
    }
    frames(&mut world, s);
    let back = (0..10 * 60 * 30).any(|_| {
        world.step();
        let mut seen = frames(&mut world, s);
        seen.retain(|f| f.0 != 0xB021);
        // A single spawn whose record, after its ref, names the monster.
        opcodes(&seen) == [0x3015] && seen[0].1[4..8] == edge.to_le_bytes()
    });
    assert!(back);
    let asleep = world.monster(beyond).unwrap();
    assert_eq!((asleep.walk, asleep.position), (None, bed));
}
