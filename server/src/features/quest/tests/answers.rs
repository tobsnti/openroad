//! What comes before a quest, and what a character can answer to its offer besides yes and no.

use std::collections::BTreeMap;

use packets::agent::prelude::CloseTalkRequest;
use packets::agent::quest::QuestAbandonRequest;

use super::{
    ask, choose, claim, hero_among, last_word, menu, nothing, take_from, talk, talk_to,
    with_givers, MERCHANT,
};
use crate::features::quest::journal::{Finished, Journal, Journals};
use crate::features::testing::npc;
use crate::quests::tests::{given_after, given_answers};
use crate::store::Item;
use crate::world::{SessionId, World};

/// Whether the merchant has something for the hero. The talk with him ends there.
fn merchant_asks(world: &mut World, session: SessionId) -> bool {
    let asks = talk_to(world, session, MERCHANT) != [nothing()];
    let unique_id = npc(world, MERCHANT);
    ask(world, session, CloseTalkRequest { unique_id }.into());
    asks
}

/// The character `uid` did the hunt so many `times`, and nothing else.
fn did_the_hunt(world: &mut World, uid: u32, times: u32) {
    let journal = Journal {
        finished: BTreeMap::from([(5, Finished { times, day: 0 })]),
        ..Journal::default()
    };
    let character = world.player(uid).unwrap().character.id;
    world.state_mut::<Journals>().0.insert(character, journal);
}

/// What the soldier says first, and what the hero can answer to it.
fn asked() -> (u16, Vec<u8>) {
    let [words, one, other] =
        ["01", "02", "04"].map(|n| format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{n}"));
    menu(&words, &[&one, &other])
}

/// Both answers take the hunt, and each closes another quest. Who gives the hunt up can say
/// the other one the next time, and that alone counts.
#[test]
fn an_answer_takes_the_quest_and_closes_another() {
    let answers = "QNO_CH_SOLDIER_EA1_1\t2\t3\tQNO_CH_SPECIAL_1\n\
                   QNO_CH_SOLDIER_EA1_1\t4\t5\tQNO_EU_CONS_5\n";
    let refdata = given_answers("1,1,3,6,7,0,8,9,0,0", answers, "-");
    let (mut world, s, _) = hero_among(with_givers(refdata), 5);
    assert!(merchant_asks(&mut world, s));
    for (answer, reply, open) in [(0, "03", false), (1, "05", true)] {
        talk(&mut world, s);
        assert_eq!(choose(&mut world, s, 0), [asked()]);
        let told = choose(&mut world, s, answer);
        assert_eq!(told.last(), Some(&last_word(reply)));
        choose(&mut world, s, 0);
        assert_eq!(merchant_asks(&mut world, s), open, "{reply}");
        let given_up = ask(&mut world, s, QuestAbandonRequest { quest: 5 }.into());
        assert_ne!(given_up, [], "{reply}");
    }
}

/// The merchant asks only who told the soldier no with an answer that closes the hunt.
#[test]
fn an_answer_closes_the_quest_itself_for_another() {
    let answers = "QNO_CH_SOLDIER_EA1_1\t4\t5\tQNO_CH_SOLDIER_EA1_1\n";
    let texts = "1>2>3,1,6,7,8,0,9,9,0,0";
    let refdata = given_answers(texts, answers, "!QNO_CH_SOLDIER_EA1_1");
    let (mut world, s, _) = hero_among(with_givers(refdata), 5);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [asked()]);
    choose(&mut world, s, 0);
    assert_eq!(choose(&mut world, s, 1), [last_word("07")]);
    choose(&mut world, s, 0);
    assert!(!merchant_asks(&mut world, s));

    talk(&mut world, s);
    choose(&mut world, s, 0);
    assert_eq!(choose(&mut world, s, 1), [last_word("05")]);
    choose(&mut world, s, 0);
    assert_eq!(talk(&mut world, s), [nothing()]);
    assert!(merchant_asks(&mut world, s));
}

/// The soldier answers that, and the quest is taken already.
#[test]
fn who_took_a_quest_can_ask_something() {
    let refdata = given_answers("1,1,3>6>7,2,4,0,8,9,0,0", "", "-");
    let (mut world, s, _) = hero_among(with_givers(refdata), 5);
    let [thanks, asks] = ["03", "06"].map(|n| format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{n}"));
    talk(&mut world, s);
    choose(&mut world, s, 0);
    let taken = choose(&mut world, s, 0);
    assert_eq!(taken.last(), Some(&menu(&thanks, &[&asks])));
    assert_eq!(choose(&mut world, s, 0), [last_word("07")]);
}

/// The merchant asks who did the hunt three times, or that or the one for the wolves, or both, or
/// who did not do it yet.
#[test]
fn a_quest_waits_until_others_are_done() {
    for (after, times, asks) in [
        ("QNO_CH_SOLDIER_EA1_1=3", 2, false),
        ("QNO_CH_SOLDIER_EA1_1=3", 3, true),
        ("QNO_EU_CONS_5/QNO_CH_SOLDIER_EA1_1", 0, false),
        ("QNO_EU_CONS_5/QNO_CH_SOLDIER_EA1_1", 1, true),
        ("QNO_EU_CONS_5+QNO_CH_SOLDIER_EA1_1", 1, false),
        ("<QNO_CH_SOLDIER_EA1_1", 0, true),
        ("<QNO_CH_SOLDIER_EA1_1", 1, false),
    ] {
        let texts = "1,1,3,6,7,0,8,9,0,0";
        let refdata = given_answers(texts, "", after);
        let (mut world, s, uid) = hero_among(with_givers(refdata), 5);
        did_the_hunt(&mut world, uid, times);
        assert_eq!(merchant_asks(&mut world, s), asks, "{after} {times}");
    }
}

/// The hero did the hunt, and then has all that the merchant asks for. His quest can have the hunt
/// done again when the hero gives it up, or as well when he pays for it.
#[test]
fn a_quest_can_open_the_one_before_it_again() {
    let hunts_again = |sign: &str, paid: bool| {
        let after = format!("{sign}QNO_CH_SOLDIER_EA1_1");
        let (mut world, s, uid) = hero_among(with_givers(given_after(&after)), 5);
        did_the_hunt(&mut world, uid, 1);
        world.player_mut(uid).unwrap().character.bag = vec![Item::new(13, 3955, 7)];
        take_from(&mut world, s, MERCHANT);
        if paid {
            talk_to(&mut world, s, MERCHANT);
            choose(&mut world, s, 0);
            claim(&mut world, s, 48, vec![]);
        } else {
            ask(&mut world, s, QuestAbandonRequest { quest: 48 }.into());
        }
        talk(&mut world, s) != [nothing()]
    };
    let signs = ["", "^", "^^"];
    assert_eq!(
        signs.map(|sign| hunts_again(sign, false)),
        [false, true, true]
    );
    assert_eq!(
        signs.map(|sign| hunts_again(sign, true)),
        [false, false, true]
    );
}
