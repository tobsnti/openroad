//! A character plays a quest in-process.

mod abandon;
mod answers;
mod bet;
mod cage;
mod catch;
mod collection;
mod company;
mod escort;
mod gather;
mod gifts;
mod hearts;
mod hours;
mod marks;
mod party;
mod refill;
mod shrine;
mod slain;
mod snare;
mod steps;
mod tombs;
mod tools;
mod trade;
mod trial;
mod visits;

use packets::agent::character_data::{
    ActiveQuest, QuestObjective, OBJECTIVE_COMPLETED, OBJECTIVE_DONE, OBJECTIVE_OPEN,
};
use packets::agent::ingame::ServerTime;
use packets::agent::prelude::{
    CharacterPointsUpdate, CloseTalkRequest, ReceiveExperience, TalkRequest,
};
use packets::agent::quest::{
    QuestJournalUpdate, QuestNotice, QuestRewardOffer, QuestRewardRequest, TalkMenu,
    TalkMenuAnswer, QUEST_UPDATE_ADD, QUEST_UPDATE_CHANGE, QUEST_UPDATE_END, TALK_FIRST_ENTRY,
};
use packets::Packet;

use super::journal::Journals;
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{
    self, character, enter, loading, npc, on_store, opcodes, own_record, send, shard, steps, wire,
};
use crate::outfit::SUIT_SLOT;
use crate::quests::tests::{given, given_again, given_apart, given_proof, given_to, given_with};
use crate::refdata::{RefData, PARTY};
use crate::registrar::Registrar;
use crate::store::{AccountId, Character, Item};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// The soldier Iyang, who gives the hunt for weasels. It is of level 3.
const SOLDIER: u32 = 2033;

/// The trader Tina, who gives the hunt for wolves. It is of level 5.
const HUNTRESS: u32 = 7500;

/// Who asks for the molars of tigers. It is a quest of level 13.
const MERCHANT: u32 = 2010;

/// The quests that are given, with the three that give them by the hero.
fn refdata() -> RefData {
    with_givers(given())
}

fn with_givers(mut refdata: RefData) -> RefData {
    for model in [SOLDIER, HUNTRESS, MERCHANT] {
        let row = format!("{model}\t25000\t350.0\t0.0\t1400.0");
        refdata.add_npcs(&row).unwrap();
    }
    refdata
}

/// A hero of `level` is in the game.
fn hero(level: u8) -> (World, SessionId, u32) {
    hero_among(refdata(), level)
}

fn hero_among(refdata: RefData, level: u8) -> (World, SessionId, u32) {
    hero_with(refdata, level, |_| {})
}

/// The same, in a server that also has what `extra` registers.
fn hero_with(refdata: RefData, level: u8, extra: fn(&mut Registrar)) -> (World, SessionId, u32) {
    let hero = Character {
        level,
        max_level: level,
        ..character("Hero", 350.0, 1419.0)
    };
    let (world, cast) = shard(refdata, extra, vec![hero]);
    let (session, uid) = cast[0];
    (world, session, uid)
}

/// What the client of `session` was sent since the last call, without the marks over the
/// NPCs.
fn frames(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut sent = testing::frames(world, session);
    sent.retain(|(opcode, _)| ![0x30D6, 0x30D7].contains(opcode));
    sent
}

/// What the client of `session` is sent for `packet`, at once and a step later.
fn ask(world: &mut World, session: SessionId, packet: Packet) -> Vec<(u16, Vec<u8>)> {
    send(world, session, packet);
    steps(world, 1);
    frames(world, session)
}

/// The character wants to talk to the soldier.
fn talk(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    talk_to(world, session, SOLDIER)
}

fn talk_to(world: &mut World, session: SessionId, model: u32) -> Vec<(u16, Vec<u8>)> {
    let request = TalkRequest {
        unique_id: npc(world, model),
        talk_flag: 2,
    };
    ask(world, session, request.into())
}

/// The character leaves the NPC `model` in the middle of the talk.
fn leave(world: &mut World, session: SessionId, model: u32) {
    let unique_id = npc(world, model);
    ask(world, session, CloseTalkRequest { unique_id }.into());
}

/// The character chooses the entry `entry`, from 0, of the last menu.
fn choose(world: &mut World, session: SessionId, entry: u8) -> Vec<(u16, Vec<u8>)> {
    let answer = TALK_FIRST_ENTRY + entry;
    ask(world, session, TalkMenuAnswer { answer }.into())
}

fn claim(
    world: &mut World,
    session: SessionId,
    quest: u32,
    chosen: Vec<u32>,
) -> Vec<(u16, Vec<u8>)> {
    ask(world, session, QuestRewardRequest { quest, chosen }.into())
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

/// The client shows the text `number` of the hunt over the world.
fn notice(number: &str) -> (u16, Vec<u8>) {
    let text = format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{number}");
    wire(QuestNotice { text })
}

/// The NPC has nothing to talk about.
fn nothing() -> (u16, Vec<u8>) {
    (0xB046, vec![2, 5, 0])
}

fn offer() -> (u16, Vec<u8>) {
    menu(
        "SN_TALK_QNO_CH_SOLDIER_EA1_1_01",
        &["SN_TALK_COMMON_ACCEPT", "SN_TALK_COMMON_DENY"],
    )
}

/// The hunt as the journal has it before the first kill: the client shows the
/// line and the state only with the bits 0x08 and 0x10 of the type. The hero did it
/// 0 times of the 1 it can.
fn hunt() -> ActiveQuest {
    ActiveQuest {
        ref_id: 5,
        achievements: 0x10,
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

/// The quest of the merchant is of level 13.
#[test]
fn an_npc_offers_its_quest_from_ten_levels_below_it_on() {
    let quests = menu("SN_NPC_CH_SPECIAL_QS", &["SN_QNO_CH_SPECIAL_1"]);
    let offered = vec![(0xB046, vec![1, 2]), quests];
    for (level, answer) in [(2, vec![nothing()]), (3, offered)] {
        let (mut world, s, _) = hero(level);
        let answered = talk_to(&mut world, s, MERCHANT);
        assert_eq!(answered, answer, "level {level}");
    }
}

/// The list has another level or a country for some. The hero is a Chinese of level 5.
#[test]
fn a_quest_can_be_for_a_level_and_a_country() {
    for (taker, gives) in [("5\t0\t-", true), ("6\t-\t-", false), ("5\t1\t-", false)] {
        let (mut world, s, _) = hero_among(with_givers(given_to(taker)), 5);
        let answered = talk(&mut world, s);
        assert_eq!(answered != [nothing()], gives, "{taker}");
    }
}

/// The list has the suit of a job for some, or one that they are not given in.
#[test]
fn a_quest_can_be_for_a_suit() {
    let [trader, thief, _] = SUITS.map(Some);
    for (taker, suit, gives) in [
        ("trader", trader, true),
        ("trader", thief, false),
        ("trader", None, false),
        ("!trader", trader, false),
        ("!trader", thief, true),
        ("!trader", None, true),
    ] {
        let mut refdata = with_givers(given_to(&format!("5\t-\t{taker}")));
        add_suits(&mut refdata);
        let (mut world, s, uid) = hero_among(refdata, 5);
        let hero = &mut world.player_mut(uid).unwrap().character;
        hero.equipment = suit
            .map(|suit| Item::one(SUIT_SLOT, suit))
            .into_iter()
            .collect();
        let answered = talk(&mut world, s);
        assert_eq!(answered != [nothing()], gives, "{taker} {suit:?}");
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

/// The hero has the hunt for weasels and as many others that the server knows nothing of.
/// With 33 it can only turn down the next.
#[test]
fn a_full_journal_takes_no_quest() {
    let accept = ("SN_TALK_COMMON_ACCEPT", vec![0x30D5, 0x30D4]);
    let full = ("SN_TALK_COMMON_MAXQUEST", vec![0x30D4]);
    for (others, (first, answer)) in [(31, accept), (32, full)] {
        let (mut world, s, uid) = hunter();
        let hero = world.player(uid).unwrap().character.id;
        let journal = world.state_mut::<Journals>().0.get_mut(hero).unwrap();
        let others = (1000..).take(others).map(|id| (id, [(1, 0)].into()));
        journal.taken.extend(others);
        talk_to(&mut world, s, HUNTRESS);
        let offer = menu("SN_TALK_QNO_EU_CONS_5_01", &[first, "SN_TALK_COMMON_DENY"]);
        assert_eq!(choose(&mut world, s, 0), [offer]);
        assert_eq!(opcodes(&choose(&mut world, s, 0)), answer);
    }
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

/// The character takes the hunt for weasels. What its client is sent for that,
/// before it ends the talk.
fn take(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    take_from(world, session, SOLDIER)
}

/// [`take`] with the first quest of the NPC `model`.
fn take_from(world: &mut World, session: SessionId, model: u32) -> Vec<(u16, Vec<u8>)> {
    talk_to(world, session, model);
    choose(world, session, 0);
    let taken = choose(world, session, 0);
    choose(world, session, 0);
    taken
}

/// A hero that took the hunt for weasels, and could take the other.
fn hunter() -> (World, SessionId, u32) {
    let (mut world, s, uid) = hero(5);
    take(&mut world, s);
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

/// A hero that took the hunt and killed `kills` weasels.
fn after(kills: u32) -> (World, SessionId, u32) {
    let (mut world, s, uid) = hunter();
    for _ in 0..kills {
        kill(&mut world, s, uid, 1936);
    }
    (world, s, uid)
}

/// The hunt with `kills`, whose line has the state `line`.
fn hunted(kills: u32, line: u8) -> ActiveQuest {
    let mut quest = hunt();
    quest.objectives[0].tasks = vec![kills];
    quest.objectives[0].state = line;
    quest
}

/// The blocks of the type `quest_type` of the quest `id` changed.
fn change(id: u32, quest_type: u8, blocks: ActiveQuest) -> (u16, Vec<u8>) {
    wire(QuestJournalUpdate {
        kind: QUEST_UPDATE_CHANGE,
        quest_id: id,
        quest: Some(ActiveQuest {
            ref_id: id,
            achievements: 0x10,
            quest_type,
            ..blocks
        }),
    })
}

fn state(id: u32, state: u8) -> (u16, Vec<u8>) {
    let blocks = ActiveQuest {
        state: Some(state),
        ..Default::default()
    };
    change(id, 0x08, blocks)
}

fn line(quest: ActiveQuest) -> (u16, Vec<u8>) {
    let blocks = ActiveQuest {
        objectives: quest.objectives,
        ..Default::default()
    };
    change(quest.ref_id, 0x10, blocks)
}

/// The client shows that so many `minutes` are left for the hunt.
fn time_left(minutes: u32) -> (u16, Vec<u8>) {
    limit(minutes << 20)
}

/// The time for the hunt is `packed`, as the client reads it.
fn limit(packed: u32) -> (u16, Vec<u8>) {
    let blocks = ActiveQuest {
        time_remain: Some(ServerTime { packed }),
        ..Default::default()
    };
    change(5, 0x04, blocks)
}

/// What the client of `session` is told of its quests in the next `seconds`.
fn told(world: &mut World, session: SessionId, seconds: u64) -> Vec<(u16, Vec<u8>)> {
    steps(world, seconds * STEPS_PER_SECOND);
    let mut told = frames(world, session);
    told.retain(|(opcode, _)| [0x30D5, 0x30EC].contains(opcode));
    told
}

/// The quest `id` is done, and the NPC to go to is `npc`.
fn done(id: u32, npc: u32) -> (u16, Vec<u8>) {
    let blocks = ActiveQuest {
        state: Some(8),
        target_npcs: vec![npc],
        ..Default::default()
    };
    change(id, 0x48, blocks)
}

/// Fourteen weasels of either kind. The client learns that the hunt runs with the
/// first, and with the last that it is done and whom to see; none counts after
/// that.
#[test]
fn the_kills_that_a_quest_asks_for_count() {
    const WEASELS: [u32; 2] = [1936, 1937];
    const WOLF: u32 = 5854;
    let (mut world, s, uid) = hunter();
    assert_eq!(kill(&mut world, s, uid, WOLF), []);
    let first = [state(5, 7), line(hunted(1, OBJECTIVE_OPEN))];
    assert_eq!(kill(&mut world, s, uid, WEASELS[0]), first);
    for kills in 2..14 {
        let more = [line(hunted(kills, OBJECTIVE_OPEN))];
        assert_eq!(kill(&mut world, s, uid, WEASELS[kills as usize % 2]), more);
    }
    let last = [
        line(hunted(14, OBJECTIVE_COMPLETED)),
        wire(QuestNotice {
            text: "SN_TALK_QNO_CH_SOLDIER_EA1_1_06".to_owned(),
        }),
        done(5, SOLDIER),
    ];
    assert_eq!(kill(&mut world, s, uid, WEASELS[0]), last);
    assert_eq!(kill(&mut world, s, uid, WEASELS[1]), []);
}

/// The soldier hands over a thing with the hunt. With the last weasel it becomes the proof, which
/// he takes.
#[test]
fn what_comes_with_a_hunt_can_become_its_proof() {
    let (mut world, s, uid) = hero_among(with_givers(given_proof()), 5);
    let things = |world: &World| -> Vec<u32> {
        let bag = &world.player(uid).unwrap().character.bag;
        bag.iter().map(|held| held.ref_id).collect()
    };
    take(&mut world, s);
    for _ in 0..14 {
        assert_eq!(things(&world), [3950]);
        kill(&mut world, s, uid, 1936);
    }
    assert_eq!(things(&world), [3951]);
    talk(&mut world, s);
    choose(&mut world, s, 0);
    claim(&mut world, s, 5, vec![]);
    assert!(things(&world).is_empty());
}

/// The hero kills a monster of this `kind` and `rarity`.
fn kill_of(world: &mut World, uid: u32, kind: u32, rarity: u8) {
    let beside = world.player(uid).unwrap().character.position;
    let prey = world.place_monster(kind, beside).unwrap();
    let monster = world.monster_mut(prey).unwrap();
    monster.data = monster.data.of_rarity(rarity);
    monster.hurt(uid, 1);
    world.act(|world| world.killed(uid, prey));
}

/// How many weasels count for each of two lines of the hunt when a hero killed one
/// of each of these `rarities`.
fn counted(refdata: RefData, rarities: [u8; 5]) -> [u32; 2] {
    let (mut world, s, uid) = hero_among(with_givers(refdata), 5);
    take(&mut world, s);
    for rarity in rarities {
        kill_of(&mut world, uid, 1937, rarity);
    }
    let hero = world.player(uid).unwrap().character.id;
    let journal = world.state::<Journals>().0.get(hero).unwrap();
    [1, 2].map(|line| journal.taken[&5].get(&line).copied().unwrap_or(0))
}

/// Where a quest tells champions from ordinary monsters, each counts for its own
/// line and a giant for neither. That it came up for a party does not matter. For
/// any other quest all of them count.
#[test]
fn a_champion_counts_for_its_own_line() {
    let (champion, giant) = (1, 4);
    let killed = [0, PARTY, champion, champion | PARTY, giant];
    assert_eq!(counted(given_apart(), killed), [2, 2]);
    assert_eq!(counted(given(), killed), [5, 0]);
}

/// The reward is paid before the quest ends, and that before the talk. The
/// soldier has nothing to say then, also not after a restart.
#[test]
fn a_quest_that_is_done_is_paid_once() {
    let (mut world, s, uid) = after(14);
    talk(&mut world, s);
    let ready = QuestRewardOffer {
        quest: 5,
        unused: 4,
        text: "SN_TALK_QNO_CH_SOLDIER_EA1_1_05".to_owned(),
    };
    assert_eq!(choose(&mut world, s, 0), [wire(ready)]);

    let gold = world.player(uid).unwrap().character.gold + 1000;
    let experience = ReceiveExperience {
        exp_origin: npc(&world, SOLDIER),
        experience: 2752,
        sp_exp: 0,
        flags: 0,
        cumulated: None,
        accumulated: None,
        stat_points: None,
    };
    let over = QuestJournalUpdate {
        kind: QUEST_UPDATE_END,
        quest_id: 5,
        quest: None,
    };
    let notice = QuestNotice {
        text: "SN_TALK_COMMON_END".to_owned(),
    };
    let paid = [
        wire(experience),
        wire(CharacterPointsUpdate::Gold {
            amount: gold,
            display: 1,
        }),
        wire(over),
        wire(notice),
        (0xB04B, vec![1]),
        (0xB515, vec![1]),
    ];
    assert_eq!(claim(&mut world, s, 5, vec![]), paid);
    assert_eq!(talk(&mut world, s), [nothing()]);

    world.disconnect(s);
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let s = loading(&mut world, "Hero");
    let sent = frames(&mut world, s);
    let record = own_record(&world, &sent);
    assert_eq!(record.completed_quests, Some(vec![5]));
    assert_eq!(record.active_quests, Some(vec![]));
}

/// They come after the gold, and the client is to show them.
#[test]
fn a_quest_can_give_skill_points() {
    let (mut world, s, _) = after(14);
    world.disconnect(s);
    let refdata = with_givers(given_with("2752\t0\t0", "2752\t0\t1600"));
    let mut world = on_store(world.take_store(), refdata, |_| {});
    let (s, uid) = enter(&mut world, "Hero");
    talk(&mut world, s);
    choose(&mut world, s, 0);
    let paid = claim(&mut world, s, 5, vec![]);
    let points = CharacterPointsUpdate::Sp {
        amount: 1600,
        display: 1,
    };
    assert_eq!(paid[2], wire(points));
    assert_eq!(world.player(uid).unwrap().character.skill_points, 1600);
}

/// The client is told how often the hero did the hunt before, and how often it
/// can, which is 0 for one without an end. A restart forgets neither. A quest that
/// the hero does again is not a finished one.
#[test]
fn a_quest_can_be_done_as_often_as_its_text_says() {
    for (text, times) in [("Available 3 Times", 3), ("Can be repeat", 0)] {
        let quests = || with_givers(given_with("Available 1 Time Only", text));
        let (mut world, mut s, _) = hero_among(quests(), 3);
        for done in 0..3 {
            let quest = ActiveQuest {
                achievements: times << 4 | done,
                ..hunt()
            };
            let entry = QuestJournalUpdate {
                kind: QUEST_UPDATE_ADD,
                quest_id: 5,
                quest: Some(quest.clone()),
            };
            assert_eq!(take(&mut world, s)[0], wire(entry), "{text}");

            world.disconnect(s);
            world = on_store(world.take_store(), quests(), |_| {});
            let (session, uid) = enter(&mut world, "Hero");
            s = session;
            let sent = frames(&mut world, s);
            let record = own_record(&world, &sent);
            assert_eq!(record.completed_quests, Some(vec![]));
            assert_eq!(record.active_quests, Some(vec![quest]));

            for _ in 0..14 {
                kill(&mut world, s, uid, 1936);
            }
            talk(&mut world, s);
            choose(&mut world, s, 0);
            claim(&mut world, s, 5, vec![]);
        }
        assert_eq!(talk(&mut world, s) == [nothing()], times == 3, "{text}");
    }
}

/// To a hero who has done the quest before it says something else.
#[test]
fn an_npc_knows_who_did_its_quest() {
    let (mut world, s, uid) = hero_among(with_givers(given_again()), 3);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [offer()]);

    choose(&mut world, s, 0);
    choose(&mut world, s, 0);
    for _ in 0..14 {
        kill(&mut world, s, uid, 1936);
    }
    talk(&mut world, s);
    choose(&mut world, s, 0);
    claim(&mut world, s, 5, vec![]);

    talk(&mut world, s);
    let again = menu(
        "SN_TALK_QNO_CH_SOLDIER_EA1_1_07",
        &["SN_TALK_COMMON_ACCEPT", "SN_TALK_COMMON_DENY"],
    );
    assert_eq!(choose(&mut world, s, 0), [again]);
}

/// The wolves come after the weasels here, for which the hero has to be paid.
#[test]
fn a_quest_waits_for_the_one_before_it() {
    let (mut world, s, _) = after(14);
    world.disconnect(s);
    let row = |next: &str| format!("QNO_CH_SOLDIER_EA1_1\t<KOR>\t0\t{next}\t");
    let refdata = with_givers(given_with(&row("xxx"), &row("QNO_EU_CONS_5")));
    let mut world = on_store(world.take_store(), refdata, |_| {});
    let (s, _) = enter(&mut world, "Hero");
    frames(&mut world, s);
    assert_eq!(talk_to(&mut world, s, HUNTRESS), [nothing()]);

    talk(&mut world, s);
    choose(&mut world, s, 0);
    claim(&mut world, s, 5, vec![]);
    let wolves = menu("SN_NPC_EU_SPECIAL_QS", &["SN_QNO_EU_CONS_5"]);
    let offered = [(0xB046, vec![1, 2]), wolves];
    assert_eq!(talk_to(&mut world, s, HUNTRESS), offered);
}

/// Neither before the quest is done, nor from another NPC, nor for a quest that
/// the hero did not take. The hunt has no item to choose from.
#[test]
fn a_reward_that_is_not_due_is_refused() {
    for (kills, from, quest, chosen, code) in [
        (13, SOLDIER, 5, vec![], 1),
        (14, HUNTRESS, 5, vec![], 1),
        (14, HUNTRESS, 154, vec![], 1),
        (14, SOLDIER, 5, vec![9], 2),
    ] {
        let (mut world, s, uid) = after(kills);
        let before = world.player(uid).unwrap().character.clone();
        talk_to(&mut world, s, from);
        let refused = [(0xB04B, vec![1]), (0xB515, vec![2, code])];
        assert_eq!(claim(&mut world, s, quest, chosen), refused);
        assert_eq!(world.player(uid).unwrap().character, before);
    }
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
        let (mut world, s, _) = after(kills);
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
