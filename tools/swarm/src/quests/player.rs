//! One bot that plays quests, one step after the other.
//!
//! Idea: a step sends what a player's client would and waits for the answer that it takes, so a
//! quest reads from top to bottom ([`Player::quest`]). Whatever else the server says only changes
//! what the bot knows of itself ([`Own`]). A step without its answer ends the quest, and one
//! with more or less than the book has is an error, after which it goes on.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::character_data::{parse_character_info, ActiveQuest, InventoryItem, ItemTypeData};
use packets::agent::ingame::{
    ActionCommand, ActionTarget, CharacterPointsUpdate, CloseTalkRequest, CloseTalkResponse,
    GmCommand, InviteResponse, LogoutRequest, ObjectActionRequest, ObjectActionUpdate,
    PartyInviteRequest, SelectEntityRequest, TalkRequest, TalkResponse,
};
use packets::agent::inventory::{
    InventoryOperationRequest, InventoryOperationResult, ItemDropRequest,
};
use packets::agent::party::PartyCreationRequest;
use packets::agent::quest::{
    QuestAbandonRequest, QuestAbandonResponse, QuestRewardRequest, QuestRewardResponse, TalkMenu,
    TalkMenuAnswer, QUEST_FINISHED, TALK_FIRST_ENTRY,
};
use packets::Packet;

use super::book::{Book, Goal, Quest, Stack, Taker, Task};
use super::{Creature, End, Place, Quests, SHARED};
use crate::matches::{apart, nearest, At};

/// The server answers within so long, the menu of an NPC that has one, a world that loads and a
/// monster that a blow is for.
const ANSWERS: Duration = Duration::from_secs(10);
const NAMES: Duration = Duration::from_secs(2);
const LOADS: Duration = Duration::from_secs(30);
const FALLS: Duration = Duration::from_secs(20);
/// How long it waits for the others of its party.
const MEETS: Duration = Duration::from_secs(1800);
/// How long it listens before it looks again.
const LOOKS: Duration = Duration::from_millis(300);
/// So many blows and grips that bring nothing are too many. The rarest piece comes with one kill in
/// ten.
const IDLE: u32 = 150;
/// How many monsters it calls at a time.
const CALLS: u32 = 20;
/// The service of an NPC that a talk is.
const TALK: u8 = 2;
/// The first slot of the bag.
const BAG: u8 = 13;

const ACCEPT: &str = "SN_TALK_COMMON_ACCEPT";
const DENY: &str = "SN_TALK_COMMON_DENY";
const OK: &str = "SN_TALK_COMMON_OK";

const SPAWN: u16 = 0x3015;
const SPAWNS: u16 = 0x3019;

/// The state of a quest whose goals are reached, and of a goal that is.
const REACHED: u8 = 8;
const DONE: u8 = 0;

/// What a bot plays over: its connection, and in a test the answers of a server.
pub trait Line {
    fn send(&mut self, packet: Packet) -> Result<(), String>;
    /// The next packet within `wait`, if one comes.
    fn next(&mut self, wait: Duration) -> Result<Option<(u16, Bytes)>, String>;
    /// It logs in, anew if it is in the world. The character data that its world begins with.
    fn enter(&mut self) -> Result<Bytes, String>;
}

/// What the server told a bot of itself.
#[derive(Default)]
struct Own {
    /// None while a world loads.
    uid: Option<u32>,
    who: Taker,
    gold: u64,
    points: u32,
    /// The EXP that it got since the bot last looked.
    exp: i64,
    /// Whether it was told since then that a quest is finished.
    finished: bool,
    slots: u8,
    bag: BTreeMap<u8, Stack>,
    journal: BTreeMap<u32, ActiveQuest>,
    /// The packets that showed it who and what is near.
    shown: Vec<Bytes>,
}

/// What an NPC says until there is something to answer.
#[derive(Debug, PartialEq)]
enum Said {
    Answers(Vec<String>),
    /// It has the reward of this quest ready.
    Reward(u32),
}

pub struct Player<'a, L> {
    quests: &'a Quests,
    line: &'a mut L,
    /// Its number among all bots that play quests.
    me: usize,
    own: Own,
    /// Where it was brought and still stands.
    at: Option<Place>,
    quest: String,
    step: &'static str,
    /// Why a blow or a grip last came to nothing.
    refusal: String,
    /// Which monsters it plays with only stand where it called them.
    called: Option<String>,
}

fn stack(item: &InventoryItem) -> Stack {
    match item.data {
        ItemTypeData::Expendable { stack_count, .. } => (item.ref_id, stack_count),
        _ => (item.ref_id, 1),
    }
}

impl Own {
    fn begins(&mut self, book: &Book, raw: &[u8]) {
        let info = parse_character_info(raw, None, book);
        if let Some(stats) = info.stats {
            self.who.level = stats.level;
            (self.gold, self.points) = (stats.gold, stats.skill_points);
        }
        self.slots = info.inventory_size.unwrap_or_default();
        let items = info.inventory.unwrap_or_default();
        self.bag = items.iter().map(|item| (item.slot, stack(item))).collect();
        let quests = info.active_quests.unwrap_or_default().into_iter();
        self.journal = quests.map(|quest| (quest.ref_id, quest)).collect();
        for quest in info.completed_quests.unwrap_or_default() {
            self.who.done.entry(quest).or_insert(1);
        }
    }

    fn hear(&mut self, book: &Book, packet: &Packet) {
        match packet {
            Packet::GameReset(_) => {
                self.uid = None;
                self.shown.clear();
            }
            Packet::CelestialPosition(own) => self.uid = Some(own.unique_id),
            Packet::CharacterDataBody(body) => self.begins(book, &body.raw),
            Packet::QuestJournalUpdate(update) => match &update.quest {
                Some(quest) => {
                    self.journal.insert(update.quest_id, quest.clone());
                }
                None => {
                    self.journal.remove(&update.quest_id);
                }
            },
            Packet::QuestNotice(notice) => self.finished |= notice.text == QUEST_FINISHED,
            Packet::ReceiveExperience(gain) => {
                self.exp += gain.experience;
                self.who.level += u8::from(gain.stat_points.is_some());
            }
            Packet::CharacterPointsUpdate(CharacterPointsUpdate::Gold { amount, .. }) => {
                self.gold = *amount
            }
            Packet::CharacterPointsUpdate(CharacterPointsUpdate::Sp { amount, .. }) => {
                self.points = *amount
            }
            Packet::InventoryOperationResponse(answer) => match &answer.operation {
                Some(
                    InventoryOperationResult::Removed { slot, .. }
                    | InventoryOperationResult::Drop { slot },
                ) => {
                    self.bag.remove(slot);
                }
                Some(gained) => {
                    let item = gained.pickup_item(book);
                    self.bag.extend(item.map(|item| (item.slot, stack(&item))));
                }
                None => {}
            },
            _ => {}
        }
    }

    fn has(&self, item: u32) -> u64 {
        let own = self.bag.values().filter(|(of, _)| *of == item);
        own.map(|(_, pieces)| u64::from(*pieces)).sum()
    }

    /// How many slots of the bag are free.
    fn room(&self) -> usize {
        let taken = self.bag.range(BAG..).count();
        usize::from(self.slots.saturating_sub(BAG)).saturating_sub(taken)
    }

    /// How far a goal of a quest is, and whether it is reached.
    fn count(&self, quest: u32, goal: &Goal) -> (u32, bool) {
        let running = self.journal.get(&quest);
        let mut lines = running.into_iter().flat_map(|quest| &quest.objectives);
        let line = lines.find(|line| line.name == goal.line);
        line.map_or((0, false), |line| {
            (line.tasks.iter().sum(), line.state == DONE)
        })
    }
}

impl<'a, L: Line> Player<'a, L> {
    pub fn new(quests: &'a Quests, line: &'a mut L, me: usize) -> Player<'a, L> {
        let country = quests.side(me).country;
        let who = Taker {
            country,
            ..Taker::default()
        };
        Player {
            quests,
            line,
            me,
            own: Own {
                who,
                ..Own::default()
            },
            at: None,
            quest: "-".to_owned(),
            step: "enter",
            refusal: String::new(),
            called: None,
        }
    }

    /// Plays one chain of quests after the other, until none is left.
    pub fn plays(&mut self) -> Result<(), String> {
        self.enters()?;
        self.asks_admin(&format!("gm {} 2", self.uid()?))?;
        self.gathers()?;
        loop {
            let meeting = self.meets()?;
            let Some(chain) = self.quests.chain(self.me, meeting) else {
                return Ok(());
            };
            for link in chain.0 {
                let quest = self.quests.book.quests[link.quest].clone();
                (self.quest, self.called) = (quest.code.clone(), None);
                let end = match quest.beyond(&self.own.who) {
                    Some(why) => End::Beyond(why),
                    None => match self.quest(&quest, link.answer) {
                        Ok(()) => self.called.take().map_or(End::Played, End::Beyond),
                        Err(why) => End::Stuck(self.step, why),
                    },
                };
                let stuck = matches!(end, End::Stuck(..));
                self.quests.ends(&quest.code, end);
                if stuck {
                    self.frees(quest.id)?;
                    if self.quests.sits_out(self.me) {
                        break;
                    }
                }
            }
        }
    }

    /// After a step that did not come out, it logs in again and gives the quest up.
    fn frees(&mut self, quest: u32) -> Result<(), String> {
        self.enters()?;
        if self.own.journal.contains_key(&quest) {
            self.send(QuestAbandonRequest { quest })?;
            let gone = |_: &Packet, own: &Own| (!own.journal.contains_key(&quest)).then_some(Ok(()));
            if let Err(why) = self.within(ANSWERS, "0xB0D9", gone) {
                self.tells(&why);
            }
        }
        Ok(())
    }
