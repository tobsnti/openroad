//! What NPCs have over them for a character, as its client is told.

use std::collections::BTreeMap;

use bytes::Bytes;
use packets::agent::prelude::TalkRequest;
use packets::agent::quest::{
    QuestAbandonRequest, QuestMarkAdd, QuestMarkRemove, QuestRewardRequest, TalkMenuAnswer,
    QUEST_MARK_COMPLETE, QUEST_MARK_HARD, QUEST_MARK_NEW, QUEST_MARK_OPEN, TALK_FIRST_ENTRY,
};

use super::{hero, hero_among, kill, refdata, with_givers, HUNTRESS, MERCHANT, SOLDIER};
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{self, character, npc, send, steps, wire};
use crate::outfit::SUIT_SLOT;
use crate::quests::tests::{given_refill, given_round, given_to};
use crate::refdata::RefData;
use crate::sight;
use crate::store::{Item, BAG_START};
use crate::world::{SessionId, World};

const COMPLETE: Option<u8> = Some(QUEST_MARK_COMPLETE);
const HARD: Option<u8> = Some(QUEST_MARK_HARD);
const NEW: Option<u8> = Some(QUEST_MARK_NEW);
const OPEN: Option<u8> = Some(QUEST_MARK_OPEN);

/// The client of a hero, and by their numbers the NPC and the kind of each mark it has.
struct Client {
    world: World,
    session: SessionId,
    uid: u32,
    marks: BTreeMap<u32, (u32, u8)>,
}

impl Client {
    fn of(refdata: RefData, level: u8) -> Client {
        let (world, session, uid) = hero_among(refdata, level);
        Client {
            world,
            session,
            uid,
            marks: BTreeMap::new(),
        }
    }

    /// The hero talks to the NPC `model` and chooses the first entry `answers` times.
    fn talks(&mut self, model: u32, answers: usize) {
        let request = TalkRequest {
            unique_id: npc(&self.world, model),
            talk_flag: 2,
        };
        send(&mut self.world, self.session, request);
        steps(&mut self.world, 1);
        for _ in 0..answers {
            let answer = TALK_FIRST_ENTRY;
            send(&mut self.world, self.session, TalkMenuAnswer { answer });
        }
    }

    /// The hero kills the weasels that the soldier asks for.
    fn hunts(&mut self) {
        for _ in 0..14 {
            kill(&mut self.world, self.session, self.uid, 1936);
        }
    }

    /// The marks of the soldier, the trader and the merchant after the next step.
    fn marks(&mut self) -> [Option<u8>; 3] {
        steps(&mut self.world, 1);
        for (opcode, body) in testing::frames(&mut self.world, self.session) {
            let body = Bytes::from(body);
            if opcode == 0x30D6 {
                let mark = QuestMarkAdd::try_from(body).unwrap();
                let over = (mark.target_unique_id.unwrap(), mark.mark);
                assert_eq!(self.marks.insert(mark.mark_id, over), None);
            } else if opcode == 0x30D7 {
                let mark = QuestMarkRemove::try_from(body).unwrap();
                assert!(self.marks.remove(&mark.mark_id).is_some());
            }
        }
        [SOLDIER, HUNTRESS, MERCHANT].map(|model| {
            let model = npc(&self.world, model);
            let marks = self.marks.values().filter(|(npc, _)| *npc == model);
            let kinds: Vec<u8> = marks.map(|&(_, kind)| kind).collect();
            assert!(kinds.len() < 2, "{kinds:?}");
            kinds.first().copied()
        })
    }
}

/// The client is told where the NPCs stand, in whole units, and which ones they are.
#[test]
fn a_client_is_told_of_the_marks_when_it_comes_in() {
    let (mut world, s, _) = hero(3);
    steps(&mut world, 1);
    let mut sent = testing::frames(&mut world, s);
    sent.retain(|(opcode, _)| *opcode == 0x30D6);
    let over = |mark_id, model, mark| QuestMarkAdd {
        mark_id,
        flags: 0x82,
        mark,
        region: 25000,
        x: 350,
        y: 0,
        z: 1400,
        target_unique_id: Some(npc(&world, model)),
    };
    let marks = [
        over(1, SOLDIER, QUEST_MARK_NEW),
        over(2, HUNTRESS, QUEST_MARK_HARD),
        over(3, MERCHANT, QUEST_MARK_HARD),
    ];
    assert_eq!(sent, marks.map(wire));
}

/// The hunt of the soldier is of level 3.
#[test]
fn who_gives_a_quest_is_marked_until_it_is_too_easy() {
    let mut client = Client::of(refdata(), 2);
    for (level, soldier) in [(2, HARD), (3, NEW), (9, NEW), (10, None)] {
        let hero = &mut client.world.player_mut(client.uid).unwrap().character;
        let from = std::mem::replace(&mut hero.level, level);
        client.world.act(|world| world.rose(client.uid, from));
        assert_eq!(client.marks()[0], soldier, "level {level}");
    }
}

/// The soldier gives his hunt to traders only.
#[test]
fn a_suit_changes_the_marks() {
    let mut refdata = with_givers(given_to("5\t-\ttrader"));
    add_suits(&mut refdata);
    let mut client = Client::of(refdata, 5);
    assert_eq!(client.marks(), [None, NEW, HARD]);
    let hero = &mut client.world.player_mut(client.uid).unwrap().character;
    hero.equipment = vec![Item::one(SUIT_SLOT, SUITS[0])];
    client.world.act(|world| world.changed_suit(client.uid));
    assert_eq!(client.marks(), [NEW, NEW, HARD]);
}

#[test]
fn a_mark_follows_its_quest() {
    let mut client = Client::of(refdata(), 5);
    assert_eq!(client.marks(), [NEW, NEW, HARD]);
    client.talks(SOLDIER, 3);
    assert_eq!(client.marks(), [OPEN, NEW, HARD]);
    send(
        &mut client.world,
        client.session,
        QuestAbandonRequest { quest: 5 },
    );
    assert_eq!(client.marks(), [NEW, NEW, HARD]);
    client.talks(SOLDIER, 3);
    client.hunts();
    assert_eq!(client.marks(), [COMPLETE, NEW, HARD]);
    client.talks(SOLDIER, 1);
    let claim = QuestRewardRequest {
        quest: 5,
        chosen: vec![],
    };
    send(&mut client.world, client.session, claim);
    assert_eq!(client.marks(), [None, NEW, HARD]);
}

/// The merchant has the same mark as with a quest while he can have more of what he paid.
#[test]
fn who_has_more_of_what_it_paid_is_marked() {
    let mut client = Client::of(with_givers(given_refill("-")), 5);
    assert_eq!(client.marks()[2], None);
    client.talks(SOLDIER, 3);
    assert_eq!(client.marks()[2], HARD);
    client.talks(MERCHANT, 3);
    assert_eq!(client.marks()[2], OPEN);

    let hero = &mut client.world.player_mut(client.uid).unwrap().character;
    hero.bag = vec![Item::new(BAG_START, 3955, 7)];
    client.talks(MERCHANT, 1);
    let claim = QuestRewardRequest {
        quest: 48,
        chosen: vec![],
    };
    send(&mut client.world, client.session, claim);
    assert_eq!(client.marks()[2], HARD);
}

/// The trader and the merchant have a quest of their own, which the hero is too weak for.
/// Whom to see matters more.
#[test]
fn a_quest_marks_whom_it_sends_to() {
    let mut client = Client::of(with_givers(given_round()), 3);
    assert_eq!(client.marks(), [NEW, HARD, HARD]);
    client.talks(SOLDIER, 4);
    assert_eq!(client.marks(), [OPEN, NEW, NEW]);
    client.talks(HUNTRESS, 3);
    assert_eq!(client.marks(), [OPEN, OPEN, NEW]);
    client.talks(MERCHANT, 2);
    assert_eq!(client.marks(), [COMPLETE, OPEN, HARD]);
}

/// The maps of the client show it there, too.
#[test]
fn a_mark_changes_out_of_sight() {
    let mut client = Client::of(refdata(), 5);
    client.talks(SOLDIER, 3);
    assert_eq!(client.marks(), [OPEN, NEW, HARD]);
    let hero = client.world.player_mut(client.uid).unwrap();
    hero.character.position = character("", 1900.0, 1900.0).position;
    client
        .world
        .act(|world| sight::update(world, &[client.uid]));
    assert!(client.world.known(client.session).is_empty());
    client.hunts();
    assert_eq!(client.marks(), [COMPLETE, NEW, HARD]);
}
