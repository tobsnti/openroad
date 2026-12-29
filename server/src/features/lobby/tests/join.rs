use super::*;
use crate::features::testing::{join, loading, model_row, shard};
use crate::store::Character;
use crate::world::{Event, Phase};

#[test]
fn only_a_character_of_the_account_enters() {
    let (mut world, s) = lobby();
    join(&mut world, s, "Kiro");
    assert_eq!(frames(&mut world, s), [(0xB001, vec![0x02, 0x0B, 0x04])]);
    assert_eq!(world.phase(s), Some(Phase::Closed));
}

/// A character whose model is no player's in the reference data, here an NPC's
/// (1/2/2), could not be spawned as one, so its join is refused like one whose
/// model has no row.
#[test]
fn a_character_whose_model_is_no_players_is_refused() {
    let mut refdata = RefData::default();
    refdata
        .add_characters(&model_row(2003, [1, 2, 2], [16, 50]))
        .unwrap();
    let smith = Character {
        ref_id: 2003,
        ..character("Hero", 969.0, 1419.0)
    };
    let mut world = empty_shard(refdata, |_| {}, vec![smith]);
    let s = loading(&mut world, "Hero");
    let out = frames(&mut world, s);
    assert_eq!(out[2..], [(0xB001, vec![0x02, 0x15, 0x04])]);
    let refused = Event::NoRefData {
        session: s,
        ref_id: 2003,
    };
    assert_eq!(world.take_events(), [refused, Event::Closed(s)]);
    assert_eq!(world.phase(s), Some(Phase::Closed));
}

/// The most it can have is 239 of each.
#[test]
fn who_has_no_hp_or_mp_left_comes_back_with_two_fifths_of_them() {
    let hero = Character {
        hp: 0,
        mp: 0,
        ..character("Hero", 969.0, 1419.0)
    };
    let (world, who) = shard(RefData::default(), |_| {}, vec![hero]);
    let c = &world.player(who[0].1).unwrap().character;
    assert_eq!((c.hp, c.mp), (95, 95));
}
