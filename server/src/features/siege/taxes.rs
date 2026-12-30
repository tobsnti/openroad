//! The taxes of the fortresses (0x705E 0 to 2): the master of the guild that holds one says what
//! the shops and the gate of its town put on top of their prices, and takes out what came in.
//!
//! Idea: this module keeps the rate and the chest of every fortress and no more. Whoever sells
//! something asks for the tax and brings it in ([`World::tax`], [`World::take_tax`]). The checks,
//! their order and their codes are the original's [F OpenVSRO, e404152d5].

use std::ops::RangeInclusive;

use packets::agent::siege_request::SiegeDone;

use super::applications::row;
use super::{calendar, helpers, holder, kin, leads};
use crate::features::inventory::api::tell_gold;
use crate::persist::Kept;
use crate::placed::MANAGER;
use crate::registrar::Registrar;
use crate::talk::counter;
use crate::world::World;

const RATES: RangeInclusive<i16> = -20..=20;

/// Ours for more gold than there is: the original asks its database, whose answer is not known.
const NOT_ENOUGH: u16 = 2;
const NO_SUCH_FORTRESS: u16 = 3;
const OTHER_GUILD: u16 = 0x2806;
const NOT_THE_MASTER: u16 = 0x2807;
const NOT_THE_TIME: u16 = 0x2808;
const NO_SUCH_RATE: u16 = 0x2815;
const SAME_RATE: u16 = 0x2838;

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Taxes>("siege_taxes", &[include_str!("migrations/0003_taxes.sql")]);
    r.fortress_npcs(percent, income, helpers::serves);
}

/// By the fortresses' ids. One that has no tax and no gold may have no entry. Who takes a
/// fortress has both as they are.
pub(super) struct Taxes(pub(super) Kept<Tax>);

#[derive(Clone, Copy, Default)]
pub(super) struct Tax {
    pub(super) percent: i16,
    /// The gold that came in.
    pub(super) chest: u64,
}

fn of(world: &World, fortress: u32) -> Tax {
    let tax = world.state::<Taxes>().0.get(fortress);
    tax.copied().unwrap_or_default()
}

fn keep(world: &mut World, fortress: u32, tax: Tax) {
    world.state_mut::<Taxes>().0.insert(fortress, tax);
}

/// The guild that holds the fortress and its union pay no tax, but have better prices like
/// everybody.
fn percent(world: &World, fortress: u32, guild: Option<u32>) -> i16 {
    let percent = of(world, fortress).percent;
    let holder = holder(world, fortress).zip(guild);
    if holder.is_some_and(|(holder, guild)| kin(world, holder, guild)) {
        return percent.min(0);
    }
    percent
}

fn income(world: &mut World, fortress: u32, gold: u64) {
    let mut tax = of(world, fortress);
    tax.chest = tax.chest.saturating_add(gold);
    keep(world, fortress, tax);
}

/// What the manager `npc` says of the fortress, to anybody and at any time.
pub(super) fn chest(world: &World, uid: u32, npc: u32, fortress_id: u32) -> Result<SiegeDone, u16> {
    counter(world, uid, npc, MANAGER)?;
    row(world, fortress_id).ok_or(NO_SUCH_FORTRESS)?;
    let Tax { percent, chest } = of(world, fortress_id);
    Ok(SiegeDone::TaxChest {
        fortress_id,
        percent,
        chest: i64::try_from(chest).unwrap_or(i64::MAX),
    })
}

/// The fortress has another rate from now on.
pub(super) fn set(
    world: &mut World,
    uid: u32,
    npc: u32,
    fortress_id: u32,
    percent: i16,
) -> Result<SiegeDone, u16> {
    counter(world, uid, npc, MANAGER)?;
    if !RATES.contains(&percent) {
        return Err(NO_SUCH_RATE);
    }
    let tax = in_time(world, fortress_id)?;
    if tax.percent == percent {
        return Err(SAME_RATE);
    }
    may(world, uid, fortress_id)?;
    keep(world, fortress_id, Tax { percent, ..tax });
    Ok(SiegeDone::TaxSet { percent })
}

/// The character has this much of the gold that came in.
pub(super) fn take(
    world: &mut World,
    uid: u32,
    npc: u32,
    fortress_id: u32,
    gold: i64,
) -> Result<SiegeDone, u16> {
    counter(world, uid, npc, MANAGER)?;
    let tax = in_time(world, fortress_id)?;
    may(world, uid, fortress_id)?;
    let gold = gold.max(0);
    let taken = gold.unsigned_abs();
    let chest = tax.chest.checked_sub(taken).ok_or(NOT_ENOUGH)?;
    keep(world, fortress_id, Tax { chest, ..tax });
    if let (Some(player), true) = (world.player_mut(uid), taken > 0) {
        player.character.gold += taken;
        tell_gold(world, uid, 0);
    }
    Ok(SiegeDone::TaxTaken { gold })
}

/// The tax of the fortress, while the plan lets the masters see to theirs.
fn in_time(world: &World, fortress_id: u32) -> Result<Tax, u16> {
    if !calendar::takes_taxes(world) {
        return Err(NOT_THE_TIME);
    }
    row(world, fortress_id).ok_or(NO_SUCH_FORTRESS)?;
    Ok(of(world, fortress_id))
}

/// The taxes, and who works in the fortress, are the business of the master of the guild that holds
/// it.
pub(super) fn may(world: &World, uid: u32, fortress_id: u32) -> Result<(), u16> {
    let holder = holder(world, fortress_id);
    let own = world.guild_of(uid).filter(|own| holder == Some(*own));
    let guild = own.and_then(|own| world.known_guild(own));
    let is_master = leads(world, uid, &guild.ok_or(OTHER_GUILD)?);
    is_master.then_some(()).ok_or(NOT_THE_MASTER)
}
