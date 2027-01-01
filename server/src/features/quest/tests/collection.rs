//! A quest asks for a collection, which a character completes in its collection book.

use packets::agent::character_data::{ActiveQuest, OBJECTIVE_COMPLETED, OBJECTIVE_DONE};
use packets::agent::prelude::ItemUseRequest;
use packets::agent::quest::{QuestJournalUpdate, QUEST_UPDATE_ADD};

use super::{
    choose, done, frames, hero_among, hunted, line, menu, notice, take, talk, told, with_givers,
    SOLDIER,
};
use crate::features::testing::{loading, on_store, opcodes, own_record, send, wire};
use crate::quests::tests::{given_collection, TALISMANS};
use crate::store::Item;
use crate::world::{SessionId, World};

/// A hero with a talisman in each of the slots 13 and 14, which complete the collection.
fn collector() -> (World, SessionId) {
    let (mut world, s, uid) = hero_among(with_givers(given_collection()), 5);
    let held = (13..).zip(TALISMANS);
    let held = held.map(|(slot, talisman)| Item::one(slot, talisman));
    world.player_mut(uid).unwrap().character.bag = held.collect();
    (world, s)
}

/// The hero enters the talisman in `slot`. What its client is told of its quests.
fn enters(world: &mut World, session: SessionId, slot: u8) -> Vec<(u16, Vec<u8>)> {
    let type_id = 0x2E6C;
    send(world, session, ItemUseRequest::Simple { slot, type_id });
    told(world, session, 0)
}

/// The quest as the journal has it when the collection is complete.
fn complete() -> ActiveQuest {
    ActiveQuest {
        quest_type: 0x58,
        state: Some(8),
        target_npcs: vec![SOLDIER],
        ..hunted(1, OBJECTIVE_DONE)
    }
}

/// It is done with the last talisman, and still is after a restart.
#[test]
fn a_quest_can_ask_for_a_collection() {
    let (mut world, s) = collector();
    take(&mut world, s);
    assert_eq!(enters(&mut world, s, 13), []);
    let last = [
        line(hunted(1, OBJECTIVE_COMPLETED)),
        notice("06"),
        done(5, SOLDIER),
    ];
    assert_eq!(enters(&mut world, s, 14), last);

    world.disconnect(s);
    let refdata = with_givers(given_collection());
    let mut world = on_store(world.take_store(), refdata, |_| {});
    let s = loading(&mut world, "Hero");
    let sent = frames(&mut world, s);
    let record = own_record(&world, &sent);
    assert_eq!(record.active_quests, Some(vec![complete()]));
}

/// Who has the collection already is done with the quest as soon as it takes it, and the talk
/// goes on to the reward.
#[test]
fn a_collection_can_be_complete_before_the_quest() {
    let (mut world, s) = collector();
    for slot in [13, 14] {
        assert_eq!(enters(&mut world, s, slot), []);
    }
    talk(&mut world, s);
    choose(&mut world, s, 0);
    let entry = wire(QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: 5,
        quest: Some(complete()),
    });
    let on = menu("SN_TALK_QNO_CH_SOLDIER_EA1_1_02", &["SN_TALK_COMMON_NEXT"]);
    assert_eq!(choose(&mut world, s, 0), [entry, notice("06"), on]);
    assert_eq!(opcodes(&choose(&mut world, s, 0)), [0x3514]);
}
