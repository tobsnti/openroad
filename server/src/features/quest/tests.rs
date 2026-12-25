//! A character takes a quest from its NPC in-process.

use packets::agent::character_data::{ActiveQuest, QuestObjective, OBJECTIVE_OPEN};
use packets::agent::prelude::TalkRequest;
use packets::agent::quest::{
    QuestJournalUpdate, TalkMenu, TalkMenuAnswer, QUEST_UPDATE_ADD, TALK_FIRST_ENTRY,
};
use packets::Packet;

use super::journal::Journals;
use crate::features::testing::{
    character, frames, loading, npc, on_store, own_record, send, shard, steps, wire,
};
use crate::quests::tests::given;
use crate::refdata::RefData;
use crate::store::{AccountId, Character};
use crate::world::{SessionId, World};

/// The soldier Iyang, who gives the hunt for weasels from level 3 on.
const SOLDIER: u32 = 2033;

/// The quests that are given, with the soldier by the hero.
fn refdata() -> RefData {
    let mut refdata = given();
    let soldier = "2033\t25000\t350.0\t0.0\t1400.0";
    refdata.add_npcs(soldier).unwrap();
    refdata
}

/// A hero of `level` is in the game.
fn hero(level: u8) -> (World, SessionId, u32) {
    let hero = Character {
        level,
        max_level: level,
        ..character("Hero", 350.0, 1419.0)
    };
    let (world, cast) = shard(refdata(), |_| {}, vec![hero]);
    let (session, uid) = cast[0];
    (world, session, uid)
}

/// What the client of `session` is sent for `packet`, at once and a step later.
fn ask(world: &mut World, session: SessionId, packet: Packet) -> Vec<(u16, Vec<u8>)> {
    send(world, session, packet);
    steps(world, 1);
    frames(world, session)
}

/// The character wants to talk to the soldier.
fn talk(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let request = TalkRequest {
        unique_id: npc(world, SOLDIER),
        talk_flag: 2,
    };
    ask(world, session, request.into())
}

/// The character chooses the entry `entry`, from 0, of the last menu.
fn choose(world: &mut World, session: SessionId, entry: u8) -> Vec<(u16, Vec<u8>)> {
    let answer = TALK_FIRST_ENTRY + entry;
    ask(world, session, TalkMenuAnswer { answer }.into())
}

fn menu(text: &str, entries: &[&str]) -> (u16, Vec<u8>) {
    wire(TalkMenu::List {
        text: text.to_owned(),
        entries: entries.iter().map(|&key| key.to_owned()).collect(),
    })
}

/// The text `number` of the hunt, after which there is only to go.
fn last_word(number: &str) -> (u16, Vec<u8>) {
    let text = format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{number}");
    menu(&text, &["SN_TALK_COMMON_OK"])
}

fn offer() -> (u16, Vec<u8>) {
    menu(
        "SN_TALK_QNO_CH_SOLDIER_EA1_1_01",
        &["SN_TALK_COMMON_ACCEPT", "SN_TALK_COMMON_DENY"],
    )
}

/// The hunt as the journal has it before the first kill: the client shows the
/// line and the state only with the bits 0x08 and 0x10 of the type.
fn hunt() -> ActiveQuest {
    ActiveQuest {
        ref_id: 5,
        achievements: 0,
        auto_share_required: 0,
        quest_type: 0x18,
        time_remain: None,
        state: Some(1),
        objectives: vec![QuestObjective {
            id: 1,
            state: OBJECTIVE_OPEN,
            name: "SN_CON_QNO_CH_SOLDIER_EA1_1".to_owned(),
            counted: true,
            tasks: vec![0],
        }],
        target_npcs: Vec::new(),
    }
}

#[test]
fn an_npc_offers_its_quest_from_the_level_on() {
    let refused = vec![(0xB046, vec![2, 5, 0])];
    let quests = menu("SN_NPC_CH_SOLDIER_EA1_QS", &["SN_QNO_CH_SOLDIER_EA1_1"]);
    let offered = vec![(0xB046, vec![1, 2]), quests];
    for (level, answer) in [(2, refused), (3, offered)] {
        let (mut world, s, _) = hero(level);
        assert_eq!(talk(&mut world, s), answer, "level {level}");
    }
}

/// The journal of the client has the quest before the NPC says that it is taken.
/// The NPC talks about it from then on, but does not give it again.
#[test]
fn a_character_takes_a_quest() {
    let (mut world, s, _) = hero(3);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [offer()]);
    let entry = wire(QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: 5,
        quest: Some(hunt()),
    });
    assert_eq!(choose(&mut world, s, 0), [entry, last_word("02")]);
    assert_eq!(choose(&mut world, s, 0), [(0xB04B, vec![1])]);

    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("04")]);
}

#[test]
fn a_denied_quest_is_offered_again() {
    let (mut world, s, _) = hero(3);
    talk(&mut world, s);
    choose(&mut world, s, 0);
    assert_eq!(choose(&mut world, s, 1), [last_word("03")]);
    choose(&mut world, s, 0);

    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [offer()]);
}

/// The hero of the hunt, whose client has left.
fn hunter() -> (World, Character) {
    let (mut world, s, uid) = hero(3);
    talk(&mut world, s);
    choose(&mut world, s, 0);
    choose(&mut world, s, 0);
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(s);
    (world, character)
}

/// A server that starts without the quests shows none, and keeps what is stored.
#[test]
fn a_taken_quest_outlives_a_restart() {
    let (mut world, _) = hunter();
    for (refdata, quests) in [(RefData::default(), vec![]), (refdata(), vec![hunt()])] {
        world = on_store(world.take_store(), refdata, |_| {});
        let session = loading(&mut world, "Hero");
        let sent = frames(&mut world, session);
        let record = own_record(&world, &sent);
        assert_eq!(record.active_quests, Some(quests));
        world.disconnect(session);
    }
}

/// The store would refuse to erase Hero with a row left.
#[test]
fn an_erased_character_leaves_no_quest() {
    let (mut world, character) = hunter();
    world.act(|world| world.erase_character(AccountId(1), &character));
    let world = on_store(world.take_store(), refdata(), |_| {});
    assert_eq!(world.state::<Journals>().0.iter().count(), 0);
}
