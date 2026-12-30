//! The safe trade (0x34D5): a trader whose transport carries goods of one star has one from the
//! end of its talk with a trader of the towns on, [`MOST`] times a day. It is over once the
//! trader sells goods, carries more or none, or takes off its suit. There is none with special
//! goods on the transport, and picking some up ends it. And everybody is told how many stars the
//! goods on its transport have (0x30E8) [F OpenVSRO, e404152d5].
//!
//! Meanwhile no thief may attack the trader, nor the trader a thief. The robbers among the
//! monsters do not care.
//!
//! **Stated deviation:** a day ends at midnight in UTC, in the original where its server stands.

use std::collections::BTreeMap;

use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::job::{safe_trade, Job, SafeTradeUpdate, TradeStageUpdate};
use packets::Packet;

use super::{career, character, set_career, Careers};
use crate::clock::today;
use crate::placed::{options, TRADE};
use crate::registrar::{Cargo, Registrar};
use crate::tick::Stage;
use crate::world::World;

/// How many a trader may have on a day [V Shard, _RefShardContentConfig.Value].
const MOST: u8 = 8;
const TRADES_SAFELY: u16 = 0x3024;
const NO_FOE: u16 = 0x3006;
/// The answer to the selection of a trader names [`MOST`] behind this.
const COUNTED: u8 = 0;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Stars>();
    r.on_leave(|world, uid| {
        world.state_mut::<Stars>().0.remove(&uid);
    });
    r.timer(Stage::Timers, weigh);
    r.look(look);
    r.greeting(greeting);
    r.on_enter(resume);
    r.on_talk_end(begin);
    r.on_trade(|world, uid, _, _| end(world, uid));
    r.bars_attack(barred);
}

/// How many stars the goods of each character had when it was told so last, by its unique id.
#[derive(Default)]
struct Stars(BTreeMap<u32, u8>);

/// The safe trades of a trader.
#[derive(Clone, Copy, Default)]
pub(super) struct SafeTrade {
    /// Whether it has one now.
    pub(super) on: bool,
    /// How many it began on [`Self::day`].
    pub(super) begun: u8,
    /// In days since 1970.
    pub(super) day: u32,
}

impl SafeTrade {
    fn begun_today(self) -> u8 {
        match self.day == today() {
            true => self.begun,
            false => 0,
        }
    }
}

pub(super) fn stars(world: &World, uid: u32) -> u8 {
    world.cargo(uid).map_or(0, |cargo| cargo.stage())
}

/// Whether the transport of the character `uid` carries special goods, which no safe trade has.
fn has_special_goods(world: &World, uid: u32) -> bool {
    let cargo = world.cargo(uid);
    cargo.is_some_and(|cargo| cargo.has_special_goods(world.refdata()))
}

/// Tells everybody whose goods have more or fewer stars than before.
fn weigh(world: &mut World) {
    let (refdata, told) = (world.refdata(), &world.state::<Stars>().0);
    let concerned = world.players().filter_map(|(uid, _)| {
        let cargo = world.cargo(uid);
        let stage = cargo.as_ref().map_or(0, Cargo::stage);
        let with_special = cargo.is_some_and(|cargo| cargo.has_special_goods(refdata));
        let before = told.get(&uid).copied();
        let is_news = with_special || before != Some(stage);
        is_news.then_some((uid, stage, before, with_special))
    });
    for (uid, stage, before, with_special) in concerned.collect::<Vec<_>>() {
        world.state_mut::<Stars>().0.insert(uid, stage);
        let changed = before.unwrap_or(0) != stage;
        if changed {
            let news = TradeStageUpdate { stage };
            send(world, uid, Packet::TradeStageUpdate(news));
        }
        // A trader that leaves dead comes back without its transport.
        let lost = before.is_none() && of_trader(world, uid).is_some_and(|safe| safe.on);
        // Special goods are no safe trade, and who picks some up ends the one it has.
        let spoiled = with_special && of_trader(world, uid).is_some_and(|safe| safe.on);
        if spoiled || (stage != 1 && (changed || lost)) {
            end(world, uid);
        }
    }
}

/// The stars in the character's record for the others (0x3015).
fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    if let SpawnKind::Player { bytes, .. } = &mut shown.kind {
        bytes.trade_stage = stars(world, uid);
    }
}

/// A trader on a safe trade and a thief leave each other alone.
fn barred(world: &World, by: u32, target: u32) -> Option<u16> {
    if !world.foes(by, target) {
        return None;
    }
    let is_safe = |uid| of_trader(world, uid).is_some_and(|safe| safe.on) && stars(world, uid) == 1;
    if is_safe(target) {
        Some(TRADES_SAFELY)
    } else {
        is_safe(by).then_some(NO_FOE)
    }
}

/// A trader that selects one of the towns hears how many safe trades it had today.
fn greeting(world: &World, uid: u32, npc: u32) -> Vec<u8> {
    match of_trader(world, uid) {
        Some(safe) if trades(world, npc) => vec![COUNTED, MOST, safe.begun_today()],
        _ => vec![],
    }
}

/// A trader that comes into the game hears whether its safe trade goes on.
fn resume(world: &mut World, uid: u32) {
    let on = of_trader(world, uid).is_some_and(|safe| safe.on);
    let why = match on {
        true => safe_trade::GOES_ON,
        false => safe_trade::NONE,
    };
    tell(world, uid, why);
}

/// The trader `uid` ends its talk with `npc`. A safe trade that it has already goes on, unless
/// it was the last of the day.
fn begin(world: &mut World, uid: u32, npc: u32) {
    let Some(safe) = of_trader(world, uid).filter(|_| trades(world, npc)) else {
        return;
    };
    let begun = safe.begun_today();
    let (on, why) = match (stars(world, uid), begun) {
        _ if has_special_goods(world, uid) => (false, safe_trade::NONE),
        (1, MOST) => (false, safe_trade::NO_MORE_TODAY),
        (1, _) => (true, safe_trade::BEGINS),
        _ => (false, safe_trade::NONE),
    };
    let safe = SafeTrade {
        on,
        begun: begun + u8::from(on && !safe.on),
        day: today(),
    };
    settle(world, uid, safe, why);
}

/// The trade of the character `uid` is no safe one any more. A trader hears that even if it was
/// none before.
pub(super) fn end(world: &mut World, uid: u32) {
    if let Some(safe) = of_trader(world, uid) {
        let safe = SafeTrade { on: false, ..safe };
        settle(world, uid, safe, safe_trade::NONE);
    }
}

fn settle(world: &mut World, uid: u32, safe: SafeTrade, why: u8) {
    let id = character(world, uid).id;
    let mut career = career(world, id);
    career.safe_trade = safe;
    set_career(world, id, career);
    tell(world, uid, why);
}

fn tell(world: &mut World, uid: u32, why: u8) {
    let Some(safe) = of_trader(world, uid) else {
        return;
    };
    let news = match safe.on {
        true => SafeTradeUpdate::On {
            why,
            count: safe.begun_today(),
            most: MOST,
        },
        false => SafeTradeUpdate::Off { why },
    };
    send(world, uid, Packet::SafeTradeUpdate(news));
}

/// The safe trades of the character `uid`, if it is a trader.
fn of_trader(world: &World, uid: u32) -> Option<SafeTrade> {
    let career = world.state::<Careers>().0.get(character(world, uid).id)?;
    (career.job == Some(Job::Trader)).then_some(career.safe_trade)
}

/// Whether `npc` trades between the towns.
pub(super) fn trades(world: &World, npc: u32) -> bool {
    let npc = world.npc(npc);
    npc.is_some_and(|npc| options(world.refdata(), npc.ref_id).contains(&TRADE))
}

fn send(world: &mut World, uid: u32, news: Packet) {
    let player = world.player(uid).expect("who trades is in the game");
    world.send(player.session, news);
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// The trader `uid` begins its first safe trade of the day.
    pub(crate) fn trades_safely(world: &mut World, uid: u32) {
        let safe = SafeTrade {
            on: true,
            begun: 1,
            day: today(),
        };
        settle(world, uid, safe, safe_trade::BEGINS);
    }
}
