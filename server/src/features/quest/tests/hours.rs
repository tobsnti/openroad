//! What a character has only some time for, and what is given only to a few and by day.

use packets::agent::character_data::ActiveQuest;
use packets::agent::ingame::ServerTime;
use packets::agent::quest::{
    QuestAbandonRequest, QuestJournalUpdate, QUEST_UPDATE_ABANDON, QUEST_UPDATE_ADD,
};

use super::{
    ask, choose, frames, hero_among, hunt, last_word, limit, nothing, notice, offer, take, talk,
    time_left, told, with_givers,
};
use crate::clock::GAME_MINUTE_STEPS;
use crate::features::quest::journal::Journals;
use crate::features::testing::{
    self, character, loading, on_store, own_record, shard, steps, wire,
};
use crate::quests::tests::given_times;
use crate::refdata::RefData;
use crate::store::Character;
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
