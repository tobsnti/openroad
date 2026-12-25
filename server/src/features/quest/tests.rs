//! A character plays a quest in-process.

use packets::agent::character_data::{
    ActiveQuest, QuestObjective, OBJECTIVE_COMPLETED, OBJECTIVE_DONE, OBJECTIVE_OPEN,
};
use packets::agent::prelude::TalkRequest;
use packets::agent::quest::{
    QuestJournalUpdate, QuestNotice, TalkMenu, TalkMenuAnswer, QUEST_UPDATE_ADD,
    QUEST_UPDATE_CHANGE, TALK_FIRST_ENTRY,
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

/// A hero that took the hunt.
fn hunter() -> (World, SessionId, u32) {
    let (mut world, s, uid) = hero(3);
    talk(&mut world, s);
    choose(&mut world, s, 0);
    choose(&mut world, s, 0);
    (world, s, uid)
}

/// What the client of `session` is told of its quests when the character `uid`
/// kills a monster of `kind`.
fn kill(world: &mut World, session: SessionId, uid: u32, kind: u32) -> Vec<(u16, Vec<u8>)> {
    let beside = world.player(uid).unwrap().character.position;
    let prey = world.place_monster(kind, beside).unwrap();
    world.monster_mut(prey).unwrap().hurt(uid, 1);
    world.act(|world| world.killed(uid, prey));
    let mut told = frames(world, session);
    told.retain(|(opcode, _)| [0x30D5, 0x30EC].contains(opcode));
    told
}

/// The hunt with `kills`, whose line has the state `line`.
fn hunted(kills: u32, line: u8) -> ActiveQuest {
    let mut quest = hunt();
    quest.objectives[0].tasks = vec![kills];
    quest.objectives[0].state = line;
    quest
}

/// The blocks of the type `quest_type` of the hunt changed.
fn change(quest_type: u8, blocks: ActiveQuest) -> (u16, Vec<u8>) {
    wire(QuestJournalUpdate {
        kind: QUEST_UPDATE_CHANGE,
        quest_id: 5,
        quest: Some(ActiveQuest {
            ref_id: 5,
            quest_type,
            ..blocks
        }),
    })
}

/// Fourteen weasels of either kind. The client learns that the hunt runs with the
/// first, and with the last that it is done and whom to see; none counts after
/// that.
#[test]
fn the_kills_that_a_quest_asks_for_count() {
    const WEASELS: [u32; 2] = [1936, 1937];
    const WOLF: u32 = 5854;
    let state = |state| ActiveQuest {
        state: Some(state),
        ..Default::default()
    };
    let line = |kills, line| ActiveQuest {
        objectives: hunted(kills, line).objectives,
        ..Default::default()
    };
    let (mut world, s, uid) = hunter();
    assert_eq!(kill(&mut world, s, uid, WOLF), []);
    let first = [
        change(0x08, state(7)),
        change(0x10, line(1, OBJECTIVE_OPEN)),
    ];
    assert_eq!(kill(&mut world, s, uid, WEASELS[0]), first);
    for kills in 2..14 {
        let more = [change(0x10, line(kills, OBJECTIVE_OPEN))];
        assert_eq!(kill(&mut world, s, uid, WEASELS[kills as usize % 2]), more);
    }
    let soldier = ActiveQuest {
        target_npcs: vec![SOLDIER],
        ..state(8)
    };
    let last = [
        change(0x10, line(14, OBJECTIVE_COMPLETED)),
        wire(QuestNotice {
            text: "SN_TALK_QNO_CH_SOLDIER_EA1_1_06".to_owned(),
        }),
        change(0x48, soldier),
    ];
    assert_eq!(kill(&mut world, s, uid, WEASELS[0]), last);
    assert_eq!(kill(&mut world, s, uid, WEASELS[1]), []);
}

/// A server that starts without the quests shows none, and keeps what is stored.
#[test]
fn a_quest_outlives_a_restart() {
    let running = |kills| ActiveQuest {
        state: Some(7),
        ..hunted(kills, OBJECTIVE_OPEN)
    };
    let done = ActiveQuest {
        quest_type: 0x58,
        state: Some(8),
        target_npcs: vec![SOLDIER],
        ..hunted(14, OBJECTIVE_DONE)
    };
    for (kills, quest) in [(0, hunt()), (13, running(13)), (14, done)] {
        let (mut world, s, uid) = hunter();
        for _ in 0..kills {
            kill(&mut world, s, uid, 1936);
        }
        world.disconnect(s);
        for (refdata, quests) in [(RefData::default(), vec![]), (refdata(), vec![quest])] {
            world = on_store(world.take_store(), refdata, |_| {});
            let session = loading(&mut world, "Hero");
            let sent = frames(&mut world, session);
            let record = own_record(&world, &sent);
            assert_eq!(record.active_quests, Some(quests));
            world.disconnect(session);
        }
    }
}

/// The store would refuse to erase Hero with a row left.
#[test]
fn an_erased_character_leaves_no_quest() {
    let (mut world, s, uid) = hunter();
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(s);
    world.act(|world| world.erase_character(AccountId(1), &character));
    let world = on_store(world.take_store(), refdata(), |_| {});
    assert_eq!(world.state::<Journals>().0.iter().count(), 0);
}
