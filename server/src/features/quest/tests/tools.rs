//! The hero uses the tools of the quest of the soldier, who asks for two skins.

use packets::agent::inventory::ITEM_USE_ERROR_QUEST;
use packets::agent::prelude::{ItemUseRequest, ItemUseResponse};
use packets::agent::quest::{
    QuestGatheringBegin, QuestGatheringCancelRequest, QuestGatheringCancelResponse,
};

use super::*;
use crate::features::testing::client::select;
use crate::features::testing::gold::{fall, pickup};
use crate::features::testing::{arrive, depart};
use crate::placed::Dropped;
use crate::quests::tests::{given_tool, CHARM, HORN, KNIFE, SHEARS, STONE};
use crate::sight;
use crate::store::{Item, BAG_START};
use crate::walk::distance;

pub(super) const TOOL: u32 = 3950;
pub(super) const SKIN: u32 = 3951;
pub(super) const RAG: u32 = 3952;
const POTION: u32 = 4;

/// The wolves come when the hero uses the horn.
pub(super) const WOLF: u32 = 5854;

/// The knife that gives a skin so many times out of a hundred.
fn knife(chance: u8) -> String {
    KNIFE.replace("\t70\t", &format!("\t{chance}\t"))
}

/// A hero that took the quest with the `tool`, and has `held` in its bag.
fn skinner(tool: &str, held: &[(u32, u16)]) -> (World, SessionId, u32) {
    let (mut world, s, uid) = hero_among(with_givers(given_tool(tool)), 5);
    take(&mut world, s);
    fill(&mut world, uid, held);
    (world, s, uid)
}

pub(super) fn fill(world: &mut World, uid: u32, held: &[(u32, u16)]) {
    let held = (BAG_START..).zip(held);
    let bag = held.map(|(slot, &(item, count))| Item::new(slot, item, count));
    world.player_mut(uid).unwrap().character.bag = bag.collect();
}

/// What is in the bag of the character `uid`, and how many of it.
pub(super) fn bag(world: &World, uid: u32) -> Vec<(u32, u16)> {
    let bag = world.player(uid).unwrap().character.bag.iter();
    bag.map(|item| (item.ref_id, item.count)).collect()
}

/// What the client of `session` is sent when its character uses the first item in the bag.
pub(super) fn uses(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let request = ItemUseRequest::Simple {
        slot: BAG_START,
        type_id: 0x04EC,
    };
    frames(world, session);
    send(world, session, request);
    frames(world, session)
}

/// The item is not used, and the client shows `why`.
pub(super) fn refused(why: (u16, Vec<u8>)) -> [(u16, Vec<u8>); 2] {
    let code = ITEM_USE_ERROR_QUEST;
    [why, wire(ItemUseResponse::Error { code })]
}

/// The client shows that an item of a quest cannot be used now, of which the quest says
/// nothing.
pub(super) fn cannot() -> (u16, Vec<u8>) {
    let text = "UIIT_MSG_QUEST_ERR_CANNOT_USE_ITEM".to_owned();
    wire(QuestNotice { text })
}

/// What the client of `session` is told of the quests and the bag in the next `seconds`.
fn told(world: &mut World, session: SessionId, seconds: u64) -> Vec<(u16, Vec<u8>)> {
    steps(world, seconds * STEPS_PER_SECOND);
    let mut told = frames(world, session);
    told.retain(|(opcode, _)| [0x30D5, 0x30EC, 0xB034].contains(opcode));
    told
}

fn wolves(world: &World) -> Vec<u32> {
    let wolves = world.monsters().filter(|(_, m)| m.ref_id == WOLF);
    wolves.map(|(uid, _)| uid).collect()
}

/// The hero does one work at a time, for as long as its client shows the bar.
#[test]
fn a_work_gives_a_piece_when_its_time_is_up() {
    let (mut world, s, uid) = skinner(&knife(100), &[(TOOL, 3)]);
    let begins = QuestGatheringBegin {
        quest: 5,
        seconds: 10,
    };
    assert_eq!(uses(&mut world, s).last(), Some(&wire(begins)));
    assert_eq!(uses(&mut world, s), refused(cannot()));
    assert_eq!(told(&mut world, s, 9), []);
    assert_eq!(bag(&world, uid), [(TOOL, 2)]);

    let news = told(&mut world, s, 2);
    let first = [state(5, 7), line(hunted(1, OBJECTIVE_OPEN))];
    assert_eq!(news[..2], first);
    assert_eq!(opcodes(&news[2..]), [0xB034]);
    assert_eq!(bag(&world, uid), [(TOOL, 2), (SKIN, 1)]);

    uses(&mut world, s);
    told(&mut world, s, 11);
    assert_eq!(bag(&world, uid), [(TOOL, 1), (SKIN, 2)]);
    assert_eq!(uses(&mut world, s), refused(notice("09")));
}

#[test]
fn a_work_can_give_something_else() {
    let (mut world, s, uid) = skinner(&knife(0), &[(TOOL, 1)]);
    uses(&mut world, s);
    let news = told(&mut world, s, 11);
    assert_eq!(opcodes(&news), [0xB034, 0x30EC]);
    assert_eq!(news[1], notice("10"));
    assert_eq!(bag(&world, uid), [(RAG, 1)]);
}

/// The hunt for tigers is not taken, so there is nothing to stop for it.
#[test]
fn a_player_can_stop_the_work() {
    let (mut world, s, uid) = skinner(&knife(100), &[(TOOL, 1)]);
    uses(&mut world, s);
    for (quest, answer) in [
        (48, QuestGatheringCancelResponse::Refused { code: 2 }),
        (5, QuestGatheringCancelResponse::Cancelled { quest: 5 }),
    ] {
        let stop = QuestGatheringCancelRequest { quest };
        assert_eq!(ask(&mut world, s, stop.into()), [wire(answer)]);
    }
    assert_eq!(told(&mut world, s, 11), []);
    assert_eq!(bag(&world, uid), []);
}

/// It has another unique id then, and gets nothing before it is there.
#[test]
fn a_teleport_does_not_stop_the_work() {
    let (mut world, s, uid) = skinner(&knife(100), &[(TOOL, 1)]);
    uses(&mut world, s);
    depart(&mut world, uid);
    steps(&mut world, 11 * STEPS_PER_SECOND);
    let uid = arrive(&mut world, s);
    steps(&mut world, 1);
    assert_eq!(bag(&world, uid), [(SKIN, 1)]);
}

/// The hero stands beside the soldier, where the knife works, or 150 away from there.
#[test]
fn a_tool_that_cannot_be_used_is_not_gone() {
    let (mut world, s, uid) = skinner(KNIFE, &[]);
    let slots = world.player(uid).unwrap().character.free_slots().count();
    let full = vec![(TOOL, 1); slots];
    let some = [(TOOL, 1)];
    let enough = [(TOOL, 1), (SKIN, 2)];
    for (held, x, why) in [
        (&some[..], 500.0, "08"),
        (&enough[..], 350.0, "09"),
        (&full[..], 350.0, "11"),
    ] {
        fill(&mut world, uid, held);
        world.player_mut(uid).unwrap().character.position.x = x;
        assert_eq!(uses(&mut world, s), refused(notice(why)));
        assert_eq!(bag(&world, uid), held);
    }
}

/// Without its quest it is good for nothing.
#[test]
fn a_tool_needs_its_quest() {
    let (mut world, s, uid) = hero_among(with_givers(given_tool(KNIFE)), 5);
    fill(&mut world, uid, &[(TOOL, 1)]);
    assert_eq!(uses(&mut world, s), refused(cannot()));
}

/// Every second weasel does, as long as there are skins to get.
#[test]
fn monsters_can_drop_a_tool() {
    const WEASEL: u32 = 1937;
    let (mut world, _, uid) = skinner(KNIFE, &[(TOOL, 5), (SKIN, 1)]);
    let beside = world.player(uid).unwrap().character.position;
    let weasel = world.place_monster(WEASEL, beside).unwrap();
    let drops = |world: &mut World| {
        let drops = (0..1000).flat_map(|_| world.more_drops(uid, weasel));
        drops.collect::<Vec<_>>()
    };
    let tools = drops(&mut world);
    assert!((400..600).contains(&tools.len()), "{}", tools.len());
    let tool = (uid, Item::one(0, TOOL));
    assert!(tools.iter().all(|drop| *drop == tool));
    fill(&mut world, uid, &[(SKIN, 2)]);
    assert_eq!(drops(&mut world), []);
}

/// The hero reads what the charm is for when it picks one up.
#[test]
fn a_tool_can_say_what_it_is_for() {
    let (mut world, s, _) = skinner(CHARM, &[]);
    let charm = Dropped::Item(Item::one(0, TOOL));
    let charm = fall(&mut world, charm, 350.0, 1419.0);
    frames(&mut world, s);
    send(&mut world, s, pickup(charm));
    steps(&mut world, 1);
    assert!(frames(&mut world, s).contains(&notice("10")));
}

/// The hero selects a weasel or a wolf, goes away from it, and uses the charm.
#[test]
fn a_tool_can_be_for_a_monster() {
    const WEASEL: u32 = 1937;
    let (mut world, s, uid) = skinner(CHARM, &[(TOOL, 2)]);
    let text = "UIIT_SKILL_USE_FAIL_NONESELECTETARGET".to_owned();
    let nobody = wire(QuestNotice { text });
    assert_eq!(uses(&mut world, s), refused(nobody));

    let beside = world.player(uid).unwrap().character.position;
    let mut uses_on = |model: u32, away: f32| {
        world.player_mut(uid).unwrap().character.position = beside;
        let beast = world.place_monster(model, beside).unwrap();
        sight::monster_returned(&mut world, beast);
        select(&mut world, s, beast);
        world.player_mut(uid).unwrap().character.position.x += away;
        uses(&mut world, s)
    };
    assert_eq!(uses_on(WEASEL, 299.0), refused(notice("08")));
    assert_eq!(uses_on(WOLF, 301.0), refused(cannot()));
    uses_on(WOLF, 299.0);
    assert_eq!(bag(&world, uid), [(TOOL, 1), (SKIN, 1)]);
}

/// The soldier hands over the horn with the quest. The wolves have a skin each, and leave
/// after five minutes.
#[test]
fn a_tool_can_call_monsters() {
    let (mut world, s, uid) = hero_among(with_givers(given_tool(HORN)), 5);
    take(&mut world, s);
    assert_eq!(bag(&world, uid), [(TOOL, 1)]);
    uses(&mut world, s);
    assert_eq!(bag(&world, uid), []);
    let there = wolves(&world);
    assert_eq!(there.len(), 2);
    let hero = world.player(uid).unwrap().character.position;
    for wolf in there {
        let away = distance(hero, world.monster(wolf).unwrap().position);
        assert!((19.0..101.0).contains(&away), "{away}");
        let skin = (uid, Item::one(0, SKIN));
        assert_eq!(world.more_drops(uid, wolf), [skin]);
    }
    steps(&mut world, 299 * STEPS_PER_SECOND);
    assert_eq!(wolves(&world).len(), 2);
    steps(&mut world, 2 * STEPS_PER_SECOND);
    assert!(wolves(&world).is_empty());
}

/// The shears get the hero a rag, but none while it has one, and a rag calls the wolf with the
/// skin. Who has rags left can have new shears all the same, but not on the same day.
#[test]
fn a_tool_can_get_the_hero_another() {
    let (mut world, s, uid) = skinner(SHEARS, &[(TOOL, 2)]);
    uses(&mut world, s);
    steps(&mut world, 11 * STEPS_PER_SECOND);
    assert_eq!(bag(&world, uid), [(TOOL, 1), (RAG, 1)]);
    assert_eq!(uses(&mut world, s), refused(cannot()));

    fill(&mut world, uid, &[(RAG, 2)]);
    uses(&mut world, s);
    let skin = (uid, Item::one(0, SKIN));
    assert_eq!(world.more_drops(uid, wolves(&world)[0]), [skin]);
    assert_eq!(bag(&world, uid), [(RAG, 1)]);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("14")]);
}

/// It does so only for who has none left, and if there is room for it.
#[test]
fn an_npc_hands_over_its_tool_once_more() {
    let (mut world, s, uid) = skinner(HORN, &[]);
    let slots = world.player(uid).unwrap().character.free_slots().count();
    let full = vec![(POTION, 1); slots];
    fill(&mut world, uid, &full);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("12")]);
    assert_eq!(choose(&mut world, s, 0), [last_word("13")]);
    choose(&mut world, s, 0);

    fill(&mut world, uid, &[]);
    talk(&mut world, s);
    choose(&mut world, s, 0);
    assert_eq!(opcodes(&choose(&mut world, s, 0)), [0xB034, 0xB04B]);
    assert_eq!(bag(&world, uid), [(TOOL, 1)]);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("04")]);
}

/// The stones turn into the two skins of the wolves that the hero kills, if there is room for
/// them. They cannot be used.
#[test]
fn a_kill_can_turn_a_tool_into_a_piece() {
    let (mut world, s, uid) = skinner(STONE, &[(TOOL, 3)]);
    assert_eq!(uses(&mut world, s), refused(cannot()));
    kill(&mut world, s, uid, 1936);
    assert_eq!(bag(&world, uid), [(TOOL, 3)]);

    let slots = world.player(uid).unwrap().character.free_slots().count();
    let mut full = vec![(POTION, 1); slots + 1];
    full[0] = (TOOL, 3);
    fill(&mut world, uid, &full);
    assert!(kill(&mut world, s, uid, WOLF).contains(&notice("11")));
    assert_eq!(bag(&world, uid), full);

    fill(&mut world, uid, &[(TOOL, 3)]);
    for _ in 0..3 {
        kill(&mut world, s, uid, WOLF);
    }
    assert_eq!(bag(&world, uid), [(TOOL, 1), (SKIN, 2)]);
}

/// Where the list asks for champions, the stones turn with those alone, whether one came up for a
/// party or not.
#[test]
fn only_a_champion_turns_what_is_for_champions() {
    let stone = STONE.replace("_CLON\t", "_CLON=champion\t");
    let (mut world, _, uid) = skinner(&stone, &[(TOOL, 3)]);
    for rarity in [0, 4, 1, 1 | PARTY] {
        kill_of(&mut world, uid, WOLF, rarity);
    }
    assert_eq!(bag(&world, uid), [(TOOL, 1), (SKIN, 2)]);
}

/// The wolves drop the charm, and the soldier hands over the two rags that it turns into skins. A
/// charm is gone each time, a rag only when there is a skin.
#[test]
fn what_a_tool_needs_can_come_from_the_npc() {
    let charm = |chance: u8| {
        format!(
            "ITEM_QNO_CH_SOLDIER_EA1_1_01+ITEM_QNO_EU_SPECIAL_1_01=2\tMOB_EU_BARUSWOLF_CLON\t-\t\
             -\tITEM_QNO_CH_SOLDIER_EA1_1_02\t{chance}\t-\t0\t0,0,9,10,0\t-\t-\t-\t-"
        )
    };
    let (mut world, s, uid) = hero_among(with_givers(given_tool(&charm(0))), 5);
    take(&mut world, s);
    assert!(bag(&world, uid).contains(&(RAG, 2)));
    fill(&mut world, uid, &[(TOOL, 2), (RAG, 2)]);
    assert!(uses(&mut world, s).contains(&notice("09")));
    assert_eq!(bag(&world, uid), [(TOOL, 1), (RAG, 2)]);

    let (mut world, s, uid) = skinner(&charm(100), &[(TOOL, 2), (RAG, 2)]);
    uses(&mut world, s);
    assert_eq!(bag(&world, uid), [(TOOL, 1), (RAG, 1), (SKIN, 1)]);
    uses(&mut world, s);
    assert_eq!(bag(&world, uid), [(SKIN, 2)]);
}

/// The soldier has no horn himself, and says so until the hero has one.
#[test]
fn an_npc_can_say_where_there_is_a_tool() {
    let horn = HORN.replace("_01\t", "_01=0\t").replace("\t13\t", "\t-\t");
    let (mut world, s, uid) = skinner(&horn, &[]);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("12")]);
    assert_eq!(opcodes(&choose(&mut world, s, 0)), [0xB04B]);
    assert_eq!(bag(&world, uid), []);

    fill(&mut world, uid, &[(TOOL, 1)]);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("04")]);
}

/// The hero has to kill the wolves before it calls others.
#[test]
fn a_tool_that_there_is_once_is_not_used_up() {
    let once = HORN.replace("\t12\t13\t", "\t-\t-\t");
    let (mut world, s, uid) = skinner(&once, &[(TOOL, 1)]);
    uses(&mut world, s);
    assert_eq!(bag(&world, uid), [(TOOL, 1)]);
    assert_eq!(uses(&mut world, s), refused(cannot()));
    for wolf in wolves(&world) {
        world.act(|world| {
            world.killed(uid, wolf);
            world.remove_monster(wolf);
        });
    }
    uses(&mut world, s);
    assert_eq!(wolves(&world).len(), 2);
}
