//! What the goods of the special sale (3-3-8-2) ask besides what any trade good does: a trader
//! whose quest is done, a sale that is on, and ten minutes since the last such buy
//! [F OpenVSRO, e404152d5].
//!
//! Idea: only the locks are kept. Whether the sale is on follows from the time of day and the
//! periods in `server/data/special_goods_sale.tsv`, and whether a quest is still to do is for
//! the module that has the quests to say ([`Registrar::quest_to_do`]). A quest that this server
//! does not give holds nobody up, so these traders deal with everybody until it gives theirs.
//! A lock is kept by character, as it outlasts the session. It is not stored: a restart of the
//! server ends it. Everybody in the game hears when the sale enters a new part of a period.

use std::collections::BTreeMap;

use bytes::Bytes;
use packets::agent::ingame::NoticeUpdate;
use packets::agent::wait::WaitUpdate;
use packets::Packet;

use super::character;
use crate::clock::unix_now;
use crate::registrar::Registrar;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::{SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Sale>();
    r.state::<Announced>();
    r.state::<Locks>();
    r.timer(Stage::Timers, announce);
    r.on_talk_end(|world, uid, _| renew(world, uid));
    r.on_enter(resume);
}

/// The quest of the trader is still to do.
const QUEST_NOT_DONE: u16 = 0x18B0;
/// The goods are sold only in a sale, and none is on.
const NO_SALE: u16 = 0x18AF;
/// The last buy of such goods is less than ten minutes ago.
const LOCKED: u16 = 0x18D1;

/// The traders that want a quest done, by the code names of their NPCs, and the quests by
/// theirs [F OpenVSRO, e404152d5]. All goods of a trade ask for it, not those of the sale alone.
const QUESTS: [(&str, &str); 5] = [
    ("NPC_CH_SPECIAL2", "QNO_TRADE_CH_SPECIAL2_1"),
    ("NPC_WC_SPECIAL2", "QNO_TRADE_WC_SPECIAL2_1"),
    ("NPC_TK_SPECIAL", "QNO_TRADE_TK_SPECIAL_1"),
    ("NPC_RM_SPECIAL", "QNO_TRADE_RM_SPECIAL_1"),
    ("NPC_AM_SPECIAL", "QNO_TRADE_AM_SPECIAL_1"),
];

/// Whether the character `uid` may buy `item` of the trader with the model `trader`, or the
/// code of the refusal. The original asks the quest first, then whether the sale is on, and then
/// for the lock; the last two only for the goods of the sale [F OpenVSRO, e404152d5].
pub(super) fn may_buy(world: &World, uid: u32, trader: u32, item: u32) -> Result<(), u16> {
    quest_done(world, uid, trader)?;
    if !world.refdata().is_special_good(item) {
        return Ok(());
    }
    if !selling(world) {
        return Err(NO_SALE);
    }
    match locked(world, uid) {
        true => Err(LOCKED),
        false => Ok(()),
    }
}

/// Whether the character `uid` may sell goods to the trader with the model `trader`, as far as
/// the quest goes.
pub(super) fn may_sell(world: &World, uid: u32, trader: u32) -> Result<(), u16> {
    quest_done(world, uid, trader)
}

fn quest_done(world: &World, uid: u32, trader: u32) -> Result<(), u16> {
    let name = world.refdata().code_name(trader);
    let asked = QUESTS.iter().find(|(npc, _)| Some(*npc) == name);
    match asked {
        Some((_, quest)) if world.has_quest_to_do(uid, quest) => Err(QUEST_NOT_DONE),
        _ => Ok(()),
    }
}

const DAY: u64 = 24 * 60 * 60;

/// How long a period of the sale is only announced, in seconds [F OpenVSRO, e404152d5].
const OPENS_AFTER: u64 = 30 * 60;

const PERIODS: &str = include_str!("../../../data/special_goods_sale.tsv");

/// A period of the sale: it comes every day at `start`, in seconds after midnight, and lasts
/// `length` seconds.
#[derive(Clone, Copy)]
pub(super) struct Period {
    pub(super) start: u32,
    pub(super) length: u32,
}

/// Where in the sale a moment lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// No period goes on.
    Closed,
    /// A period began, and the goods are not on sale yet.
    Ready,
    /// The goods are on sale.
    Selling,
}

/// The periods of the sale.
pub(super) struct Sale {
    pub(super) periods: Vec<Period>,
}

impl Default for Sale {
    /// As the file has them. A mistake in it panics here, so the first test that builds a world
    /// finds it.
    fn default() -> Sale {
        let rows = PERIODS
            .lines()
            .filter(|row| !row.is_empty() && !row.starts_with('#'));
        let number = |text: &str| text.parse::<u32>().expect("a number");
        let period = |row: &str| {
            let (start, length) = row.split_once('\t').expect("a start and a length");
            let (hour, minute) = start.split_once(':').expect("a start is hh:mm");
            Period {
                start: number(hour) * 3600 + number(minute) * 60,
                length: number(length),
            }
        };
        Sale {
            periods: rows.map(period).collect(),
        }
    }
}

impl Sale {
    /// Where the moment `unix`, in seconds since 1970, lies in the sale.
    pub(super) fn phase(&self, unix: u64) -> Phase {
        let of_day = unix % DAY;
        let into = |period: &Period| {
            let since = (of_day + DAY - u64::from(period.start)) % DAY;
            (since < u64::from(period.length)).then_some(since)
        };
        match self.periods.iter().filter_map(into).max() {
            None => Phase::Closed,
            Some(since) if since < OPENS_AFTER => Phase::Ready,
            Some(_) => Phase::Selling,
        }
    }
}

/// Whether the goods are on sale now.
pub(super) fn selling(world: &World) -> bool {
    world.state::<Sale>().phase(unix_now()) == Phase::Selling
}

/// 0x300C, each alone: a period of the sale begins, the goods go on sale 30 minutes later, and
/// the sale is over [F OpenVSRO, e404152d5].
const SALE_READY: u16 = 0x0C08;
const SALE_ON: u16 = 0x0C09;
const SALE_OVER: u16 = 0x0C0A;

/// The phase of the sale that everybody was told of, once a step has seen one.
#[derive(Default)]
struct Announced(Option<Phase>);

/// Once a second: everybody in the game hears of a phase that begins. A server that starts in
/// the middle of a period says nothing of it.
fn announce(world: &mut World) {
    if !fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let phase = world.state::<Sale>().phase(unix_now());
    let before = world.state_mut::<Announced>().0.replace(phase);
    if before.is_none_or(|before| before == phase) {
        return;
    }
    let code = match phase {
        Phase::Ready => SALE_READY,
        Phase::Selling => SALE_ON,
        Phase::Closed => SALE_OVER,
    };
    let everyone: Vec<SessionId> = world.players().map(|(_, player)| player.session).collect();
    let tail = Bytes::new();
    let notice = NoticeUpdate::Raw { code, tail };
    world.broadcast(&everyone, Packet::NoticeUpdate(notice));
}

/// How long who bought goods of the sale waits for more, in seconds and in steps.
const LOCK_SECONDS: i32 = 10 * 60;
const LOCK: u64 = LOCK_SECONDS as u64 * STEPS_PER_SECOND;

/// What keeps a character from the goods of the sale, by its id in the store.
#[derive(Default)]
struct Locks(BTreeMap<u32, Hold>);

enum Hold {
    /// It bought some in the talk that goes on. The lock begins when the talk ends.
    Bought,
    /// Until this step.
    Until(u64),
}

fn locked(world: &World, uid: u32) -> bool {
    let id = character(world, uid).id;
    let hold = world.state::<Locks>().0.get(&id);
    matches!(hold, Some(Hold::Until(end)) if world.steps() < *end)
}

/// The character `uid` bought goods of the sale in the talk that goes on.
pub(super) fn bought(world: &mut World, uid: u32) {
    let id = character(world, uid).id;
    world.state_mut::<Locks>().0.insert(id, Hold::Bought);
}

/// The lock of the character `uid`, if it bought goods of the sale in a talk, begins: when that
/// talk ends, or if it did not, when the next one with a trader begins. Its client is told
/// for how many seconds (0x320C).
pub(super) fn renew(world: &mut World, uid: u32) {
    let id = character(world, uid).id;
    let end = world.steps() + LOCK;
    let locks = &mut world.state_mut::<Locks>().0;
    if matches!(locks.get(&id), Some(Hold::Bought)) {
        locks.insert(id, Hold::Until(end));
        tell_lock(world, uid, LOCK_SECONDS);
    }
}

/// A character that comes into the game while its lock goes on hears for how long still.
fn resume(world: &mut World, uid: u32) {
    let id = character(world, uid).id;
    let hold = world.state::<Locks>().0.get(&id);
    let left = match hold {
        Some(Hold::Until(end)) => end.saturating_sub(world.steps()),
        _ => 0,
    };
    if left > 0 {
        let seconds = left.div_ceil(STEPS_PER_SECOND);
        tell_lock(world, uid, seconds as i32);
    }
}

fn tell_lock(world: &mut World, uid: u32, seconds: i32) {
    if let Some(session) = world.session_of(uid) {
        let news = WaitUpdate::SpecialTrade { seconds };
        world.send(session, Packet::WaitUpdate(news));
    }
}

/// The sale began `minutes` ago, with a period of an hour, and no other goes on.
#[cfg(test)]
pub(super) fn began(world: &mut World, minutes: u64) {
    let start = (unix_now() % DAY + DAY - minutes * 60) % DAY;
    let period = Period {
        start: start as u32,
        length: 3600,
    };
    world.state_mut::<Sale>().periods = vec![period];
}
