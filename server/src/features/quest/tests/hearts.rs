//! The quest of the herb dealers: potions for cursed hearts.

use packets::agent::ingame::SkillWithdrawalOffer;
use packets::agent::party::PartySetup;
use packets::agent::prelude::CloseTalkRequest;
use packets::agent::quest::{QuestAbandonRequest, QuestRewardOffer, QuestRewardResponse};

use super::{ask, choose, claim, menu, talk_to};
use crate::features::inventory::api::held;
use crate::features::quest::journal;
use crate::features::testing::{
    character, found_party, frames, npc, npc_row, opcodes, row, shard, wire,
};
use crate::quests::tests::given_hearts;
use crate::store::{Character, Item, BAG_START};
use crate::world::{SessionId, World};

/// The dealers of Donwhang and of Constantinople.
const DEALER: u32 = 2053;
const NUN: u32 = 7553;

/// Monsters of the levels 20 and 11.
const PREY: u32 = 1950;
const SMALL: u32 = 1951;

const QUEST: u32 = 29;
const POTION: u32 = 3673;
const HEART: u32 = 3674;

/// Heroes of level 20 with these `bags`, who stand before both dealers.
fn heroes(bags: Vec<Vec<Item>>) -> (World, Vec<(SessionId, u32)>) {
    let mut refdata = given_hearts();
    for (model, name) in [(DEALER, "NPC_WC_POTION"), (NUN, "NPC_EU_POTION")] {
        refdata.add_characters(&npc_row(model, name)).unwrap();
        let place = format!("{model}\t25000\t350.0\t0.0\t1400.0");
        refdata.add_npcs(&place).unwrap();
    }
    for (model, level) in [("1950", "20"), ("1951", "11")] {
        let kind = [(9, "1"), (10, "2"), (11, "1")];
        let values = [&kind[..], &[(1, model), (57, level), (59, "1")]].concat();
        refdata.add_characters(&row(105, &values)).unwrap();
    }
    let heroes = ["Hero", "Kiro"].into_iter().zip(bags);
    let heroes = heroes.map(|(name, bag)| Character {
        level: 20,
        max_level: 20,
        bag,
        ..character(name, 350.0, 1419.0)
    });
    shard(refdata, |_| {}, heroes.collect())
}

/// The same with one hero, who has taken the quest.
fn collector(bag: Vec<Item>) -> (World, SessionId, u32) {
    let (mut world, cast) = heroes(vec![bag]);
    let (session, uid) = cast[0];
    take(&mut world, session);
    (world, session, uid)
}

fn take(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    ask_for_it(world, session, DEALER);
    choose(world, session, 0)
}

/// What the dealer `model` says to who asks for the quest.
fn ask_for_it(world: &mut World, session: SessionId, model: u32) -> Vec<(u16, Vec<u8>)> {
    talk_to(world, session, model);
    assert_eq!(choose(world, session, 0), [first()]);
    choose(world, session, 0)
}

/// The text `number` of the quest, to which one can answer with the `entries`.
fn said(number: u8, entries: &[&str]) -> (u16, Vec<u8>) {
    menu(&format!("SN_TALK_QSP_ALL_POTION_1_{number:02}"), entries)
}

/// What every dealer says first.
fn first() -> (u16, Vec<u8>) {
    said(0, &["SN_QSP_ALL_POTION_1", "SN_TALK_QSP_ALL_POTION_1_07"])
}

/// How many hearts and potions the character `uid` has.
fn has(world: &World, uid: u32) -> [u32; 2] {
    let bag = &world.player(uid).unwrap().character.bag;
    [HEART, POTION].map(|item| held(bag, item))
}

/// The dealers talk from level 20 on. Who has no potion hears that it takes one, and who has one
/// is offered the window for it.
#[test]
fn a_dealer_lets_who_has_a_potion_use_it() {
    let (mut world, cast) = heroes(vec![Vec::new(), vec![Item::new(13, POTION, 1)]]);
    let [(poor, uid), (rich, _)] = cast[..] else {
        panic!("two came in");
    };
    let level = |world: &mut World, level| {
        world.player_mut(uid).unwrap().character.level = level;
    };
    level(&mut world, 19);
    assert_eq!(opcodes(&talk_to(&mut world, poor, DEALER)), [0xB046]);
    level(&mut world, 20);
    let refusal = said(5, &["SN_TALK_COMMON_OK"]);
    for (session, answer) in [(poor, refusal), (rich, wire(SkillWithdrawalOffer))] {
        talk_to(&mut world, session, DEALER);
        assert_eq!(choose(&mut world, session, 0), [first()]);
        assert_eq!(choose(&mut world, session, 1), [answer]);
    }
    assert_eq!(choose(&mut world, poor, 0), [first()]);
}

/// Each dealer offers the quest in words of its own. After a refusal it begins again, and with a
/// yes the hearts in the bag count.
#[test]
fn a_dealer_gives_its_quest() {
    let (mut world, cast) = heroes(vec![vec![Item::new(13, HEART, 3)]]);
    let (session, uid) = cast[0];
    for (model, number) in [(DEALER, 1), (NUN, 18)] {
        let offer = said(number, &["SN_TALK_COMMON_ACCEPT", "SN_TALK_COMMON_DENY"]);
        assert_eq!(ask_for_it(&mut world, session, model), [offer]);
        assert_eq!(choose(&mut world, session, 1), [first()]);
        let unique_id = npc(&world, model);
        ask(&mut world, session, CloseTalkRequest { unique_id }.into());
    }
    assert_eq!(journal::state(&world, uid, QUEST), None);
    take(&mut world, session);
    assert_eq!(journal::state(&world, uid, QUEST), Some(journal::RUNNING));
}

/// 127 hearts are twelve potions in stacks of five, or as many as lack of thirty. The quest is
/// over with that and can be taken again.
#[test]
fn ten_hearts_are_a_potion() {
    for (before, after) in [(0, [7, 12]), (28, [107, 30])] {
        let stacks = [(HEART, 50), (HEART, 27), (HEART, 50)].into_iter();
        let potions = (0..6).map(|at| (POTION, (before - at * 5).clamp(0, 5) as u16));
        let stacks = stacks.chain(potions).filter(|(_, count)| *count > 0);
        let bag = (BAG_START..).zip(stacks);
        let bag = bag.map(|(slot, (item, count))| Item::new(slot, item, count));
        let (mut world, session, uid) = collector(bag.collect());
        let offer = QuestRewardOffer {
            quest: QUEST,
            unused: 4,
            text: "SN_TALK_QSP_ALL_POTION_1_04".to_owned(),
        };
        let offered = ask_for_it(&mut world, session, DEALER);
        assert_eq!(offered, [wire(offer)]);
        let told = claim(&mut world, session, QUEST, Vec::new());
        assert_eq!(told.last(), Some(&wire(QuestRewardResponse::Given)));
        assert_eq!(has(&world, uid), after);
        assert_eq!(journal::state(&world, uid, QUEST), None);
        take(&mut world, session);
        assert_eq!(journal::state(&world, uid, QUEST), Some(journal::RUNNING));
    }
}

/// Why there is no potion: fewer than ten hearts, no free slot, or thirty potions. Whoever claims
/// one all the same gets nothing.
#[test]
fn a_dealer_can_have_no_potion_to_give() {
    let full = |world: &World, uid| {
        let size = world.player(uid).unwrap().character.inventory_size;
        let slots = (BAG_START + 1..size).map(|slot| Item::new(slot, 4, 1));
        slots.collect::<Vec<_>>()
    };
    let potions = (14..20).map(|slot| Item::new(slot, POTION, 5));
    for (hearts, more, number) in [
        (9, Some(Vec::new()), 2),
        (10, None, 3),
        (10, Some(potions.collect()), 23),
    ] {
        let (mut world, session, uid) = collector(vec![Item::new(BAG_START, HEART, hearts)]);
        let more = more.unwrap_or_else(|| full(&world, uid));
        world.player_mut(uid).unwrap().character.bag.extend(more);
        let before = has(&world, uid);
        let refusal = said(number, &["SN_TALK_COMMON_OK"]);
        assert_eq!(ask_for_it(&mut world, session, DEALER), [refusal]);
        claim(&mut world, session, QUEST, Vec::new());
        assert_eq!(has(&world, uid), before, "{number}");
    }
}

/// How many hearts fall for whom when the character `uid` kills 2000 monsters of the kind `prey`.
fn found(world: &mut World, uid: u32, prey: u32) -> Vec<u32> {
    let beside = world.player(uid).unwrap().character.position;
    let prey = world.place_monster(prey, beside).unwrap();
    let drops = (0..2000).flat_map(|_| world.more_drops(uid, prey));
    drops.map(|(uid, _)| uid).collect()
}

/// About every twentieth monster has a heart, one that is nine levels below has none, and neither
/// has any for who did not take the quest or has 300 hearts.
#[test]
fn a_monster_can_have_a_heart() {
    let (mut world, _, uid) = collector(Vec::new());
    let hearts = found(&mut world, uid, PREY).len();
    assert!((50..160).contains(&hearts), "{hearts}");
    assert!(found(&mut world, uid, SMALL).is_empty());
    let bag = (13..19).map(|slot| Item::new(slot, HEART, 50));
    world.player_mut(uid).unwrap().character.bag = bag.collect();
    assert!(found(&mut world, uid, PREY).is_empty());
    let (mut world, cast) = heroes(vec![Vec::new()]);
    assert!(found(&mut world, cast[0].1, PREY).is_empty());
}

/// Each of a party that shares has its own chance.
#[test]
fn a_party_finds_more_hearts() {
    let (mut world, cast) = heroes(vec![Vec::new(), Vec::new()]);
    for (session, _) in &cast {
        take(&mut world, *session);
    }
    let shared = PartySetup::EXP_SHARED | PartySetup::ITEM_SHARED;
    found_party(&mut world, &cast, shared);
    let owners = found(&mut world, cast[0].1, PREY);
    for (_, uid) in cast {
        let its = owners.iter().filter(|owner| **owner == uid).count();
        assert!((50..160).contains(&its), "{its}");
    }
}

/// With the quest the hearts are gone, and the potions stay.
#[test]
fn who_gives_up_loses_the_hearts() {
    let bag = vec![Item::new(13, HEART, 20), Item::new(14, POTION, 2)];
    let (mut world, session, uid) = collector(bag);
    frames(&mut world, session);
    let request = QuestAbandonRequest { quest: QUEST };
    ask(&mut world, session, request.into());
    assert_eq!(has(&world, uid), [0, 2]);
    assert_eq!(journal::state(&world, uid, QUEST), None);
}
