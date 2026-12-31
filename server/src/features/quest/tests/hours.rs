//! What a character has only some time for, and what is given only to a few, by day or once a day.

use packets::agent::character_data::ActiveQuest;
use packets::agent::ingame::ServerTime;
use packets::agent::quest::{
    QuestAbandonRequest, QuestJournalUpdate, QuestNotice, QUEST_UPDATE_ABANDON, QUEST_UPDATE_ADD,
};
use packets::agent::recall::{RecallAnswer, RecallAnswerAck};

use super::{
    ask, change, choose, claim, enter, frames, hero_among, hunt, kill, last_word, limit, nothing,
    notice, offer, take, take_from, talk, time_left, told, with_givers, MERCHANT,
};
use crate::clock::GAME_MINUTE_STEPS;
use crate::features::quest::journal::Journals;
use crate::features::testing::gold::{fall, pickup};
use crate::features::testing::{
    self, character, loading, on_store, own_record, send, shard, steps, wire,
};
use crate::placed::Dropped;
use crate::quests::tests::{given_daily, given_molars_that_spoil, given_times};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// The hero has `minutes` for the hunt.
fn within(minutes: u32) -> RefData {
    with_givers(given_times(&format!("{minutes}\t7\t-\t-\t-\t-")).unwrap())
}

/// What the client is told of the hunt when the hero has it, with the time that is left.
fn timed(packed: u32) -> ActiveQuest {
    ActiveQuest {
        quest_type: 0x1C,
        time_remain: Some(ServerTime { packed }),
        ..hunt()
    }
}

/// An hour and a minute. The client hears every ten minutes how many are left, and when there are
/// none the hunt goes. The soldier has it again.
#[test]
fn a_quest_can_run_out_of_time() {
    let (mut world, s, uid) = hero_among(within(61), 5);
    let taken = QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: 5,
        quest: Some(timed(1 << 15 | 1 << 20)),
    };
    assert_eq!(take(&mut world, s), [wire(taken), last_word("02")]);
    assert_eq!(told(&mut world, s, 60), [limit(1 << 15)]);
    assert_eq!(told(&mut world, s, 60), []);

    let character = world.player(uid).unwrap().character.id;
    let journal = world.state_mut::<Journals>().0.get_mut(character).unwrap();
    journal.left.insert(5, 11);
    assert_eq!(told(&mut world, s, 60), [time_left(10)]);
    assert_eq!(told(&mut world, s, 9 * 60), []);
    let gone = QuestJournalUpdate {
        kind: QUEST_UPDATE_ABANDON,
        quest_id: 5,
        quest: None,
    };
    assert_eq!(told(&mut world, s, 60), [wire(gone), notice("07")]);
    assert_eq!(told(&mut world, s, 60), []);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [offer()]);
}

/// It stands still while the hero is not in the world, also when the server starts again.
#[test]
fn the_time_for_a_quest_is_kept() {
    let (mut world, s, _) = hero_among(within(12), 5);
    take(&mut world, s);
    told(&mut world, s, 60);
    world.disconnect(s);
    told(&mut world, s, 60);
    let mut world = on_store(world.take_store(), within(12), |_| {});
    let session = loading(&mut world, "Hero");
    let sent = frames(&mut world, session);
    let record = own_record(&world, &sent);
    assert_eq!(record.active_quests, Some(vec![timed(11 << 20)]));
}

/// What the soldier says to who asks him for the hunt and leaves then.
fn asked(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    talk(world, session);
    let words = choose(world, session, 0);
    choose(world, session, 1);
    choose(world, session, 0);
    words
}

/// The only place of the day is free again when Hero gives the hunt up, and the next morning. The
/// world starts at eight, and at eight in the evening the soldier has no mark any more.
#[test]
fn a_quest_can_be_for_few_and_only_by_day() {
    let refdata = with_givers(given_times("-\t-\t-\tday\t1\t8").unwrap());
    let heroes = [("Hero", 350.0), ("Rin", 352.0)].map(|(name, x)| Character {
        level: 5,
        max_level: 5,
        ..character(name, x, 1419.0)
    });
    let (mut world, cast) = shard(refdata, |_| {}, heroes.into());
    let (hero, rin) = (cast[0].0, cast[1].0);
    take(&mut world, hero);
    assert_eq!(asked(&mut world, rin), [last_word("08")]);
    ask(&mut world, hero, QuestAbandonRequest { quest: 5 }.into());
    assert_eq!(asked(&mut world, rin), [offer()]);
    take(&mut world, hero);
    assert_eq!(asked(&mut world, rin), [last_word("08")]);

    const HOUR: u64 = 60 * GAME_MINUTE_STEPS;
    testing::frames(&mut world, rin);
    steps(&mut world, 12 * HOUR);
    let mut sent = testing::frames(&mut world, rin).into_iter();
    assert!(sent.any(|(opcode, _)| opcode == 0x30D7));
    assert_eq!(talk(&mut world, rin), [nothing()]);
    steps(&mut world, 8 * HOUR);
    frames(&mut world, rin);
    assert_eq!(asked(&mut world, rin), [offer()]);
}

/// The molars of the tigers are good for a quarter of an hour from the first one on. The hero
/// must walk with them, and has a claw when they are over. The merchant has the quest again.
#[test]
fn what_a_quest_asks_for_can_spoil() {
    const TIGERS: u32 = 48;
    const MOLAR: u32 = 3955;
    const CLAW: u32 = 3956;
    let refdata = with_givers(given_molars_that_spoil());
    let (mut world, s, uid) = hero_among(refdata, 13);
    take_from(&mut world, s, MERCHANT);
    assert_eq!(told(&mut world, s, 60), []);
    assert!(!world.must_walk(uid));

    let left = |minutes: u32| {
        let packed = minutes << 20;
        let blocks = ActiveQuest {
            time_remain: Some(ServerTime { packed }),
            ..Default::default()
        };
        change(TIGERS, 0x04, blocks)
    };
    let molar = Dropped::Item(Item::one(0, MOLAR));
    let molar = fall(&mut world, molar, 350.0, 1419.0);
    send(&mut world, s, pickup(molar));
    assert!(told(&mut world, s, 1).contains(&left(15)));
    let no = RecallAnswer {
        call_id: 1,
        caller_id: 1,
        accept: 0,
    };
    let stays = RecallAnswerAck {
        result: 2,
        error_code: Some(0x18C1),
    };
    assert_eq!(ask(&mut world, s, no.into()), [wire(stays)]);

    assert_eq!(told(&mut world, s, 5 * 60), [left(10)]);
    let gone = QuestJournalUpdate {
        kind: QUEST_UPDATE_ABANDON,
        quest_id: TIGERS,
        quest: None,
    };
    let over = QuestNotice {
        text: "SN_TALK_QNO_CH_SPECIAL_1_07".to_owned(),
    };
    assert_eq!(told(&mut world, s, 10 * 60), [wire(gone), wire(over)]);
    let bag = &world.player(uid).unwrap().character.bag;
    assert_eq!(
        bag.iter().map(|item| item.ref_id).collect::<Vec<_>>(),
        [CLAW]
    );
    assert!(!world.must_walk(uid));
    take_from(&mut world, s, MERCHANT);
    let character = world.player(uid).unwrap().character.id;
    let journal = world.state::<Journals>().0.get(character).unwrap();
    assert!(journal.taken.contains_key(&TIGERS));
}

/// The soldier says so to who did it today, also when the server starts again, and has it on
/// another day.
#[test]
fn a_quest_can_be_done_once_a_day() {
    let (mut world, s, uid) = hero_among(with_givers(given_daily()), 3);
    take(&mut world, s);
    for _ in 0..14 {
        kill(&mut world, s, uid, 1936);
    }
    talk(&mut world, s);
    choose(&mut world, s, 0);
    claim(&mut world, s, 5, vec![]);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("05")]);

    world.disconnect(s);
    let mut world = on_store(world.take_store(), with_givers(given_daily()), |_| {});
    let (s, uid) = enter(&mut world, "Hero");
    frames(&mut world, s);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("05")]);

    choose(&mut world, s, 0);
    let character = world.player(uid).unwrap().character.id;
    let journal = world.state_mut::<Journals>().0.get_mut(character).unwrap();
    journal.finished.get_mut(&5).unwrap().day -= 1;
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [offer()]);
}
