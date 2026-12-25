mod fight;
mod life;

use std::collections::BTreeMap;

use packets::Packet;

use crate::features::testing::fight::{arena, over};
use crate::features::testing::{character, frames, opcodes, shard, REGION};
use crate::store::{Character, Position};
use crate::walk::{in_world, Point};
use crate::world::{SessionId, World};

fn hero() -> Character {
    character("Hero", 969.0, 1419.0)
}

/// Hero in the game among the monsters of the rows `npcpos`.
fn among(npcpos: &str) -> (World, SessionId) {
    let (world, cast) = shard(arena(npcpos), |_| {}, vec![hero()]);
    (world, cast[0].0)
}

fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.z - b.z)
}

/// A Mangnyang and a Tiger Woman near Hero start a few wander steps in a
/// minute, 9.2 s apart at least, each at most 111 units long and ending at
/// most 250 units from the row.
#[test]
fn monsters_near_a_character_wander_around_their_rows() {
    let rows = "1933\t25000\t900.0\t0.0\t1400.0\r\n1954\t25000\t1000.0\t0.0\t1500.0\r\n";
    let (mut world, s) = among(rows);
    let homes = world.monsters().map(|(uid, m)| (uid, in_world(m.home)));
    let homes: BTreeMap<u32, Point> = homes.collect();
    let mut last: BTreeMap<u32, (u64, Point)> = BTreeMap::new();
    let mut taken = 0;
    for (step, packet) in over(&mut world, s, 60 * 30) {
        let Packet::MovementResponse(m) = packet else {
            continue;
        };
        let to = in_world(Position {
            region: m.region,
            x: m.x as f32,
            y: m.y as f32,
            z: m.z as f32,
            heading: 0,
        });
        let home = homes[&m.unique_id];
        let (before, from) = last.insert(m.unique_id, (step, to)).unwrap_or((0, home));
        // The destinations are whole units on the wire.
        assert!(distance(to, home) <= 250.0 + 1.0, "{to:?}");
        assert!(distance(from, to) <= 111.0 + 1.0, "{from:?} {to:?}");
        assert!(before == 0 || step - before >= 276, "{before} {step}");
        taken += 1;
    }
    assert_eq!(last.len(), 2, "both wander");
    assert!(taken >= 2 * 3, "{taken}");
}

/// Monsters are awake a region beyond what Hero sees. One whose row lies at
/// the edge of sight and that walked out comes back within ten minutes, alone;
/// one three regions away does not move.
#[test]
fn a_monster_that_walked_out_of_sight_walks_back_in() {
    let rows = "1933\t25001\t1880.0\t0.0\t100.0\r\n1933\t25003\t100.0\t0.0\t100.0\r\n";
    let (mut world, s) = among(rows);
    let uids: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    let [edge, beyond] = uids[..] else {
        panic!("two monsters are placed");
    };
    let bed = world.monster(beyond).unwrap().position;
    let out = Position {
        region: REGION + 2,
        x: 60.0,
        y: 0.0,
        z: 100.0,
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
