//! A character gathers what a quest asks for: seven molars of tigers.

use packets::agent::character_data::{
    ActiveQuest, QuestObjective, OBJECTIVE_COMPLETED, OBJECTIVE_DONE, OBJECTIVE_OPEN,
};
use packets::agent::quest::{QuestAbandonRequest, QuestNotice, QuestRewardOffer};

use super::{
    ask, choose, claim, done, frames, hero, hero_among, hunt, kill, leave, line, nothing, refdata,
    state, take_from, talk_to, with_givers, MERCHANT,
};
use crate::features::testing::gold::{fall, pickup};
use crate::features::testing::{
    loading, on_store, opcodes, own_record, send, steps, unnumbered, wire,
};
use crate::placed::Dropped;
use crate::quests::tests::{given_after, given_claws};
use crate::store::Item;
use crate::world::{SessionId, World};

const MOLAR: u32 = 3955;

/// A hero that took the quest and has `bag` in the bag.
fn gatherer(bag: Vec<Item>) -> (World, SessionId, u32) {
    let (mut world, s, uid) = hero(13);
    take_from(&mut world, s, MERCHANT);
    world.player_mut(uid).unwrap().character.bag = bag;
    (world, s, uid)
}

/// The quest with `molars` in the bag, whose line has the state `line`.
fn gathered(molars: u32, line: u8) -> ActiveQuest {
    ActiveQuest {
        ref_id: 48,
        objectives: vec![QuestObjective {
            id: 1,
            state: line,
            name: "SN_CON_QNO_CH_SPECIAL_1".to_owned(),
            counted: true,
            tasks: vec![molars],
        }],
        ..hunt()
    }
}

/// What the client of `session` is told when its character picks up a molar that
/// is kept for nobody.
fn find(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let molar = fall(world, Dropped::Item(Item::one(0, MOLAR)), 350.0, 1419.0);
    send(world, session, pickup(molar));
    steps(world, 1);
    let mut told = frames(world, session);
    told.retain(|(opcode, _)| [0x30D5, 0x30EC, 0xB034].contains(opcode));
    told
}

/// Either tiger drops a molar about every second time, for who killed it, and no
/// more once there are seven. A wolf drops none. A kill alone is no progress.
#[test]
fn every_second_tiger_drops_a_molar() {
    const TIGERS: [u32; 2] = [1946, 1947];
    const WOLF: u32 = 5854;
    let (mut world, s, uid) = gatherer(vec![Item::new(13, MOLAR, 6)]);
    assert_eq!(kill(&mut world, s, uid, TIGERS[0]), []);

    let beside = world.player(uid).unwrap().character.position;
    let drops = |world: &mut World, kind| {
        let monster = world.place_monster(kind, beside).unwrap();
        let drops = (0..1000).flat_map(|_| world.more_drops(uid, monster));
        drops.collect::<Vec<_>>()
    };
    for tiger in TIGERS {
        let molars = drops(&mut world, tiger);
        assert!((400..600).contains(&molars.len()), "{}", molars.len());
        assert!(molars
            .iter()
            .all(|drop| *drop == (uid, Item::one(0, MOLAR))));
    }
    assert_eq!(drops(&mut world, WOLF), []);
    find(&mut world, s);
    assert_eq!(drops(&mut world, TIGERS[1]), []);
}

/// Where the number of the original is known, so many do, and one tiger drops a molar or a claw,
/// or both of them if the list says so.
#[test]
fn the_list_says_how_often_a_tiger_drops_something() {
    const CLAW: u32 = 3956;
    let drops = |listed: &str| {
        let refdata = with_givers(given_claws(listed));
        let (mut world, s, uid) = hero_among(refdata, 13);
        take_from(&mut world, s, MERCHANT);
        let beside = world.player(uid).unwrap().character.position;
        let tiger = world.place_monster(1947, beside).unwrap();
        let drops = (0..1000).map(|_| world.more_drops(uid, tiger));
        let items = drops.map(|drops| drops.iter().map(|(_, item)| item.ref_id).collect());
        items.collect::<Vec<Vec<u32>>>()
    };
    let always = drops("MOB_CH_TIGER=100\t-");
    assert!(always.iter().all(|items| *items == [MOLAR]));
    let both = drops("MOB_CH_TIGER=100\tx");
    assert!(both.iter().all(|items| *items == [MOLAR, CLAW]));
    let few = drops("MOB_CH_TIGER=1.5\t-");
    let few = few.iter().filter(|items| !items.is_empty()).count();
    assert!((1..60).contains(&few), "{few}");
}

/// The client is told how many there are before it is given the molar, as by the
/// original, and with the seventh that the quest is done. An eighth is refused.
#[test]
fn the_molars_in_the_bag_count() {
    let (mut world, s, _) = gatherer(vec![]);
    let mut news = Vec::new();
    for _ in 0..7 {
        let mut told = find(&mut world, s);
        let (opcode, answer) = told.pop().unwrap();
        assert_eq!((opcode, answer[0]), (0xB034, 1));
        news.push(told);
    }
    assert_eq!(news[0], [state(48, 7), line(gathered(1, OBJECTIVE_OPEN))]);
    for (molars, told) in (1..).zip(&news).take(6).skip(1) {
        assert_eq!(*told, [line(gathered(molars, OBJECTIVE_OPEN))]);
    }
    let last = [
        line(gathered(7, OBJECTIVE_COMPLETED)),
        wire(QuestNotice {
            text: "SN_TALK_QNO_CH_SPECIAL_1_07".to_owned(),
        }),
        done(48, MERCHANT),
    ];
    assert_eq!(news[6], last);
    assert_eq!(find(&mut world, s), [(0xB034, vec![2, 0x74, 0x18])]);
}

/// Without the last the quest is not done any more, which the client is told
/// first. Without any it is as after it was taken.
#[test]
fn a_molar_that_is_gone_does_not_count() {
    let (mut world, s, uid) = gatherer(vec![Item::new(13, MOLAR, 7)]);
    let mut lose = |lost: u16| {
        let bag = &mut world.player_mut(uid).unwrap().character.bag;
        bag[0].count -= lost;
        bag.retain(|held| held.count > 0);
        world.act(|world| world.items_changed(uid, MOLAR, -i32::from(lost)));
        frames(&mut world, s)
    };
    let open = |molars| line(gathered(molars, OBJECTIVE_OPEN));
    assert_eq!(lose(1), [state(48, 7), open(6)]);
    assert_eq!(lose(6), [state(48, 1), open(0)]);
}

/// The merchant gets every stack of them before he pays, and nothing else.
#[test]
fn the_molars_are_handed_in() {
    const POTION: u32 = 4;
    let potions = Item::new(14, POTION, 30);
    let molars = [Item::new(20, MOLAR, 3), Item::new(13, MOLAR, 4)];
    let (mut world, s, uid) = gatherer(vec![molars[0], potions, molars[1]]);
    talk_to(&mut world, s, MERCHANT);
    let ready = QuestRewardOffer {
        quest: 48,
        unused: 4,
        text: "SN_TALK_QNO_CH_SPECIAL_1_06".to_owned(),
    };
    assert_eq!(choose(&mut world, s, 0), [wire(ready)]);

    let paid = claim(&mut world, s, 48, vec![]);
    let gone = [13, 20].map(|slot| (0xB034, vec![1, 0x0F, slot, 0]));
    assert_eq!(paid[..2], gone);
    let reward = [0x3056, 0x304E, 0x304E, 0x30D5, 0x30EC, 0xB04B, 0xB515];
    assert_eq!(opcodes(&paid[2..]), reward);
    let bag = &world.player(uid).unwrap().character.bag;
    assert_eq!(unnumbered(bag), [potions]);
}

/// The merchant can ask for them only from who has one before. They are not of the quest then: who
/// gives up keeps them all. He would pay for nine at once, takes seven and leaves the rest.
#[test]
fn molars_from_before_the_quest_are_the_heros_own() {
    let trade = with_givers(given_after("ITEM_QNO_CH_SPECIAL_1_01"));
    let (mut world, s, uid) = hero_among(trade, 13);
    assert_eq!(talk_to(&mut world, s, MERCHANT), [nothing()]);

    let nine = [Item::new(13, MOLAR, 9)];
    let bag = |world: &World| unnumbered(&world.player(uid).unwrap().character.bag);
    world.player_mut(uid).unwrap().character.bag = nine.to_vec();
    take_from(&mut world, s, MERCHANT);
    leave(&mut world, s, MERCHANT);
    ask(&mut world, s, QuestAbandonRequest { quest: 48 }.into());
    assert_eq!(bag(&world), nine);

    assert_ne!(take_from(&mut world, s, MERCHANT), []);
    let paid = claim(&mut world, s, 48, vec![]);
    let told = [
        0x3056, 0x304E, 0x304E, 0x30D5, 0x3040, 0x30EC, 0xB04B, 0xB515,
    ];
    assert_eq!(opcodes(&paid), told);
    assert_eq!(bag(&world), [Item::new(13, MOLAR, 2)]);
}

/// The journal of a client that comes into the game counts what is in the bag.
#[test]
fn the_molars_count_after_a_restart() {
    let running = ActiveQuest {
        state: Some(7),
        ..gathered(3, OBJECTIVE_OPEN)
    };
    let done = ActiveQuest {
        quest_type: 0x58,
        state: Some(8),
        target_npcs: vec![MERCHANT],
        ..gathered(7, OBJECTIVE_DONE)
    };
    for (molars, quest) in [(3, running), (7, done)] {
        let (mut world, s, _) = gatherer(vec![Item::new(13, MOLAR, molars)]);
        world.disconnect(s);
        let mut world = on_store(world.take_store(), refdata(), |_| {});
        let s = loading(&mut world, "Hero");
        let sent = frames(&mut world, s);
        let record = own_record(&world, &sent);
        assert_eq!(record.active_quests, Some(vec![quest]));
    }
}
