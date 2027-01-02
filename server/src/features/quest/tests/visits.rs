//! A quest sends to other NPCs, with something to bring or to hear.

use packets::agent::character_data::{
    ActiveQuest, QuestObjective, OBJECTIVE_COMPLETED, OBJECTIVE_OPEN,
};
use packets::agent::ingame::HwanLevelUpdate;
use packets::agent::quest::{
    QuestAbandonRequest, QuestJournalUpdate, QuestNotice, QuestRewardOffer, QUEST_UPDATE_ADD,
    QUEST_UPDATE_END,
};

use super::{
    ask, change, choose, claim, done, hero_among, hunt, last_word, menu, nothing, notice, take,
    talk, talk_to, with_givers, HUNTRESS, MERCHANT, SOLDIER,
};
use crate::features::testing::{opcodes, unnumbered, wire};
use crate::quests::tests::{given_errand, given_pill, given_round, given_search, given_tale};
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{SessionId, World};

const LETTER: u32 = 3950;
const PARCEL: u32 = 3951;
/// What the trader Tina answers the letter with.
const ANSWERS: [u32; 2] = [3952, 3953];
/// The hunt for wolves in the menu of Tina.
const HER_OWN: &str = "SN_QNO_EU_CONS_5";

/// A hero that took the quest of the soldier, and what its client was told.
fn sent(refdata: RefData) -> (World, SessionId, u32, Vec<(u16, Vec<u8>)>) {
    let (mut world, s, uid) = hero_among(with_givers(refdata), 3);
    let told = take(&mut world, s);
    (world, s, uid, told)
}

pub(super) fn bag(world: &World, uid: u32) -> Vec<u32> {
    let bag = unnumbered(&world.player(uid).unwrap().character.bag);
    bag.iter().map(|item| item.ref_id).collect()
}

/// The number of a line, its state, and how often it was done.
pub(super) type Line = (u8, u8, u32);

/// The quest in the journal with these `lines` and the NPCs it sends to.
pub(super) fn journal(lines: &[Line], npcs: &[u32]) -> ActiveQuest {
    let line = |&(id, state, count): &Line| QuestObjective {
        id,
        state,
        name: match id {
            1 => "SN_CON_QNO_CH_SOLDIER_EA1_1".to_owned(),
            _ => format!("SN_CON_QNO_CH_SOLDIER_EA1_1_{id}"),
        },
        counted: true,
        tasks: vec![count],
    };
    ActiveQuest {
        quest_type: 0x58,
        objectives: lines.iter().map(line).collect(),
        target_npcs: npcs.to_vec(),
        ..hunt()
    }
}

/// The NPC says the text `number`, to which the hero can only answer with `answer`.
fn page(number: &str, answer: &str) -> (u16, Vec<u8>) {
    let text = format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{number}");
    menu(&text, &[answer])
}

/// The soldier hands over the letter and the parcel, and Tina pays for them.
#[test]
fn a_letter_is_paid_by_who_gets_it() {
    let (mut world, s, uid, told) = sent(given_errand());
    assert_eq!(opcodes(&told), [0xB034, 0xB034, 0x30D5, 0x30D4]);
    let taken = QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: 5,
        quest: Some(journal(&[(1, OBJECTIVE_OPEN, 0)], &[HUNTRESS])),
    };
    assert_eq!(told[2..], [wire(taken), last_word("02")]);
    assert_eq!(bag(&world, uid), [LETTER, PARCEL]);

    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("04")]);
    choose(&mut world, s, 0);
    let quests = ["SN_QNO_CH_SOLDIER_EA1_1", HER_OWN];
    let offered = [(0xB046, vec![1, 2]), menu("SN_NPC_EU_SPECIAL_QS", &quests)];
    assert_eq!(talk_to(&mut world, s, HUNTRESS), offered);
    let ready = QuestRewardOffer {
        quest: 5,
        unused: 4,
        text: "SN_TALK_QNO_CH_SOLDIER_EA1_1_06".to_owned(),
    };
    assert_eq!(choose(&mut world, s, 0), [wire(ready)]);
    let paid = claim(&mut world, s, 5, vec![]);
    let reward = [
        0xB034, 0xB034, 0x3056, 0x304E, 0x30D5, 0x30EC, 0xB04B, 0xB515,
    ];
    assert_eq!(opcodes(&paid), reward);
    assert!(bag(&world, uid).is_empty());
    assert_eq!(talk(&mut world, s), [nothing()]);
}

/// With one free slot for two things the soldier keeps both, and the quest.
#[test]
fn a_full_bag_gets_no_letter() {
    let (mut world, s, uid) = hero_among(with_givers(given_errand()), 3);
    let character = &mut world.player_mut(uid).unwrap().character;
    let slots: Vec<u8> = character.free_slots().skip(1).collect();
    character.bag = slots.into_iter().map(|slot| Item::one(slot, 4)).collect();
    let before = bag(&world, uid);
    assert_eq!(take(&mut world, s), [last_word("05")]);
    assert_eq!(bag(&world, uid), before);
    talk(&mut world, s);
    assert_ne!(choose(&mut world, s, 0), [last_word("04")]);
}

/// Tina offers only her own quest.
#[test]
fn without_the_letter_there_is_nothing_to_say() {
    let (mut world, s, uid, _) = sent(given_errand());
    let bag = &mut world.player_mut(uid).unwrap().character.bag;
    bag.retain(|item| item.ref_id != LETTER);
    let offered = [
        (0xB046, vec![1, 2]),
        menu("SN_NPC_EU_SPECIAL_QS", &[HER_OWN]),
    ];
    assert_eq!(talk_to(&mut world, s, HUNTRESS), offered);
}

#[test]
fn the_letter_goes_with_a_quest_that_is_given_up() {
    let (mut world, s, uid, _) = sent(given_errand());
    let told = ask(&mut world, s, QuestAbandonRequest { quest: 5 }.into());
    assert_eq!(opcodes(&told), [0xB0D9, 0xB034, 0xB034, 0x30D5]);
    assert!(bag(&world, uid).is_empty());
}

/// The lines that changed, and the NPCs that are left.
pub(super) fn went(lines: &[Line], npcs: &[u32]) -> (u16, Vec<u8>) {
    let ActiveQuest {
        objectives,
        target_npcs,
        ..
    } = journal(lines, npcs);
    let blocks = ActiveQuest {
        objectives,
        target_npcs,
        ..Default::default()
    };
    let kinds = if npcs.is_empty() { 0x10 } else { 0x50 };
    change(5, kinds, blocks)
}

/// The soldier offers it in two pages. Tina reads the letter in two pages, too, and
/// answers it. The merchant only takes the parcel. The client is told whom to see next,
/// and at last to go back.
#[test]
fn a_quest_can_send_to_two_and_back() {
    let (mut world, s, uid) = hero_among(with_givers(given_round()), 3);
    talk(&mut world, s);
    let answer = "SN_TALK_QNO_CH_SOLDIER_EA1_1_02";
    assert_eq!(choose(&mut world, s, 0), [page("01", answer)]);
    let offer = menu(
        "SN_TALK_QNO_CH_SOLDIER_EA1_1_03",
        &["SN_TALK_COMMON_ACCEPT", "SN_TALK_COMMON_DENY"],
    );
    assert_eq!(choose(&mut world, s, 0), [offer]);
    let taken = choose(&mut world, s, 0);
    let two = [(1, OBJECTIVE_OPEN, 0), (2, OBJECTIVE_OPEN, 0)];
    let entry = QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: 5,
        quest: Some(journal(&two, &[HUNTRESS, MERCHANT])),
    };
    assert_eq!(taken[2..], [wire(entry), notice("10"), last_word("04")]);
    choose(&mut world, s, 0);

    talk_to(&mut world, s, HUNTRESS);
    assert_eq!(
        choose(&mut world, s, 0),
        [page("11", "SN_TALK_COMMON_NEXT")]
    );
    assert_eq!(choose(&mut world, s, 0), [page("12", "SN_TALK_COMMON_OK")]);
    let heard = choose(&mut world, s, 0);
    assert_eq!(opcodes(&heard[..3]), [0xB034, 0xB034, 0xB034]);
    let running = ActiveQuest {
        state: Some(7),
        target_npcs: vec![MERCHANT],
        ..Default::default()
    };
    let next = [
        change(5, 0x48, running),
        went(&[(1, OBJECTIVE_COMPLETED, 1)], &[MERCHANT]),
        notice("15"),
        (0xB04B, vec![1]),
    ];
    assert_eq!(heard[3..], next);
    assert_eq!(bag(&world, uid), [PARCEL, ANSWERS[0], ANSWERS[1]]);
    talk_to(&mut world, s, HUNTRESS);
    assert_eq!(choose(&mut world, s, 0), [last_word("13")]);
    choose(&mut world, s, 0);

    talk_to(&mut world, s, MERCHANT);
    assert_eq!(choose(&mut world, s, 0), [page("16", "SN_TALK_COMMON_OK")]);
    let heard = choose(&mut world, s, 0);
    let over = [
        went(&[(2, OBJECTIVE_COMPLETED, 1)], &[]),
        notice("09"),
        done(5, SOLDIER),
        (0xB04B, vec![1]),
    ];
    assert_eq!(heard[1..], over);

    talk(&mut world, s);
    choose(&mut world, s, 0);
    let paid = claim(&mut world, s, 5, vec![]);
    assert_eq!(paid.last(), Some(&(0xB515, vec![1])));
    assert!(bag(&world, uid).is_empty());
}

/// Tina gives two things for one, for which the bag has no slot. The hero keeps the
/// letter and can come again.
#[test]
fn a_full_bag_gets_no_answer() {
    let (mut world, s, uid) = hero_among(with_givers(given_round()), 3);
    talk(&mut world, s);
    for _ in 0..4 {
        choose(&mut world, s, 0);
    }
    let character = &mut world.player_mut(uid).unwrap().character;
    let slots: Vec<u8> = character.free_slots().collect();
    let potions = slots.into_iter().map(|slot| Item::one(slot, 4));
    character.bag.extend(potions);
    let before = bag(&world, uid);
    let answer = |world: &mut World| {
        talk_to(world, s, HUNTRESS);
        choose(world, s, 0);
        choose(world, s, 0);
        choose(world, s, 0)
    };
    assert_eq!(answer(&mut world), [last_word("14")]);
    assert_eq!(bag(&world, uid), before);
    choose(&mut world, s, 0);

    let bag = &mut world.player_mut(uid).unwrap().character.bag;
    bag.pop();
    assert_eq!(opcodes(&answer(&mut world)[..3]), [0xB034, 0xB034, 0xB034]);
}

/// Either could have the letter, and only the last one says so and hands it over. Who is asked
/// again knows whether the hero still has to go to the other.
#[test]
fn what_is_sought_is_with_the_last_one() {
    for asked in [
        [(HUNTRESS, "07", vec![]), (MERCHANT, "12", vec![LETTER])],
        [(MERCHANT, "11", vec![]), (HUNTRESS, "08", vec![LETTER])],
    ] {
        let (mut world, s, uid, _) = sent(given_search());
        for ((npc, words, found), again) in asked.into_iter().zip(["09", "13"]) {
            talk_to(&mut world, s, npc);
            assert_eq!(choose(&mut world, s, 0), [page(words, "SN_TALK_COMMON_OK")]);
            choose(&mut world, s, 0);
            assert_eq!(bag(&world, uid), found);
            talk_to(&mut world, s, npc);
            assert_eq!(choose(&mut world, s, 0), [last_word(again)]);
            choose(&mut world, s, 0);
        }
    }
}

/// Who takes the quest hears the soldier in the same talk, and it is over with that. There
/// is no reward to show.
#[test]
fn a_quest_can_be_only_to_listen() {
    let (mut world, s, _) = hero_among(with_givers(given_tale()), 3);
    talk(&mut world, s);
    choose(&mut world, s, 0);
    let taken = choose(&mut world, s, 0);
    assert_eq!(taken[1..], [page("02", "SN_TALK_COMMON_NEXT")]);
    assert_eq!(
        choose(&mut world, s, 0),
        [page("05", "SN_TALK_COMMON_NEXT")]
    );
    assert_eq!(choose(&mut world, s, 0), [page("06", "SN_TALK_COMMON_OK")]);
    let over = QuestJournalUpdate {
        kind: QUEST_UPDATE_END,
        quest_id: 5,
        quest: None,
    };
    let finished = QuestNotice {
        text: "SN_TALK_COMMON_END".to_owned(),
    };
    let told = [wire(over), wire(finished), notice("07"), (0xB04B, vec![1])];
    assert_eq!(choose(&mut world, s, 0), told);
    assert_eq!(talk(&mut world, s), [nothing()]);
}

/// With the last word of the hero the quest is paid, though nothing shows what it gives: a level
/// of its berserk.
#[test]
fn a_quest_can_be_paid_for_an_answer() {
    let (mut world, s, unique_id) = hero_among(with_givers(given_pill()), 3);
    talk(&mut world, s);
    choose(&mut world, s, 0);
    choose(&mut world, s, 0);
    choose(&mut world, s, 0);
    let eaten = "SN_TALK_QNO_CH_SOLDIER_EA1_1_07";
    assert_eq!(choose(&mut world, s, 0), [page("06", eaten)]);
    let paid = choose(&mut world, s, 0);
    let risen = HwanLevelUpdate {
        unique_id,
        level: 2,
    };
    assert_eq!(paid[0], wire(risen));
    assert_eq!(opcodes(&paid), [0x30DF, 0x30D5, 0x30EC, 0xB04B]);
}
