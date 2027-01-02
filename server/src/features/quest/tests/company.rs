//! A party goes into a trial together.

use bytes::Bytes;
use packets::agent::ingame::{InstanceOrder, InvitePetition, PETITION_INSTANCE};
use packets::agent::party::PartyLeave;
use packets::agent::prelude::{ChatUpdate, QuestNotice};

use super::party::{pair, SHARED};
use super::tools::{bag, cannot, fill, refused, uses, RAG, SKIN as BLOOD, TOOL as LETTER};
use super::trial::with_world;
use super::*;
use crate::features::testing::{arrive, found_party, send, teleport};
use crate::layer::Layer;
use crate::quests::tests::{given_company, given_signs};

const WOLF: u32 = 5854;
const TIGER: u32 = 1947;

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
    let mut refdata = with_world(quests);
    refdata.worlds.get_mut(&36).unwrap().players = 8;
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
    world.receive(cast[1].0, 0x3080, Bytes::from_static(&[1, 1]));
    for (session, uid) in &mut cast {
        *uid = arrive(&mut world, *session);
        frames(&mut world, *session);
    }
    (world, cast)
}

/// Where the trial is.
fn copy() -> Layer {
    Layer::copy(36, 1)
}

/// Where the character of `session` is, or where its client still loads the place.
fn layer(world: &World, session: SessionId) -> Layer {
    let its = |uid: &u32| world.player(*uid).unwrap().session == session;
    let mut both = [copy(), Layer::SHARED].into_iter();
    both.find(|layer| world.characters_in(*layer).iter().any(its))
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

#[test]
fn who_cannot_go_in_reads_why() {
    let (mut world, [(hers, _), (his, _)]) = company();
    assert_eq!(uses(&mut world, his), refused(notice("10")));
    teleport(&mut world, hers, 1000.0, 1419.0);
    assert_eq!(uses(&mut world, hers), refused(notice("08")));
    teleport(&mut world, hers, 350.0, 1419.0);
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
    let (wolf, hero) = (wolf(&world), cast[0].1);
    world.monster_mut(wolf).unwrap().hurt(hero, 1);
    world.act(|world| world.killed(hero, wolf));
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
