//! The guilds that apply for the next war (0x705E): to attack a fortress, or to defend the one
//! that a guild of their union holds.
//!
//! Idea: an application is a guild's, one at a time, and it lasts until the war is over. In the
//! war it is what lets a guild into the fortress and makes it one of the defenders
//! ([`super::fights`], [`super::defenders`]). The checks, their order and their codes are the
//! original's [F OpenVSRO, e404152d5].

use packets::agent::siege::SiegeUpdate;
use packets::agent::siege_request::{
    OwnApplication, PlanDate, PlanTime, SiegeAsk, SiegeDone, SiegeRequest, SiegeResponse,
};
use packets::Packet;
use sro_textdata::siegefortress::Fortress;

use super::{
    blessing, calendar, cave, forge, greeting, guards, helpers, holder, holds, kin, leads,
    structures, taxes, tell_everybody, upgrade, winch,
};
use crate::clock::{civil_time, unix_now};
use crate::features::inventory::api::tell_gold;
use crate::persist::Kept;
use crate::placed::OFFICIAL;
use crate::registrar::{Phases, Registrar};
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

/// The sides of an application.
const ATTACK: u8 = 0;
const DEFENCE: u8 = 1;

const LEAST_LEVEL: u8 = 3;
const LEAST_MEMBERS: usize = 7;

const NO_SUCH_FORTRESS: u16 = 3;
const NOT_THE_MASTER: u16 = 0x2807;
const NO_GUILD: u16 = 0x280B;
const LOW_LEVEL: u16 = 0x280C;
const FEW_MEMBERS: u16 = 0x280D;
const NO_GOLD: u16 = 0x280F;
const HAS_APPLIED: u16 = 0x2810;
const HOLDS_A_FORTRESS: u16 = 0x2811;
const OTHER_SIDE: u16 = 0x2812;
const HAS_NOT_APPLIED: u16 = 0x2813;
const NOT_THE_TIME: u16 = 0x2814;
/// The NPC is not the official of the fortress: for an application, and to take it back.
const WRONG_OFFICIAL: [u16; 2] = [0x283A, 0x283B];

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0002_applications.sql")];
    r.persist::<Applications>("siege_applications", steps);
    r.handle(ask, Phases::GAME);
}

/// By the guilds' numbers.
pub(super) struct Applications(pub(super) Kept<Application>);

#[derive(Clone, Copy)]
pub(super) struct Application {
    pub(super) fortress: u32,
    pub(super) side: u8,
}

pub(super) fn of(world: &World, guild: u32) -> Option<Application> {
    world.state::<Applications>().0.get(guild).copied()
}

/// The guilds that applied for the fortress.
pub(super) fn guilds(world: &World, fortress: u32) -> impl Iterator<Item = u32> + '_ {
    let all = world.state::<Applications>().0.iter();
    all.filter_map(move |(guild, its)| (its.fortress == fortress).then_some(guild))
}

/// The war they were for is over.
pub(super) fn clear(world: &mut World) {
    let all = &mut world.state_mut::<Applications>().0;
    let guilds: Vec<u32> = all.iter().map(|(guild, _)| guild).collect();
    for guild in guilds {
        all.remove(guild);
    }
}

/// 0x705E. Nothing answers the other kinds yet.
fn ask(world: &mut World, session: SessionId, request: SiegeRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let npc = request.target;
    match request.ask {
        SiegeAsk::TaxChest { fortress_id } => {
            let chest = taxes::chest(world, uid, npc, fortress_id);
            answer(world, session, 0, chest);
        }
        SiegeAsk::SetTax {
            fortress_id,
            percent,
        } => {
            let done = taxes::set(world, uid, npc, fortress_id, percent);
            let rate = done.is_ok().then_some(SiegeUpdate::TaxRate {
                fortress_id,
                percent,
            });
            answer(world, session, 1, done);
            if let Some(rate) = rate {
                tell_everybody(world, rate);
            }
        }
        SiegeAsk::TakeTaxes { fortress_id, gold } => {
            let done = taxes::take(world, uid, npc, fortress_id, gold);
            answer(world, session, 2, done);
        }
        SiegeAsk::Helpers { fortress_id } => {
            let hired = helpers::show(world, uid, npc, fortress_id);
            answer(world, session, 3, hired);
        }
        SiegeAsk::HireHelpers { fortress_id, hired } => {
            let hired = helpers::hire(world, uid, npc, fortress_id, hired);
            let done = hired.map(|hired| SiegeDone::HelpersHired { hired });
            answer(world, session, 4, done);
            if let (Ok(hired), Some(guild)) = (hired, world.guild_of(uid)) {
                tell_guild(world, guild, SiegeUpdate::Helpers { fortress_id, hired });
            }
        }
        SiegeAsk::Schedule { fortress_id } => {
            let schedule = schedule(world, fortress_id, unix_now());
            answer(world, session, 5, schedule);
        }
        SiegeAsk::Application => {
            let guild = world.guild_of(uid).ok_or(NO_GUILD);
            let times = guild.map(|guild| times(world, guild, unix_now()));
            answer(world, session, 6, times);
        }
        SiegeAsk::Apply { fortress_id, side } => {
            let may = may_apply(world, uid, npc, fortress_id, side);
            let done = may.map(|_| SiegeDone::Applied { fortress_id, side });
            answer(world, session, 7, done);
            if let (Ok((guild, fee)), Some(player)) = (may, world.player_mut(uid)) {
                player.character.gold -= fee;
                tell_gold(world, uid, 0);
                enter(world, guild, fortress_id, side);
            }
        }
        SiegeAsk::Withdraw { fortress_id, .. } => {
            let may = may_withdraw(world, uid, npc, fortress_id);
            let done = may.map(|(_, side)| SiegeDone::Withdrawn { fortress_id, side });
            answer(world, session, 8, done);
            if let Ok((guild, side)) = may {
                world.state_mut::<Applications>().0.remove(guild);
                let gone = SiegeUpdate::Withdrawn { fortress_id, side };
                tell_guild(world, guild, gone);
            }
        }
        // Only asked whether the character may.
        SiegeAsk::Works => {
            if let Err(why) = upgrade::aided(world, uid, npc) {
                answer(world, session, 9, Err(why));
            }
        }
        SiegeAsk::Build { fortress_id, place } => {
            let built = upgrade::build(world, uid, npc, fortress_id, place);
            answer(world, session, 10, built);
        }
        SiegeAsk::Upgrade {
            fortress_id,
            place,
            choice,
        } => {
            let there = [fortress_id, place];
            let built = upgrade::build_up(world, uid, npc, there, choice);
            let is_new = built.is_ok();
            answer(world, session, 11, built);
            // The answer names no structure: the client tells the player of the one that it
            // knows there, so the new one comes after it.
            if is_new {
                structures::tell(world, fortress_id);
            }
        }
        SiegeAsk::Repair { fortress_id, place } => {
            let repaired = upgrade::repair(world, uid, npc, fortress_id, place);
            answer(world, session, 12, repaired);
        }
        SiegeAsk::BuildTimes { fortress_id } => {
            let times = upgrade::times(world, fortress_id);
            answer(world, session, 24, times);
        }
        SiegeAsk::Gate { fortress_id, state } => {
            let done = winch::move_gate(world, uid, npc, fortress_id, state);
            if let Some(done) = done.transpose() {
                answer(world, session, 21, done);
            }
        }
        SiegeAsk::RemoveGuard { fortress_id } => {
            let done = guards::send_away(world, uid, npc, fortress_id);
            answer(world, session, 22, done);
        }
        SiegeAsk::RemoveBarricade { fortress_id } => {
            let done = winch::take_down(world, uid, npc, fortress_id);
            answer(world, session, 23, done);
        }
        SiegeAsk::Greeting { fortress_id } => {
            let greeting = greeting::show(world, uid, npc, fortress_id);
            answer(world, session, 25, greeting);
        }
        SiegeAsk::SetGreeting { fortress_id, text } => {
            let is_new = greeting::write(world, uid, npc, fortress_id, text);
            if is_new != Ok(false) {
                answer(world, session, 26, is_new.map(|_| SiegeDone::GreetingSet));
            }
        }
        SiegeAsk::PointHistory { fortress_id } => {
            let spent = greeting::points(world, uid, npc, fortress_id);
            answer(world, session, 27, spent);
        }
        SiegeAsk::BuyBlessing {
            fortress_id,
            blessing,
        } => {
            let is_on = blessing::buy(world, uid, npc, fortress_id, blessing);
            if is_on != Ok(false) {
                answer(world, session, 28, is_on.map(|_| SiegeDone::BlessingBought));
            }
        }
        SiegeAsk::Cave { fortress_id } => {
            let done = cave::show(world, uid, npc, fortress_id);
            answer(world, session, 29, done);
        }
        SiegeAsk::OpenCave { fortress_id } => {
            let done = cave::open(world, uid, npc, fortress_id);
            let opened = done.is_ok();
            answer(world, session, 30, done.map(|()| SiegeDone::CaveOpened));
            if let Some(guild) = world.guild_of(uid).filter(|_| opened) {
                tell_union(world, guild, SiegeUpdate::CaveOpened);
            }
        }
        // Whoever goes gets no answer.
        SiegeAsk::EnterCave { fortress_id } => {
            if let Err(error_code) = cave::enter(world, uid, npc, fortress_id) {
                answer(world, session, 31, Err(error_code));
            }
        }
        SiegeAsk::LeaveCave { .. } => {
            if let Err(error_code) = cave::leave(world, uid, npc) {
                answer(world, session, 32, Err(error_code));
            }
        }
        ask => {
            let (kind, done) = forge::asked(world, uid, npc, ask).ok_or(Reason::NotHandled)?;
            answer(world, session, kind, done);
        }
    }
    Ok(())
}

fn answer(world: &mut World, session: SessionId, ask: u8, done: Result<SiegeDone, u16>) {
    let answer = match done {
        Ok(done) => SiegeResponse::Done(done),
        Err(error_code) => SiegeResponse::Refused { ask, error_code },
    };
    world.send(session, Packet::SiegeResponse(answer));
}

/// The guild of the character `uid` takes part in the next war for the fortress, whatever it
/// lacks for an application: the admin command `apply`. Whether there is such a fortress, and a
/// guild that has not applied yet.
pub fn apply(world: &mut World, fortress_id: u32, uid: u32) -> bool {
    let (Some(_), Some(guild)) = (row(world, fortress_id), world.guild_of(uid)) else {
        return false;
    };
    let is_new = of(world, guild).is_none();
    if is_new {
        let side = side_of(world, guild, fortress_id);
        enter(world, guild, fortress_id, side);
    }
    is_new
}

fn enter(world: &mut World, guild: u32, fortress: u32, side: u8) {
    let applications = &mut world.state_mut::<Applications>().0;
    applications.insert(guild, Application { fortress, side });
    let fortress_id = fortress;
    tell_guild(world, guild, SiegeUpdate::Applied { fortress_id, side });
}

pub(super) fn tell_guild(world: &mut World, guild: u32, update: SiegeUpdate) {
    let its = world.players();
    let its = its.filter(|(uid, _)| world.guild_of(*uid) == Some(guild));
    let sessions: Vec<SessionId> = its.map(|(_, player)| player.session).collect();
    world.broadcast(&sessions, Packet::SiegeUpdate(update));
}

/// The characters of the guild and of its union.
pub(super) fn tell_union(world: &mut World, guild: u32, update: SiegeUpdate) {
    let of = |uid| {
        world
            .guild_of(uid)
            .is_some_and(|own| kin(world, own, guild))
    };
    let its = world.players().filter(|(uid, _)| of(*uid));
    let sessions: Vec<SessionId> = its.map(|(_, player)| player.session).collect();
    world.broadcast(&sessions, Packet::SiegeUpdate(update));
}

pub(super) fn row(world: &World, fortress: u32) -> Option<&Fortress> {
    let mut rows = world.refdata().fortresses().iter();
    rows.find(|row| row.id == fortress)
}

/// A guild of the holder's union can only defend the fortress, and any other only attack it.
fn side_of(world: &World, guild: u32, fortress: u32) -> u8 {
    match holder(world, fortress) {
        Some(holder) if kin(world, holder, guild) => DEFENCE,
        _ => ATTACK,
    }
}

/// The fortress, if its guilds apply now and the NPC `npc` is its official. `wrong` is the code
/// for any other NPC.
fn desk(world: &World, uid: u32, npc: u32, fortress: u32, wrong: u16) -> Result<&Fortress, u16> {
    if !calendar::takes_applications(world) {
        return Err(NOT_THE_TIME);
    }
    let row = row(world, fortress).ok_or(NO_SUCH_FORTRESS)?;
    let model = counter(world, uid, npc, OFFICIAL).map_err(|_| wrong)?;
    let is_its = world.refdata().code_name(model) == Some(row.official_codename.as_str());
    is_its.then_some(row).ok_or(wrong)
}

/// The number of the guild whose master the character `uid` is, and what the application costs.
fn may_apply(
    world: &World,
    uid: u32,
    npc: u32,
    fortress: u32,
    side: u8,
) -> Result<(u32, u64), u16> {
    let row = desk(world, uid, npc, fortress, WRONG_OFFICIAL[0])?;
    let number = world.guild_of(uid).ok_or(NO_GUILD)?;
    let guild = world.known_guild(number).ok_or(NO_GUILD)?;
    let fee = if side == ATTACK { row.fee } else { 0 };
    let gold = world.player(uid).map_or(0, |player| player.character.gold);
    let refusals = [
        (holds(world, number), HOLDS_A_FORTRESS),
        (side != side_of(world, number, fortress), OTHER_SIDE),
        (!leads(world, uid, &guild), NOT_THE_MASTER),
        (guild.level < LEAST_LEVEL, LOW_LEVEL),
        (guild.members.len() < LEAST_MEMBERS, FEW_MEMBERS),
        (gold < fee, NO_GOLD),
        (of(world, number).is_some(), HAS_APPLIED),
    ];
    let why = refusals.iter().find(|(is_so, _)| *is_so);
    why.map_or(Ok((number, fee)), |(_, code)| Err(*code))
}

/// The number of the guild, and the side for which it had applied. What it paid is gone.
fn may_withdraw(world: &World, uid: u32, npc: u32, fortress: u32) -> Result<(u32, u8), u16> {
    desk(world, uid, npc, fortress, WRONG_OFFICIAL[1])?;
    let number = world.guild_of(uid).ok_or(NO_GUILD)?;
    let guild = world.known_guild(number).ok_or(NO_GUILD)?;
    if !leads(world, uid, &guild) {
        return Err(NOT_THE_MASTER);
    }
    if holder(world, fortress) == Some(number) {
        return Err(HOLDS_A_FORTRESS);
    }
    let its = of(world, number).ok_or(HAS_NOT_APPLIED)?;
    let is_it = its.fortress == fortress;
    is_it.then_some((number, its.side)).ok_or(NO_SUCH_FORTRESS)
}

/// When the last war for the fortress was, when the next is, and whether anybody has applied to
/// attack it. All zeros are ours for a server without a plan.
pub(super) fn schedule(world: &World, fortress_id: u32, now: u64) -> Result<SiegeDone, u16> {
    row(world, fortress_id).ok_or(NO_SUCH_FORTRESS)?;
    let wars = calendar::plan(world).map_or([None, None], |plan| plan.wars(now));
    let [previous, next] = wars.map(|war| war.map(|war| date(war.start)).unwrap_or_default());
    let mut sides = guilds(world, fortress_id).filter_map(|guild| of(world, guild));
    let attack_applied = u8::from(sides.any(|its| its.side == ATTACK));
    Ok(SiegeDone::Schedule {
        previous,
        next,
        attack_applied,
    })
}

/// The next war, the time to apply for it, and what the guild has applied for.
pub(super) fn times(world: &World, guild: u32, now: u64) -> SiegeDone {
    let plan = calendar::plan(world);
    let [_, war] = plan.map_or([None, None], |plan| plan.wars(now));
    let applications = plan
        .zip(war.as_ref())
        .and_then(|(plan, war)| plan.applications(war.start));
    let ends = [war, applications].map(|span| span.map(|span| [span.start, span.end].map(time)));
    let [[war_begins, war_ends], [applications_open, applications_close]] =
        ends.map(Option::unwrap_or_default);
    SiegeDone::Application {
        war_begins,
        war_ends,
        applications_open,
        applications_close,
        own: of(world, guild).map(|its| OwnApplication {
            fortress_id: its.fortress,
            side: its.side,
        }),
    }
}

fn date(unix: u64) -> PlanDate {
    let [_, month, day, hour, minute, _] = civil_time(unix).map(|part| part as u8);
    // The clock begins on a Thursday.
    let weekday = ((unix / 86_400 + 4) % 7) as u8;
    PlanDate {
        month,
        day,
        weekday,
        hour,
        minute,
    }
}

fn time(unix: u64) -> PlanTime {
    let date = date(unix);
    PlanTime {
        month: date.month,
        day: date.day,
        hour: date.hour,
        minute: date.minute,
    }
}
