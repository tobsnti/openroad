//! Who is marked.

use packets::Packet;

use super::foes::{crowd, BLUE, RED};
use super::kill::levels;
use super::skill::cast;
use crate::features::testing::fight::{learn_for, over, refused};
use crate::features::testing::steps;
use crate::refdata::RefData;

/// SKILL_EU_ROG_STEALTHA_POINT_A_01, which reaches 400 units here instead of 10000, and
/// SKILL_EU_ROG_STEALTHA_POINT_B_01, both without their weapon, MP and cooldown.
const TAG_POINT: &str = "9394 592 1 2 0 0 0 0 0 nbuf bbuf lnks 13 400 1 1 dura 900000 hntp";
const HUNTING_POINT: &str = "9398 593 1 2 0 0 0 0 0 nbuf bbuf lnks 13 25000 2 1 dura 1800000 hntp";

/// The two, each for a character of the foes.
fn points() -> (RefData, [u32; 2]) {
    let mut refdata = levels();
    let foe = [(21, "150"), (22, "1"), (30, "1")];
    let points = [TAG_POINT, HUNTING_POINT].map(|line| learn_for(&mut refdata, line, &foe));
    (refdata, points)
}

/// Its caster alone hears where whom it marked is, each time that one comes into another square
/// of 320 units, until the two are too far apart.
#[test]
fn who_marks_another_hears_where_that_one_goes() {
    let (refdata, [tag, _]) = points();
    let (mut world, all) = crowd(refdata, &[tag], &[RED, BLUE, BLUE]);
    let uid = all[1].1;
    assert_eq!(refused(&mut world, all[0].0, cast(tag, uid)), None);
    for x in [1270.0, 1281.0, 1290.0, 1270.0, 1601.0, 1270.0] {
        world.player_mut(uid).unwrap().character.position.x = x;
        steps(&mut world, 3);
    }
    let place = |(_, packet)| match packet {
        Packet::EntityPositionUpdate(at) => Some((at.unique_id, at.x)),
        _ => None,
    };
    let heard = all.iter().map(|(session, _)| {
        let told = over(&mut world, *session, 1).into_iter();
        told.filter_map(place).collect::<Vec<_>>()
    });
    let there = vec![(uid, 1281.0), (uid, 1270.0)];
    assert_eq!(heard.collect::<Vec<_>>(), [there, vec![], vec![]]);
}

/// The first kind marks one, the second two, and never both kinds at once. Monsters cannot be
/// marked.
#[test]
fn one_is_marked_with_the_first_kind_and_two_with_the_second() {
    let (refdata, [tag, hunting]) = points();
    let (mut world, all) = crowd(refdata, &[tag, hunting], &[RED, BLUE, BLUE, BLUE]);
    let [(rogue, _), (_, a), (_, b), (_, c)] = all[..] else {
        panic!("there are four");
    };
    let mob = world.monsters().next().unwrap().0;
    let mut mark = |skill, target| refused(&mut world, rogue, cast(skill, target));
    assert_eq!(mark(hunting, mob), Some(0x3006));
    assert_eq!(mark(hunting, a), None);
    assert_eq!(mark(hunting, a), Some(0x300C));
    assert_eq!(mark(tag, b), Some(0x300C));
    assert_eq!(mark(hunting, b), None);
    assert_eq!(mark(hunting, c), Some(0x3029));
}
