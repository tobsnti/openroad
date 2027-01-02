//! The merchant drinks with who hunts weasels, and trades his ring when he has had enough.

use packets::agent::prelude::CloseTalkRequest;

use super::tools::{bag, fill};
use super::*;
use crate::quests::tests::given_game;

/// What he drinks. He can take 50: the wine is worth 20 to him and the brandy 30.
const WINE: u32 = 3950;
const BRANDY: u32 = 3951;

/// What he gives, and what he wants for it. Without the seal it is 1000 gold.
const RING: u32 = 3952;
const SEAL: u32 = 3953;

/// A hero that hunts weasels and has `gold` and, in its bag, `held`.
fn guest(held: &[(u32, u16)], gold: u64) -> (World, SessionId, u32) {
    let (mut world, s, uid) = hero_among(with_givers(given_game()), 5);
    take(&mut world, s);
    fill(&mut world, uid, held);
    world.player_mut(uid).unwrap().character.gold = gold;
    (world, s, uid)
}

/// What the merchant says to the hero who asks for his quest.
fn begins(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    talk_to(world, session, MERCHANT);
    choose(world, session, 0)
}

/// What he says last to a hero who chooses these `entries` one after the other.
fn answered(world: &mut World, session: SessionId, entries: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut said = Vec::new();
    for entry in entries {
        said = choose(world, session, *entry);
    }
    said
}

/// The key of his text `number`.
fn key(number: u8) -> String {
    format!("SN_TALK_QNO_CH_SPECIAL_1_{number:02}")
}

/// He says his text `number`, and the hero can answer with each of `answers`.
fn says(number: u8, answers: &[u8]) -> (u16, Vec<u8>) {
    let answers: Vec<String> = answers.iter().map(|number| key(*number)).collect();
    let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
    menu(&key(number), &answers)
}

/// His text `number`, after which there is only to go.
fn word(number: u8) -> (u16, Vec<u8>) {
    menu(&key(number), &["SN_TALK_COMMON_OK"])
}

/// The client shows his text `number` over the world.
fn told(number: u8) -> (u16, Vec<u8>) {
    wire(QuestNotice { text: key(number) })
}

/// Each drink that the hero has is an answer, and from the first one on also the question for the
/// ring. The merchant trades it for the seal and keeps the rest of the drinks.
#[test]
fn an_npc_that_had_just_enough_trades_what_it_guards() {
    let (mut world, s, uid) = guest(&[(WINE, 3), (BRANDY, 1), (SEAL, 1)], 1000);
    assert_eq!(begins(&mut world, s), [says(2, &[4, 6])]);
    assert_eq!(choose(&mut world, s, 0).last(), Some(&says(8, &[4, 6, 11])));
    assert_eq!(bag(&world, uid), [(WINE, 2), (BRANDY, 1), (SEAL, 1)]);
    assert_eq!(choose(&mut world, s, 1).last(), Some(&says(9, &[4, 11])));
    assert_eq!(choose(&mut world, s, 1), [says(16, &[17, 18])]);

    let traded = choose(&mut world, s, 0);
    assert!(traded.ends_with(&[told(14), word(13)]), "{traded:?}");
    assert_eq!(bag(&world, uid), [(RING, 1)]);
    assert_eq!(world.player(uid).unwrap().character.gold, 1000);
    choose(&mut world, s, 0);
    fill(&mut world, uid, &[(WINE, 1)]);
    assert_eq!(talk_to(&mut world, s, MERCHANT), [nothing()]);
}

/// Who has no seal pays in gold, and who has too little of it gets nothing.
#[test]
fn an_npc_can_want_gold_for_what_it_guards() {
    for (gold, left, said, held) in [(1200, 200, 13, vec![(RING, 1)]), (999, 999, 22, vec![])] {
        let (mut world, s, uid) = guest(&[(WINE, 1), (BRANDY, 1)], gold);
        begins(&mut world, s);
        let wants = answered(&mut world, s, &[0, 0, 0]);
        assert_eq!(wants, [says(19, &[20, 21])]);
        assert_eq!(choose(&mut world, s, 0).last(), Some(&word(said)));
        assert_eq!(bag(&world, uid), held);
        assert_eq!(world.player(uid).unwrap().character.gold, left);
    }
}

/// A drink too many, a question too early and a no to what he wants are the end of it. What he
/// drank is gone, and the hero can begin again with the rest.
#[test]
fn an_npc_that_had_too_much_or_too_little_trades_nothing() {
    let (mut world, s, uid) = guest(&[(WINE, 9), (BRANDY, 1)], 1000);
    begins(&mut world, s);
    let second = answered(&mut world, s, &[0, 0]);
    assert_eq!(second.last(), Some(&says(5, &[4, 6, 11])));
    let third = choose(&mut world, s, 0);
    assert!(third.ends_with(&[told(15), word(10)]), "{third:?}");
    assert_eq!(bag(&world, uid), [(WINE, 6), (BRANDY, 1)]);
    choose(&mut world, s, 0);

    assert_eq!(begins(&mut world, s), [says(2, &[4, 6])]);
    assert_eq!(answered(&mut world, s, &[0, 2]), [told(15), word(12)]);
    choose(&mut world, s, 0);

    begins(&mut world, s);
    let refused = answered(&mut world, s, &[0, 1, 1, 1]);
    assert_eq!(refused[0], told(15));
    assert_eq!(opcodes(&refused), [0x30EC, 0xB04B]);
    assert_eq!(bag(&world, uid), [(WINE, 4)]);
}

/// What he had counts only as long as the talk lasts.
#[test]
fn a_talk_that_was_closed_begins_anew() {
    let (mut world, s, _) = guest(&[(WINE, 9)], 0);
    for _ in 0..2 {
        assert_eq!(begins(&mut world, s), [says(2, &[4])]);
        assert_eq!(choose(&mut world, s, 0).last(), Some(&says(8, &[4, 11])));
        let unique_id = npc(&world, MERCHANT);
        ask(&mut world, s, CloseTalkRequest { unique_id }.into());
    }
}

/// He says so before he drinks anything if the bag has no room for the ring, and has nothing to say
/// to who has nothing to drink.
#[test]
fn an_npc_plays_only_with_who_has_a_drink_and_room() {
    let (mut world, s, uid) = guest(&[], 1000);
    assert_eq!(talk_to(&mut world, s, MERCHANT), [nothing()]);
    let slots = world.player(uid).unwrap().character.free_slots().count();
    fill(&mut world, uid, &vec![(WINE, 1); slots]);
    assert_eq!(begins(&mut world, s), [word(3)]);
}
