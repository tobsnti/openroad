//! Skills that hit more than their target.

use packets::agent::ingame::{ActionKind, ObjectActionUpdate};
use packets::Packet;

use super::kill::{levels, novice};
use super::skill::cast;
use crate::features::testing::fight::{against, lair, learn, over, MANGNYANG};
use crate::features::testing::send;
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

/// Mangnyangs around the one at (979, 1419), whose bodies measure 6 as Hero's
/// measures 4: a circle of 10 around it ends 20 units away. In the order of
/// their uids: at its edge, past it, above it, three inside, and one past it on
/// the other side of Hero.
const AROUND: &str = "1933\t25000\t979.0\t0.0\t1439.0\r\n\
                      1933\t25000\t979.0\t0.0\t1440.0\r\n\
                      1933\t25000\t984.0\t40.0\t1419.0\r\n\
                      1933\t25000\t981.0\t0.0\t1419.0\r\n\
                      1933\t25000\t989.0\t0.0\t1419.0\r\n\
                      1933\t25000\t974.0\t0.0\t1424.0\r\n\
                      1933\t25000\t965.0\t0.0\t1434.0\r\n";

/// Hero next to the Mangnyangs of `refdata`, who learned a skill with `params`
/// and casts it at the first of them, the fifth being dead: the world, its
/// session and the uids of the Mangnyangs.
fn cast_among(mut refdata: RefData, params: &str) -> (World, SessionId, Vec<u32>) {
    refdata.add_npcs(AROUND).unwrap();
    let skills = learn(&mut refdata, &format!("1 0 1 2 0 1000 0 0 1 {params}"));
    let hero = Character { skills, ..novice() };
    let (mut world, s, _, target) = against(refdata, hero);
    let all: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    world.monster_mut(all[4]).unwrap().hp = 0;
    send(&mut world, s, cast(1, target));
    (world, s, all)
}

/// Whom a cast with the area `efr` hits, with the share each takes of what the
/// first one does, in percent, and for whose death Hero gains EXP.
fn struck(efr: &str) -> (Vec<(usize, u32)>, Vec<usize>) {
    let params = format!("att 1 100 10000 10000 0 efr {efr}");
    let (mut world, s, all) = cast_among(levels(), &params);
    let place = |uid| all.iter().position(|other| *other == uid).unwrap();
    let (mut hit, mut gained) = (Vec::new(), Vec::new());
    for (_, packet) in over(&mut world, s, 4) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                kind: ActionKind::Attack { damage: Some(d) },
                ..
            }) => {
                let amount = |i: usize| d.entities[i].hits[0].value().unwrap().amount as f32;
                let share = |i| (amount(i) * 100.0 / amount(0)).round() as u32;
                let all = d.entities.iter().enumerate();
                hit.extend(all.map(|(i, entity)| (place(entity.target), share(i))));
            }
            Packet::ReceiveExperience(p) => gained.push(place(p.exp_origin)),
            _ => {}
        }
    }
    (hit, gained)
}

/// The living Mangnyangs in the circle are hit by their uids, not by who stands
/// nearest, each for 65 % of what the one before takes, and no more of them than
/// the skill hits. Each one that dies of it gives its own EXP. A chain hits its
/// target alone.
#[test]
fn a_circle_hits_those_around_the_target_for_less_and_less() {
    let three = [(0, 100), (1, 65), (5, 42)];
    let all = [(0, 100), (1, 65), (5, 42), (6, 27)];
    for (efr, hit) in [
        ("1 2 10 3 35 24", &three[..]),
        ("1 2 10 5 35 24", &all),
        ("1 2 10 0 35 24", &all),
        ("1 6 10 5 35 24", &all[..1]),
    ] {
        let dead: Vec<usize> = hit.iter().map(|(place, _)| *place).collect();
        assert_eq!(struck(efr), (hit.to_vec(), dead), "{efr}");
    }
}

/// A circle around Hero hits who stands near Hero. A line hits who stands on it
/// at any height, the one behind Hero too: past the bodies it ends after the 6
/// units that the skill reaches, or at the target, 10 units away.
#[test]
fn the_other_shapes_hit_those_in_them() {
    for (efr, places) in [
        ("1 1 10 0 35 24", [0, 5, 6, 7]),
        ("1 3 10 0 35 24", [0, 3, 6, 7]),
        ("1 4 8 0 35 24", [0, 3, 5, 6]),
    ] {
        let hit: Vec<_> = places.into_iter().zip([100, 65, 42, 27]).collect();
        assert_eq!(struck(efr).0, hit, "{efr}");
    }
}

/// Whoever the circle hits fights back, and nobody else.
#[test]
fn whoever_a_circle_hits_fights_back() {
    let params = "att 1 1 0 0 0 efr 1 2 10 3 35 24";
    let (mut world, s, all) = cast_among(lair(MANGNYANG, "0"), params);
    let mut biting = Vec::new();
    for (_, packet) in over(&mut world, s, 300) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. })
                if all.contains(&source) && !biting.contains(&source) =>
            {
                biting.push(source);
            }
            _ => {}
        }
    }
    biting.sort_unstable();
    assert_eq!(biting, [all[0], all[1], all[5]]);
}
