//! Who is baited.

use packets::agent::ingame::{ObjectActionUpdate, SelectEntityRequest};
use packets::Packet;

use super::foes::{crowd, heard, BLUE, RED};
use super::kill::levels;
use super::skill::cast;
use crate::features::testing::fight::{attack, learn_for, over, refused};
use crate::features::testing::{send, steps};
use crate::refdata::RefData;
use crate::tick::STEPS_PER_SECOND;

/// SKILL_EU_ROG_STEALTHA_CHANGE_A_01 and SKILL_EU_ROG_STEALTHA_CHANGE_B_01, without their
/// weapon, and the second for 26 MP instead of 261: the characters here have 239.
const SCORN: &str = "9366 586 1 2 0 500 30000 106 27 dura 3000 hitm lnks 16 200 1 1";
const GROSS_SCORN: &str =
    "9371 587 1 2 0 500 40000 106 26 dura 4000 hitm efr 1 2 100 3 0 8 lnks 16 200 1 1";

/// The two, each for a character of the foes.
fn scorns() -> (RefData, [u32; 2]) {
    let mut refdata = levels();
    let foe = [(21, "150"), (22, "1"), (30, "1")];
    let scorns = [SCORN, GROSS_SCORN].map(|line| learn_for(&mut refdata, line, &foe));
    (refdata, scorns)
}

/// Whom it takes in can aim at nobody but its caster until it is over, and lets go whom it
/// fights already.
#[test]
fn who_is_baited_aims_at_nobody_but_who_baits_it() {
    let (refdata, scorns) = scorns();
    let (mut world, all) = crowd(refdata, &scorns, &[RED, BLUE, BLUE, RED]);
    let [(rogue, by), (s, uid), (other, beside), (_, friend)] = all[..] else {
        panic!("there are four");
    };
    send(&mut world, s, attack(friend));
    over(&mut world, s, 10);
    send(&mut world, rogue, cast(scorns[1], uid));
    let told = over(&mut world, s, 60);
    let baited = told.iter().filter_map(|(_, packet)| match packet {
        Packet::BuffAdd(buff) => Some((buff.unique_id, buff.skill_fields.to_vec())),
        _ => None,
    });
    let named = by.to_le_bytes().to_vec();
    let both = vec![(uid, named.clone()), (beside, named)];
    assert_eq!(baited.collect::<Vec<_>>(), both);
    let strikes = told.iter().filter(|(_, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. }) => *source == uid,
        _ => false,
    });
    assert_eq!(strikes.count(), 0);
    assert_eq!(refused(&mut world, other, attack(friend)), Some(0x3006));
    let mut picks = |unique_id| {
        heard(&mut world, other);
        send(&mut world, other, SelectEntityRequest { unique_id });
        heard(&mut world, other)
    };
    assert_eq!(picks(friend), [(0xB045, vec![2, 3, 0])]);
    assert_eq!(picks(by)[0].1[0], 1);
    assert_eq!(refused(&mut world, s, attack(by)), None);
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!(refused(&mut world, other, attack(friend)), None);
}

/// It is for characters alone, and the last one counts.
#[test]
fn nobody_baits_a_monster_and_the_last_to_bait_counts() {
    let (refdata, [scorn, gross]) = scorns();
    let (mut world, all) = crowd(refdata, &[scorn, gross], &[RED, RED, BLUE]);
    let [(first, by), (last, after), (s, uid)] = all[..] else {
        panic!("there are three");
    };
    let mob = world.monsters().next().unwrap().0;
    assert_eq!(refused(&mut world, last, cast(gross, mob)), Some(0x3006));
    assert_eq!(refused(&mut world, first, cast(scorn, uid)), None);
    assert_eq!(refused(&mut world, last, cast(gross, uid)), None);
    assert_eq!(refused(&mut world, s, attack(by)), Some(0x3006));
    assert_eq!(refused(&mut world, s, attack(after)), None);
}
