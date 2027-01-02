//! The merchant pays nets for molars, and has more of them, only for who hunts weasels.

use super::tools::{bag, fill, TOOL};
use super::*;
use crate::clock::GAME_MINUTE_STEPS;
use crate::quests::tests::given_refill;

const MOLAR: u32 = 3955;
const POTION: u32 = 4;

/// A hero that hunts weasels and has the nets for seven molars. `paid` is as in
/// [`given_refill`].
fn trapper(paid: &str) -> (World, SessionId, u32) {
    let (mut world, s, uid) = hero_among(with_givers(given_refill(paid)), 5);
    take(&mut world, s);
    take_from(&mut world, s, MERCHANT);
    fill(&mut world, uid, &[(MOLAR, 7)]);
    asked(&mut world, s);
    claim(&mut world, s, 48, vec![]);
    assert_eq!(bag(&world, uid), [(TOOL, 3)]);
    (world, s, uid)
}

/// What the merchant says to the hero who asks for his quest.
fn asked(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    talk_to(world, session, MERCHANT);
    choose(world, session, 0)
}

/// His text `number`, after which there is only to go.
fn word(number: &str) -> (u16, Vec<u8>) {
    let text = format!("SN_TALK_QNO_CH_SPECIAL_1_{number}");
    menu(&text, &["SN_TALK_COMMON_OK"])
}

/// The merchant has nothing for the hero before the hunt for weasels, nor after it.
#[test]
fn a_quest_can_be_there_only_for_another() {
    let (mut world, s, _) = hero_among(with_givers(given_refill("-")), 5);
    assert_eq!(talk_to(&mut world, s, MERCHANT), [nothing()]);

    let (mut world, s, uid) = trapper("-");
    fill(&mut world, uid, &[]);
    for _ in 0..14 {
        kill(&mut world, s, uid, 1936);
    }
    talk(&mut world, s);
    choose(&mut world, s, 0);
    claim(&mut world, s, 5, vec![]);
    assert_eq!(talk_to(&mut world, s, MERCHANT), [nothing()]);
}

/// He does so once a day of the world, for who has none left and has room for them.
#[test]
fn an_npc_hands_over_more_of_what_it_paid() {
    const DAY: u64 = 1440 * GAME_MINUTE_STEPS;

    let (mut world, s, uid) = trapper("-");
    assert_eq!(asked(&mut world, s), [word("09")]);
    choose(&mut world, s, 0);

    fill(&mut world, uid, &[]);
    let slots = world.player(uid).unwrap().character.free_slots().count();
    fill(&mut world, uid, &vec![(POTION, 1); slots]);
    assert_eq!(asked(&mut world, s), [word("10")]);
    assert_eq!(choose(&mut world, s, 0), [word("11")]);
    choose(&mut world, s, 0);

    for day in 0..2 {
        fill(&mut world, uid, &[]);
        assert_eq!(asked(&mut world, s), [word("10")], "day {day}");
        assert_eq!(opcodes(&choose(&mut world, s, 0)), [0xB034, 0xB04B]);
        assert_eq!(bag(&world, uid), [(TOOL, 3)]);
        fill(&mut world, uid, &[]);
        assert_eq!(asked(&mut world, s), [word("12")], "day {day}");
        choose(&mut world, s, 0);
        steps(&mut world, DAY);
    }
}

/// Also when the server starts again. The day on which he paid counts here.
#[test]
fn an_npc_knows_on_which_day_it_handed_over_something() {
    let (mut world, s, uid) = trapper("x");
    fill(&mut world, uid, &[]);
    world.disconnect(s);
    let refdata = with_givers(given_refill("x"));
    let mut world = on_store(world.take_store(), refdata, |_| {});
    let (s, _) = enter(&mut world, "Hero");
    assert_eq!(asked(&mut world, s), [word("12")]);
}
