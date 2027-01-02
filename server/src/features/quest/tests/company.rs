//! A party goes into a trial together.

use bytes::Bytes;
use packets::agent::ingame::{InstanceOrder, InvitePetition, PETITION_INSTANCE};
use packets::agent::party::PartyLeave;
use packets::agent::prelude::{ChatUpdate, QuestNotice};

use super::escort::with_worlds;
use super::party::{pair, SHARED};
use super::tools::{bag, cannot, fill, refused, uses, RAG, SKIN as BLOOD, TOOL as LETTER};
use super::trial::go;
use super::*;
use crate::features::testing::{arrive, found_party, send, teleport};
use crate::layer::Layer;
use crate::quests::tests::{given_company, given_foes, given_generals, given_signs};

const WOLF: u32 = 5854;
const TIGER: u32 = 1947;
const WEASEL: u32 = 1937;

/// The horn that calls them, and their signs.
const HORN: u32 = 3955;
const SIGNS: [u32; 2] = [RAG, 3953];

/// The client of who walks asks this.
const WALKS: u16 = 0x7021;

/// Hero and Kiro, who have the letter of the soldier and are in a party that Hero leads.
fn company() -> (World, [(SessionId, u32); 2]) {
    company_for(given_company())
}

/// The two with the quest of `quests`, for which they have what the soldier hands over.
fn company_for(quests: RefData) -> (World, [(SessionId, u32); 2]) {
    let mut refdata = with_worlds(quests);
    for world in refdata.worlds.values_mut() {
        world.players = 8;
    }
    let (mut world, cast) = pair(refdata);
    for (session, _) in cast {
        take(&mut world, session);
    }
    found_party(&mut world, &cast, SHARED);
    for (session, _) in cast {
        frames(&mut world, session);
    }
    (world, cast)
}

/// Hero went in with the letter, and Kiro said that he comes along. They have just arrived.
fn inside() -> (World, [(SessionId, u32); 2]) {
    let (mut world, mut cast) = company();
    uses(&mut world, cast[0].0);
    follow(&mut world, &mut cast);
    (world, cast)
}

/// The soldier sent Hero in, and Kiro said that he comes along. They have just arrived.
fn sent_in() -> (World, [(SessionId, u32); 2]) {
    sent_among(given_foes())
}

/// The same with the quest of `quests`.
fn sent_among(quests: RefData) -> (World, [(SessionId, u32); 2]) {
    let (mut world, mut cast) = company_for(quests);
    talk(&mut world, cast[0].0);
    choose(&mut world, cast[0].0, 0);
    choose(&mut world, cast[0].0, 0);
    follow(&mut world, &mut cast);
    (world, cast)
}

/// Kiro says that he comes along, and both arrive.
fn follow(world: &mut World, cast: &mut [(SessionId, u32); 2]) {
    world.receive(cast[1].0, 0x3080, Bytes::from_static(&[1, 1]));
    both_arrive(world, cast);
}

fn both_arrive(world: &mut World, cast: &mut [(SessionId, u32); 2]) {
    for (session, uid) in cast {
        *uid = arrive(world, *session);
        frames(world, *session);
    }
}

/// The character `uid` kills the only monster of this `model`. Which one that was.
fn kills(world: &mut World, uid: u32, model: u32) -> u32 {
    let foe = the(world, model);
    world.monster_mut(foe).unwrap().hurt(uid, 1);
    world.act(|world| world.killed(uid, foe));
    foe
}

/// Where the trial is.
fn copy() -> Layer {
    Layer::copy(36, 1)
}

/// Where the last foe of the trial with more of them is.
fn beyond() -> Layer {
    Layer::copy(37, 1)
}

/// Where the character of `session` is, or where its client still loads the place.
fn layer(world: &World, session: SessionId) -> Layer {
    let its = |uid: &u32| world.player(*uid).unwrap().session == session;
    let mut all = [copy(), beyond(), Layer::SHARED].into_iter();
    all.find(|layer| world.characters_in(*layer).iter().any(its))
        .unwrap()
}

fn wolf(world: &World) -> u32 {
    the(world, WOLF)
}

/// The monster of this `model`.
fn the(world: &World, model: u32) -> u32 {
    let mut those = world.monsters().filter(|(_, m)| m.ref_id == model);
    those.next().expect("it has come up").0
}

/// `uid` says the text `number` of the quest.
fn says(uid: u32, number: &str) -> (u16, Vec<u8>) {
    wire(ChatUpdate::Npc {
        sender_id: uid,
        message: format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{number}"),
    })
}

/// What the client of `session` shows in the next `seconds` of what is said and of the quest.
fn reads(world: &mut World, session: SessionId, seconds: u64) -> Vec<(u16, Vec<u8>)> {
    steps(world, seconds * STEPS_PER_SECOND);
    let mut read = frames(world, session);
    read.retain(|(opcode, _)| [0x3026, notice("13").0].contains(opcode));
    read
}

#[test]
fn the_leader_goes_at_once_and_the_others_are_asked() {
    let (mut world, [(hers, hero), (his, kiro)]) = company();
    let jid = |uid| world.jid(uid).unwrap();
    let order = InstanceOrder {
        leader: jid(hero),
        kind: 6,
        subject: 0,
        entry: 2,
        unk_u8_0d: 1,
        open: 2 * 60_000,
        empty: 60_000,
        members: vec![jid(hero), jid(kiro)],
    };
    let asked = wire(InvitePetition {
        instance: Some(order),
        ..InvitePetition::new(PETITION_INSTANCE, hero)
    });
    uses(&mut world, hers);
    assert!(frames(&mut world, his).contains(&asked));
    assert_eq!(
        [hers, his].map(|s| layer(&world, s)),
        [copy(), Layer::SHARED]
    );

    world.receive(his, 0x3080, Bytes::from_static(&[1, 1]));
    assert_eq!(layer(&world, his), copy());
}

/// The letter works where the soldier stands and at another place.
#[test]
fn who_cannot_go_in_reads_why() {
    let (mut world, [(hers, _), (his, _)]) = company();
    assert_eq!(uses(&mut world, his), refused(notice("10")));
    teleport(&mut world, hers, 1000.0, 1419.0);
    assert_eq!(uses(&mut world, hers), refused(notice("08")));
    teleport(&mut world, hers, 600.0, 1419.0);
    send(&mut world, his, PartyLeave);
    assert_eq!(uses(&mut world, hers), refused(notice("09")));
}

/// Nobody moves until all is said.
#[test]
fn the_foe_speaks_before_the_fight() {
    let (mut world, [(_, hero), (his, _)]) = inside();
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert!(world.forbids(hero, WALKS));
    let speaker = world.characters_in(copy())[0];
    let said = [says(wolf(&world), "11"), says(speaker, "12"), notice("13")];
    assert_eq!(reads(&mut world, his, 13), said);
    assert!(!world.forbids(hero, WALKS));
}

/// The letters are gone then, and a minute later they are home.
#[test]
fn both_have_passed_when_the_foe_is_dead() {
    let (mut world, cast) = inside();
    steps(&mut world, 16 * STEPS_PER_SECOND);
    let wolf = kills(&mut world, cast[0].1, WOLF);
    for (session, uid) in cast {
        let sent = frames(&mut world, session);
        assert!(sent.contains(&says(wolf, "16")) && sent.contains(&done(5, SOLDIER)));
        assert_eq!(bag(&world, uid), []);
    }
    steps(&mut world, 59 * STEPS_PER_SECOND);
    assert_eq!(layer(&world, cast[1].0), copy());
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!(layer(&world, cast[1].0), Layer::SHARED);
}

/// They keep the letters and can come back with them.
#[test]
fn both_have_lost_when_the_time_is_up() {
    let (mut world, cast) = inside();
    steps(&mut world, 16 * STEPS_PER_SECOND);
    let wolf = wolf(&world);
    let read = reads(&mut world, cast[1].0, 60);
    assert_eq!(read.last(), Some(&says(wolf, "15")));
    steps(&mut world, 12 * STEPS_PER_SECOND);
    for (session, _) in cast {
        assert_eq!(layer(&world, session), Layer::SHARED);
        let uid = arrive(&mut world, session);
        assert_eq!(bag(&world, uid), [(LETTER, 1)]);
    }
}

#[test]
fn who_leaves_the_party_has_to_go() {
    let (mut world, [(_, _), (his, _)]) = inside();
    send(&mut world, his, PartyLeave);
    steps(&mut world, 2 * STEPS_PER_SECOND);
    let text = "UIIT_MSG_QUEST_INS_CONDITION".to_owned();
    assert!(frames(&mut world, his).contains(&wire(QuestNotice { text })));
    assert_eq!(layer(&world, his), copy());
    steps(&mut world, 5 * STEPS_PER_SECOND);
    assert_eq!(layer(&world, his), Layer::SHARED);
}

/// He says why not to who is in no party, or does not lead it.
#[test]
fn the_soldier_sends_the_party_of_its_leader() {
    let (mut world, [(hers, _), (his, _)]) = company_for(given_foes());
    talk(&mut world, his);
    assert_eq!(choose(&mut world, his, 0), [last_word("10")]);
    choose(&mut world, his, 0);
    go(&mut world, hers);
    let asked = opcodes(&frames(&mut world, his));
    assert!(asked.contains(&0x3080), "{asked:x?}");
    assert_eq!(
        [hers, his].map(|s| layer(&world, s)),
        [copy(), Layer::SHARED]
    );
    send(&mut world, his, PartyLeave);
    talk(&mut world, his);
    assert_eq!(choose(&mut world, his, 0), [last_word("09")]);
}

#[test]
fn the_leader_can_stay_where_it_is() {
    let (mut world, [(hers, _), _]) = company_for(given_generals());
    let [asks, goes] = ["04", "08"].map(|n| format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{n}"));
    talk(&mut world, hers);
    let asked = menu(&asks, &[&goes, "SN_TALK_COMMON_DENY"]);
    assert_eq!(choose(&mut world, hers, 0), [asked]);
    assert_eq!(choose(&mut world, hers, 1), [last_word("21")]);
}

/// The tiger comes when the wolf is dead, the weasel a minute after the death of the tiger and in
/// another world. Who is dead then goes home. The letter is gone only in the end.
#[test]
fn one_foe_comes_after_the_other() {
    let (mut world, mut cast) = sent_in();
    let [(hers, _), (his, _)] = cast;
    steps(&mut world, 10 * STEPS_PER_SECOND);
    let wolf = kills(&mut world, cast[0].1, WOLF);
    let sent = frames(&mut world, his);
    assert!(sent.contains(&says(wolf, "16")) && !sent.contains(&done(5, SOLDIER)));
    steps(&mut world, 10 * STEPS_PER_SECOND);
    let tiger = kills(&mut world, cast[1].1, TIGER);
    assert!(frames(&mut world, his).contains(&says(tiger, "18")));
    steps(&mut world, 58 * STEPS_PER_SECOND);
    assert_eq!([hers, his].map(|s| layer(&world, s)), [copy(); 2]);
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!([hers, his].map(|s| layer(&world, s)), [beyond(); 2]);

    both_arrive(&mut world, &mut cast);
    let (hero, kiro) = (cast[0].1, cast[1].1);
    assert_eq!(bag(&world, hero), [(LETTER, 1)]);
    steps(&mut world, 10 * STEPS_PER_SECOND);
    kills(&mut world, kiro, WEASEL);
    for (session, uid) in cast {
        assert!(frames(&mut world, session).contains(&done(5, SOLDIER)));
        assert_eq!(bag(&world, uid), [(BLOOD, 1)]);
    }
    steps(&mut world, 62 * STEPS_PER_SECOND);
    assert_eq!(layer(&world, hers), Layer::SHARED);
}

#[test]
fn who_is_dead_does_not_see_the_next_world() {
    let (mut world, cast) = sent_in();
    for foe in [WOLF, TIGER] {
        steps(&mut world, 10 * STEPS_PER_SECOND);
        kills(&mut world, cast[0].1, foe);
    }
    assert!(crate::features::combat::api::kill(&mut world, cast[1].1));
    steps(&mut world, 62 * STEPS_PER_SECOND);
    let both = cast.map(|(session, _)| layer(&world, session));
    assert_eq!(both, [beyond(), Layer::SHARED]);
}

/// The fight with the wolf began after nine seconds, and that with the tiger has only what is left
/// of the minute.
#[test]
fn the_time_goes_on_with_the_next_foe() {
    let (mut world, cast) = sent_in();
    let his = cast[1].0;
    steps(&mut world, 39 * STEPS_PER_SECOND);
    kills(&mut world, cast[0].1, WOLF);
    frames(&mut world, his);
    let read = reads(&mut world, his, 28);
    let tiger = the(&world, TIGER);
    assert_eq!(read, [says(tiger, "12"), notice("13")]);
    assert_eq!(reads(&mut world, his, 4), [says(tiger, "17")]);
    steps(&mut world, 12 * STEPS_PER_SECOND);
    assert_eq!(layer(&world, his), Layer::SHARED);
}

/// The weasel has what the wolf and the tiger left of the minute.
#[test]
fn one_time_can_be_for_all_foes() {
    let (mut world, cast) = sent_among(given_generals());
    let his = cast[1].0;
    for (seconds, foe) in [(39, WOLF), (10, TIGER)] {
        steps(&mut world, seconds * STEPS_PER_SECOND);
        kills(&mut world, cast[0].1, foe);
    }
    frames(&mut world, his);
    let read = reads(&mut world, his, 18);
    let weasel = the(&world, WEASEL);
    assert_eq!(read, [says(weasel, "12"), notice("13")]);
    assert_eq!(reads(&mut world, his, 4), [says(weasel, "19")]);
}

/// A horn calls the wolf. Kiro kills it, both have its sign, and from then on the horn is for the
/// tiger, which comes elsewhere.
#[test]
fn a_called_one_has_a_sign_for_both() {
    let (mut world, [(hers, hero), (_, kiro)]) = company_for(given_signs());
    uses(&mut world, hers);
    let wolf = wolf(&world);
    assert!(world.more_drops(kiro, wolf).is_empty());
    world.monster_mut(wolf).unwrap().hurt(kiro, 1);
    world.act(|world| world.killed(kiro, wolf));
    assert_eq!(bag(&world, hero), [(HORN, 2), (SIGNS[0], 1)]);
    assert_eq!(bag(&world, kiro), [(HORN, 3), (SIGNS[0], 1)]);
    assert_eq!(uses(&mut world, hers), refused(notice("08")));

    teleport(&mut world, hers, 950.0, 1419.0);
    uses(&mut world, hers);
    the(&world, TIGER);
}

/// The blood makes the letter of both signs. Who has the letter needs no sign any more, and gets
/// no new horns.
#[test]
fn blood_makes_the_letter_of_the_signs() {
    let (mut world, [(hers, hero), _]) = company_for(given_signs());
    let [wolf, tiger] = SIGNS.map(|sign| (sign, 1));
    fill(&mut world, hero, &[(BLOOD, 1), wolf]);
    assert_eq!(uses(&mut world, hers), refused(cannot()));
    fill(&mut world, hero, &[(BLOOD, 1), wolf, tiger]);
    uses(&mut world, hers);
    assert_eq!(bag(&world, hero), [(LETTER, 1)]);

    fill(&mut world, hero, &[(HORN, 1), (LETTER, 1)]);
    assert_eq!(uses(&mut world, hers), refused(cannot()));
    fill(&mut world, hero, &[(LETTER, 1)]);
    talk(&mut world, hers);
    assert_eq!(choose(&mut world, hers, 0), [last_word("04")]);
}
