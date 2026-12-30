//! A quest hands over a box that another NPC takes, and asks for kills besides: the trade quests of
//! the special traders. The soldier of the tests says what is left of it, which is only the kills,
//! only the errand or both.

use packets::agent::character_data::{OBJECTIVE_COMPLETED, OBJECTIVE_OPEN};
use packets::agent::quest::{QuestJournalUpdate, QuestRewardOffer, QUEST_UPDATE_ADD};

use super::visits::{bag, journal, went};
use super::{
    choose, claim, done, hero_among, kill, last_word, nothing, notice, offer, state, take, talk,
    talk_to, with_givers, HUNTRESS, SOLDIER,
};
use crate::features::testing::{opcodes, wire};
use crate::quests::tests::given_trade;
use crate::store::Item;
use crate::world::{SessionId, World};

/// What the soldier hands over, and Tina takes.
const BOX: u32 = 3950;
/// What she gives for it.
const RECEIPT: u32 = 3951;
const POTION: u32 = 4;
/// A weasel, which counts for the kills of the quest.
const WEASEL: u32 = 1936;

fn trader() -> (World, SessionId, u32) {
    hero_among(with_givers(given_trade()), 5)
}

/// What the soldier says to a hero who asks him about the quest. The talk ends with that.
fn asked(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    talk(world, session);
    let said = choose(world, session, 0);
    choose(world, session, 0);
    said
}

/// The hero brings the box to Tina, and what its client is told when she has taken it.
fn deliver(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    talk_to(world, session, HUNTRESS);
    choose(world, session, 0);
    choose(world, session, 0)
}

/// The hero kills `kills` weasels, and what its client is told of the last.
fn slay(world: &mut World, session: SessionId, uid: u32, kills: u32) -> Vec<(u16, Vec<u8>)> {
    let mut told = Vec::new();
    for _ in 0..kills {
        told = kill(world, session, uid, WEASEL);
    }
    told
}

/// The bag of the hero has a potion in every slot that was free.
fn fill(world: &mut World, uid: u32) {
    let character = &mut world.player_mut(uid).unwrap().character;
    let slots: Vec<u8> = character.free_slots().collect();
    let potions = slots.into_iter().map(|slot| Item::one(slot, POTION));
    character.bag.extend(potions);
}

/// The client shows what the quest pays, and what the soldier says to that.
fn ready() -> (u16, Vec<u8>) {
    wire(QuestRewardOffer {
        quest: 5,
        unused: 4,
        text: "SN_TALK_QNO_CH_SOLDIER_EA1_1_12".to_owned(),
    })
}

/// The soldier hands over the box with the quest, whose two lines are the errand and the kills,
/// and its client is told of Tina.
#[test]
fn the_box_comes_with_the_quest() {
    let (mut world, s, uid) = trader();
    let taken = take(&mut world, s);
    assert_eq!(opcodes(&taken), [0xB034, 0x30D5, 0x30D4]);
    let lines = [(1, OBJECTIVE_OPEN, 0), (2, OBJECTIVE_OPEN, 0)];
    let entry = QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: 5,
        quest: Some(journal(&lines, &[HUNTRESS])),
    };
    assert_eq!(taken[1..], [wire(entry), last_word("02")]);
    assert_eq!(bag(&world, uid), [BOX]);
}

/// A bag with no slot for the box gets neither it nor the quest. The soldier says so in the words
/// for the box, which are not those for the reward.
#[test]
fn a_full_bag_gets_no_box() {
    let (mut world, s, uid) = trader();
    fill(&mut world, uid);
    let before = bag(&world, uid);
    assert_eq!(take(&mut world, s), [last_word("07")]);
    assert_eq!(bag(&world, uid), before);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [offer()]);
}

/// Tina takes the box and gives the receipt, and says something else to who comes again. The soldier
/// says that both are left, and after the errand that only the kills are.
#[test]
fn the_errand_can_come_first() {
    let (mut world, s, uid) = trader();
    take(&mut world, s);
    assert_eq!(asked(&mut world, s), [last_word("06")]);

    talk_to(&mut world, s, HUNTRESS);
    assert_eq!(choose(&mut world, s, 0), [last_word("09")]);
    let heard = choose(&mut world, s, 0);
    assert_eq!(opcodes(&heard[..2]), [0xB034, 0xB034]);
    let next = [
        state(5, 7),
        went(&[(1, OBJECTIVE_COMPLETED, 1)], &[]),
        (0xB04B, vec![1]),
    ];
    assert_eq!(heard[2..], next);
    assert_eq!(bag(&world, uid), [RECEIPT]);
    assert_eq!(asked(&mut world, s), [last_word("04")]);

    talk_to(&mut world, s, HUNTRESS);
    assert_eq!(choose(&mut world, s, 0), [last_word("10")]);
}

/// The soldier says that only the errand is left after the kills, and the quest is done when Tina
/// has the box.
#[test]
fn the_kills_can_come_first() {
    let (mut world, s, uid) = trader();
    take(&mut world, s);
    let told = slay(&mut world, s, uid, 20);
    assert_eq!(told, [went(&[(2, OBJECTIVE_COMPLETED, 20)], &[HUNTRESS])]);
    assert_eq!(asked(&mut world, s), [last_word("05")]);

    let heard = deliver(&mut world, s);
    assert_eq!(opcodes(&heard[..2]), [0xB034, 0xB034]);
    let over = [
        went(&[(1, OBJECTIVE_COMPLETED, 1)], &[]),
        notice("13"),
        done(5, SOLDIER),
        (0xB04B, vec![1]),
    ];
    assert_eq!(heard[2..], over);
}

/// The soldier pays the 5 potions when both are done, and takes the receipt.
#[test]
fn the_quest_is_paid_in_potions() {
    let (mut world, s, uid) = trader();
    take(&mut world, s);
    deliver(&mut world, s);
    let told = slay(&mut world, s, uid, 19);
    assert_eq!(told, [went(&[(2, OBJECTIVE_OPEN, 19)], &[])]);
    assert_eq!(asked(&mut world, s), [last_word("04")]);
    let told = slay(&mut world, s, uid, 1);
    let over = [
        went(&[(2, OBJECTIVE_COMPLETED, 20)], &[]),
        notice("13"),
        done(5, SOLDIER),
    ];
    assert_eq!(told, over);

    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [ready()]);
    let paid = claim(&mut world, s, 5, vec![]);
    assert_eq!(paid.last(), Some(&(0xB515, vec![1])));
    assert_eq!(bag(&world, uid), [POTION]);
    assert_eq!(talk(&mut world, s), [nothing()]);
}

/// The receipt is still in the bag when the soldier looks for room, as it is in the original
/// [F OpenVSRO, e404152d5]. He pays when a slot is free.
#[test]
fn a_full_bag_waits_for_the_potions() {
    let (mut world, s, uid) = trader();
    take(&mut world, s);
    deliver(&mut world, s);
    slay(&mut world, s, uid, 20);
    fill(&mut world, uid);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("08")]);
    choose(&mut world, s, 0);

    world.player_mut(uid).unwrap().character.bag.pop();
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [ready()]);
}
