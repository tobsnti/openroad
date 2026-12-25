//! Skills that hit more than their target.

use packets::agent::ingame::{ActionKind, ObjectActionUpdate};
use packets::Packet;

use super::kill::{levels, novice};
use super::skill::cast;
use crate::features::testing::fight::{self, against, lair, learn_one, over, MANGNYANG};
use crate::features::testing::{frames, opcodes, send, steps};
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{Event, Reason, SessionId, World};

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

/// `novice` with a skill of `params`, which is cast at a target or not.
fn versed(refdata: &mut RefData, params: &str, targeted: bool) -> Character {
    let row = format!("1 0 1 2 0 1000 0 0 1 {params}");
    Character {
        skills: vec![learn_one(refdata, &row, targeted)],
        ..novice()
    }
}

/// Hero next to the Mangnyangs of `refdata`, who is [`versed`] in a skill and
/// asks for it at the first of them, the fifth being dead: the world, its session
/// and the uids of the Mangnyangs.
fn cast_among(mut refdata: RefData, params: &str, targeted: bool) -> (World, SessionId, Vec<u32>) {
    refdata.add_npcs(AROUND).unwrap();
    let hero = versed(&mut refdata, params, targeted);
    let (mut world, s, _, target) = against(refdata, hero);
    let all: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    world.monster_mut(all[4]).unwrap().hp = 0;
    send(&mut world, s, cast(1, target));
    (world, s, all)
}

/// Whom a cast with the area `efr` hits, with the damage each takes, and for whose
/// death Hero gains EXP.
fn dealt(efr: &str, targeted: bool) -> (Vec<(usize, f32)>, Vec<usize>) {
    let params = format!("att 1 100 10000 10000 0 efr {efr}");
    let (mut world, s, all) = cast_among(levels(), &params, targeted);
    let place = |uid| all.iter().position(|other| *other == uid).unwrap();
    let (mut hit, mut gained) = (Vec::new(), Vec::new());
    for (_, packet) in over(&mut world, s, 4) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                kind: ActionKind::Attack { damage: Some(d) },
                ..
            }) => {
                for entity in &d.entities {
                    let damage = entity.hits[0].value().unwrap().amount;
                    hit.push((place(entity.target), damage as f32));
                }
            }
            Packet::ReceiveExperience(p) => gained.push(place(p.exp_origin)),
            _ => {}
        }
    }
    (hit, gained)
}

/// [`dealt`], with the share each takes of what a target does, in percent.
fn struck(efr: &str, targeted: bool) -> (Vec<(usize, u32)>, Vec<usize>) {
    let whole = dealt(efr, true).0[0].1;
    let (hit, gained) = dealt(efr, targeted);
    let hit = hit.into_iter();
    let hit = hit.map(|(place, damage)| (place, (damage * 100.0 / whole).round() as u32));
    (hit.collect(), gained)
}

/// The living Mangnyangs in the circle are hit by their uids, not by who stands
/// nearest, each for 65 % of what the one before takes, and no more of them than
/// the skill hits. Each one that dies of it gives its own EXP.
#[test]
fn a_circle_hits_those_around_the_target_for_less_and_less() {
    let three = [(0, 100), (1, 65), (5, 42)];
    let all = [(0, 100), (1, 65), (5, 42), (6, 27)];
    for (efr, hit) in [
        ("1 2 10 3 35 24", &three[..]),
        ("1 2 10 5 35 24", &all),
        ("1 2 10 0 35 24", &all),
    ] {
        let dead: Vec<usize> = hit.iter().map(|(place, _)| *place).collect();
        assert_eq!(struck(efr, true), (hit.to_vec(), dead), "{efr}");
    }
}

/// A circle around Hero hits who stands near Hero. A line hits who stands on it
/// at any height, the one behind Hero too: past the bodies it ends after the 6
/// units that the skill reaches, or at the target, 10 units away. A chain hits
/// those nearest to the target, from centre to centre.
#[test]
fn the_other_shapes_hit_those_in_them() {
    for (efr, places) in [
        ("1 1 10 0 35 24", [0, 5, 6, 7]),
        ("1 3 10 0 35 24", [0, 3, 6, 7]),
        ("1 4 8 0 35 24", [0, 3, 5, 6]),
        ("1 6 20 5 35 24", [0, 6, 5, 1]),
        ("1 6 21 4 35 24", [0, 6, 5, 1]),
    ] {
        let hit: Vec<_> = places.into_iter().zip([100, 65, 42, 27]).collect();
        assert_eq!(struck(efr, true).0, hit, "{efr}");
    }
}

/// Whoever the circle hits fights back, and nobody else.
#[test]
fn whoever_a_circle_hits_fights_back() {
    let params = "att 1 1 0 0 0 efr 1 2 10 3 35 24";
    let (mut world, s, all) = cast_among(lair(MANGNYANG, "0"), params, true);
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

/// A skill that needs no target hits those around Hero, whomever it is asked for
/// at: the first of them takes 65 % already.
#[test]
fn a_circle_without_a_target_hits_those_around_the_caster() {
    let all = [(0, 65), (5, 42), (6, 27), (7, 17)];
    for (efr, hit) in [("1 1 10 5 35 24", &all[..]), ("1 1 10 2 35 24", &all[..2])] {
        assert_eq!(struck(efr, false).0, hit, "{efr}");
    }
}

/// Hero out of reach of the Mangnyang, who is [`versed`] in a skill and asks for
/// it without a target: the world, its session and Hero's uid.
fn cast_alone(params: &str, targeted: bool) -> (World, SessionId, u32) {
    let mut refdata = lair("1933\t25000\t999.0\t0.0\t1419.0\r\n", "0");
    let hero = versed(&mut refdata, params, targeted);
    let (mut world, s, hero, _) = against(refdata, hero);
    world.take_events();
    send(&mut world, s, fight::cast(1));
    (world, s, hero)
}

/// With nobody in the circle the cast goes out all the same, at nobody. Hero pays
/// for it and is in no fight.
#[test]
fn a_circle_with_nobody_in_it_is_cast_all_the_same() {
    let (mut world, s, hero) = cast_alone("att 1 1 0 0 0 efr 1 1 10 5 35 24", false);
    let mp = world.player(hero).unwrap().character.mp;
    steps(&mut world, 40);
    let sent = frames(&mut world, s);
    assert_eq!(opcodes(&sent), [0xB074, 0xB070, 0x3057, 0xB074]);
    let nobody = [0, 0, 0, 0, 1, 1, 0];
    assert!(sent[1].1.ends_with(&nobody), "{:?}", sent[1]);
    assert_eq!(world.player(hero).unwrap().character.mp, mp - 1);
}

/// A skill that needs a target is not cast without one, nor is a trap yet.
#[test]
fn a_skill_without_its_target_and_a_trap_are_not_cast() {
    let trap = "att 1 1 0 0 0 trap efr 1 1 10 5 35 24";
    for (params, targeted) in [("att 1 1 0 0 0", true), (trap, false)] {
        let (mut world, s, _) = cast_alone(params, targeted);
        let events = world.take_events();
        let reason = Reason::NotHandled;
        assert!(matches!(events[..], [Event::Rejected { reason: r, .. }] if r == reason));
        assert!(frames(&mut world, s).is_empty(), "{params}");
    }
}
