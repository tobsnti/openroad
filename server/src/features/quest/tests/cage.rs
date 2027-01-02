//! The soldier wants monsters alive. The hero has one in its bag once a weasel stepped into his cage,
//! but not for long.

use super::snare::{comes, seen, with_snares, WEASEL};
use super::tools::{bag, uses, SKIN, TOOL, WOLF};
use super::*;
use crate::features::combat::api::kill as fall;
use crate::features::testing::row;
use crate::quests::tests::{given_tool, CAGE};

/// The cage that catches a weasel so many times out of a hundred, as the list has it.
fn cage(chance: &str) -> RefData {
    with_givers(given_tool(
        &CAGE.replace("\t50-3\t", &format!("\t{chance}\t")),
    ))
}

/// A hero that has a weasel in one of its three cages.
fn catcher(refdata: RefData) -> (World, SessionId, u32) {
    let (mut world, (s, uid), _) = with_snares(refdata);
    uses(&mut world, s);
    comes(&mut world, uid, WEASEL, 0.0);
    let told = seen(&mut world, s);
    for news in [time_left(20), line(hunted(1, OBJECTIVE_OPEN)), notice("08")] {
        assert!(told.contains(&news), "{told:?}");
    }
    assert_eq!(bag(&world, uid), [(TOOL, 2), (SKIN, 1)]);
    (world, s, uid)
}

/// What the client is told when the weasel is gone, and reads the text `number`.
fn lost(number: &str) -> [(u16, Vec<u8>); 4] {
    let line = line(hunted(0, OBJECTIVE_OPEN));
    [state(5, 1), line, limit(u32::MAX), notice(number)]
}

/// The quest goes on, and the hero can catch another.
#[test]
fn a_caged_monster_gets_away_in_time() {
    let (mut world, s, uid) = catcher(cage("100"));
    assert_eq!(told(&mut world, s, 9 * 60), []);
    assert_eq!(told(&mut world, s, 60), [time_left(10), notice("07")]);
    assert_eq!(told(&mut world, s, 5 * 60), [notice("12")]);
    assert_eq!(told(&mut world, s, 5 * 60), lost("13"));
    assert_eq!(bag(&world, uid), [(TOOL, 2)]);

    uses(&mut world, s);
    comes(&mut world, uid, WEASEL, 0.0);
    assert!(seen(&mut world, s).contains(&time_left(20)));
    assert_eq!(bag(&world, uid), [(TOOL, 1), (SKIN, 1)]);
}

#[test]
fn a_caged_monster_gets_away_from_the_dead() {
    let (mut world, s, uid) = catcher(cage("100"));
    assert!(fall(&mut world, uid));
    assert_eq!(told(&mut world, s, 0), lost("14"));
    assert_eq!(bag(&world, uid), [(TOOL, 2)]);
    assert_eq!(told(&mut world, s, 20 * 60), []);
}

/// One more wolf every minute, as long as the hero has the weasel and is not in a town.
#[test]
fn a_caged_monster_can_have_a_guard() {
    let wolves = |world: &World| {
        let monsters = world.monsters();
        monsters.filter(|(_, its)| its.ref_id == WOLF).count()
    };
    let (mut world, s, _) = catcher(cage("100"));
    told(&mut world, s, 3 * 60);
    assert_eq!(wolves(&world), 0);

    let mut outside = cage("100");
    outside
        .add_regions("25000\t0\t0\tx\tx\t1\t1\t-1\n")
        .unwrap();
    let (mut world, s, uid) = catcher(outside);
    for count in 1..=3 {
        told(&mut world, s, 60);
        assert_eq!(wolves(&world), count);
    }
    fall(&mut world, uid);
    told(&mut world, s, 60);
    assert_eq!(wolves(&world), 3);
}

/// One of the level of the hero is caught for sure, and none of the level above it.
#[test]
fn a_monster_above_the_hero_gets_out_of_the_cage() {
    for (level, skins) in [("1", 1), ("2", 0)] {
        let mut refdata = cage("100-100");
        let weasel = [(1, "1937"), (2, "MOB_CH_GYO"), (9, "1"), (10, "2")];
        let more = [(11, "1"), (57, level), (59, "1")];
        let weasel = row(105, &[&weasel[..], &more].concat());
        refdata.add_characters(&weasel).unwrap();
        let (mut world, (s, uid), _) = with_snares(refdata);
        world.player_mut(uid).unwrap().character.level = 1;
        uses(&mut world, s);
        comes(&mut world, uid, WEASEL, 0.0);
        let told = seen(&mut world, s);
        assert_eq!(told.contains(&notice("10")), skins == 0);
        let bag = world.player(uid).unwrap().character.bag.iter();
        assert_eq!(bag.filter(|item| item.ref_id == SKIN).count(), skins);
    }
}
