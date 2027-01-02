//! A party plays a quest together.

use packets::agent::character_data::OBJECTIVE_OPEN;
use packets::agent::party::{PartyLeave, PartySetup};

use super::{
    choose, frames, hunted, kill, last_word, line, offer, refdata, state, take, take_from, talk,
    with_givers, MERCHANT, SOLDIER,
};
use crate::features::combat;
use crate::features::quest::journal::Journals;
use crate::features::testing::{character, found_party, opcodes, send, shard, teleport};
use crate::quests::tests::{given_muster, given_shared, given_to_parties};
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

const WEASEL: u32 = 1936;
const TIGER: u32 = 1946;

/// The party shares its EXP and its items.
pub(super) const SHARED: u8 = PartySetup::EXP_SHARED | PartySetup::ITEM_SHARED;

/// Hero and Kiro, who stand side by side.
pub(super) fn pair(refdata: RefData) -> (World, [(SessionId, u32); 2]) {
    let cast = ["Hero", "Kiro"].map(|name| Character {
        level: 13,
        max_level: 13,
        ..character(name, 350.0, 1419.0)
    });
    let (world, cast) = shard(refdata, |_| {}, cast.to_vec());
    (world, cast.try_into().expect("two came in"))
}

/// The two of [`pair`], who took the quest of `giver`. They are in a party with
/// `setup`, which Hero leads.
fn two(giver: u32, setup: u8) -> (World, [(SessionId, u32); 2]) {
    two_of(refdata(), giver, setup)
}

fn two_of(refdata: RefData, giver: u32, setup: u8) -> (World, [(SessionId, u32); 2]) {
    let (mut world, cast) = pair(refdata);
    for (session, _) in cast {
        take_from(&mut world, session, giver);
    }
    found_party(&mut world, &cast, setup);
    for (session, _) in cast {
        frames(&mut world, session);
    }
    (world, cast)
}

/// Hero kills a weasel. How many each of the two has then.
fn weasels(world: &mut World, cast: [(SessionId, u32); 2]) -> [u32; 2] {
    let (session, hero) = cast[0];
    kill(world, session, hero, WEASEL);
    cast.map(|(_, uid)| {
        let character = world.player(uid).unwrap().character.id;
        let journal = world.state::<Journals>().0.get(character).unwrap();
        journal.taken[&5][&1]
    })
}

/// Of the weasels that Hero kills the second is Kiro's. The client of whose it is
/// is told, and no other.
#[test]
fn a_party_hunts_in_turn() {
    let (mut world, [(hers, hero), (his, _)]) = two(SOLDIER, SHARED);
    let first = [state(5, 7), line(hunted(1, OBJECTIVE_OPEN))];
    let second = [line(hunted(2, OBJECTIVE_OPEN))];
    assert_eq!(kill(&mut world, hers, hero, WEASEL), first);
    assert_eq!(kill(&mut world, his, hero, WEASEL), first);
    assert_eq!(kill(&mut world, hers, hero, WEASEL), second);
    assert_eq!(kill(&mut world, his, hero, WEASEL), second);
}

/// Hero lacks one weasel of the fourteen. The next counts for her and for Kiro,
/// and all after that are his.
#[test]
fn who_is_done_is_passed_over() {
    let (mut world, cast) = two(SOLDIER, SHARED);
    let hero = world.player(cast[0].1).unwrap().character.id;
    let journal = world.state_mut::<Journals>().0.get_mut(hero).unwrap();
    journal.taken.insert(5, [(1, 13)].into());
    for kiro in 1..4 {
        assert_eq!(weasels(&mut world, cast), [14, kiro]);
    }
}

/// Every weasel is Hero's where the party does not share both, or Kiro is dead or
/// more than 1000 units away.
#[test]
fn a_hunter_can_be_alone_in_a_party() {
    for setup in [0, PartySetup::EXP_SHARED, PartySetup::ITEM_SHARED] {
        let (mut world, cast) = two(SOLDIER, setup);
        weasels(&mut world, cast);
        assert_eq!(weasels(&mut world, cast), [2, 0], "{setup}");
    }
    let (mut world, mut cast) = two(SOLDIER, SHARED);
    cast[1].1 = teleport(&mut world, cast[1].0, 1900.0, 1900.0);
    weasels(&mut world, cast);
    assert_eq!(weasels(&mut world, cast), [2, 0]);

    let (mut world, cast) = two(SOLDIER, SHARED);
    assert!(combat::api::kill(&mut world, cast[1].1));
    weasels(&mut world, cast);
    assert_eq!(weasels(&mut world, cast), [2, 0]);
}

/// A tiger drops one molar for the two of them about every second time, and the
/// next is always for the other.
#[test]
fn a_party_gathers_in_turn() {
    let (mut world, [(_, hero), (_, kiro)]) = two(MERCHANT, SHARED);
    let beside = world.player(hero).unwrap().character.position;
    let tiger = world.place_monster(TIGER, beside).unwrap();
    let drops = (0..1000).flat_map(|_| world.more_drops(hero, tiger));
    let owners: Vec<u32> = drops.map(|(uid, _)| uid).collect();
    assert!((400..600).contains(&owners.len()), "{}", owners.len());
    let turns = [hero, kiro].into_iter().cycle();
    assert!(turns.zip(&owners).all(|(turn, owner)| turn == *owner));
}

/// The list can say that a weasel counts for each of the two at once. Without a party that shares
/// both it counts for Hero alone then, or for nobody. Either way they can take the hunt before.
#[test]
fn a_kill_can_count_for_all_of_a_party() {
    for (share, setup, counts) in [
        ("near", SHARED, [1, 1]),
        ("party", SHARED, [1, 1]),
        ("near", PartySetup::EXP_SHARED, [1, 0]),
        ("party", PartySetup::EXP_SHARED, [0, 0]),
    ] {
        let refdata = with_givers(given_shared(share).unwrap());
        let (mut world, cast) = two_of(refdata, SOLDIER, setup);
        for kills in 1..3 {
            let counted = weasels(&mut world, cast);
            assert_eq!(counted, counts.map(|count| count * kills), "{share}");
        }
    }
}

/// A tiger can drop a molar for each of the two, as if the other was not there: for both at once
/// about every fourth time.
#[test]
fn each_of_a_party_can_have_drops_of_its_own() {
    let refdata = with_givers(given_shared("near").unwrap());
    let (mut world, [(_, hero), (_, kiro)]) = two_of(refdata, MERCHANT, SHARED);
    let beside = world.player(hero).unwrap().character.position;
    let tiger = world.place_monster(TIGER, beside).unwrap();
    let mut owners = [hero, kiro];
    owners.sort_unstable();
    let twice = (0..1000).filter(|_| {
        let drops = world.more_drops(hero, tiger).into_iter();
        drops.map(|(uid, _)| uid).eq(owners)
    });
    let twice = twice.count();
    assert!((180..320).contains(&twice), "{twice}");
}

/// What the soldier says of his quest to the character of `session`.
fn hear(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    talk(world, session);
    let said = choose(world, session, 0);
    choose(world, session, 0);
    said
}

/// The soldier gives the hunt to nobody who is alone or whose party does not share both,
/// and no weasel counts for one who has left it.
#[test]
fn a_hunt_can_be_for_parties() {
    for (setup, answer) in [(PartySetup::EXP_SHARED, last_word("07")), (SHARED, offer())] {
        let (mut world, cast) = pair(with_givers(given_to_parties()));
        let (hers, hero) = cast[0];
        assert_eq!(hear(&mut world, hers), [last_word("07")]);
        found_party(&mut world, &cast, setup);
        assert_eq!(hear(&mut world, hers), [answer]);
        if setup == SHARED {
            // Ends the talk: nobody leaves a party while an NPC talks to him.
            choose(&mut world, hers, 0);
            assert_eq!(kill(&mut world, hers, hero, WEASEL).len(), 2);
            send(&mut world, hers, PartyLeave);
            assert_eq!(kill(&mut world, hers, hero, WEASEL), []);
        }
    }
}

/// Hero can take the quest alone, but the soldier pays for it only in a party.
#[test]
fn a_quest_can_be_to_come_back_in_a_party() {
    let (mut world, cast) = pair(with_givers(given_muster()));
    let (hers, _) = cast[0];
    let taken = take(&mut world, hers);
    assert_eq!(taken[1..], [last_word("02")]);
    assert_eq!(hear(&mut world, hers), [last_word("07")]);
    found_party(&mut world, &cast, SHARED);
    assert_eq!(opcodes(&hear(&mut world, hers)), [0x3514]);
}
