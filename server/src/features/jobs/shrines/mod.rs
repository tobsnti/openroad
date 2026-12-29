//! The war of the job guilds for the shrines of Egypt [F OpenVSRO, e404152d5]. The traders and
//! the hunters are one side, the thieves the other. Two shrines open twice a day, each for the
//! side that earned more points for it since the last time, or for all if both earned as many.
//! A third one opens for all. Whoever is in one of the guilds and was at level 105 sees at
//! its masters how both sides stand, and by a sign in the shrines and the hall in front of them.
//!
//! Idea: when a shrine opens follows from the time of day ([`openings`]). Kept are the points,
//! and what they decided for the last opening. Its worlds are copies that are up while it is open,
//! with gates in the hall that lead into them ([`worlds`]). The boss of Haroeris opens the temple
//! of Seth when it dies. The hall asks a suit of whoever comes from the desert ([`hall`]).
//!
//! **Not there yet:** the quests that bring points.

mod hall;
mod openings;
#[cfg(test)]
mod tests;
mod worlds;

use std::ops::RangeInclusive;

use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::job::Job;
use packets::agent::shrine::{
    shrine_error, ShrinePoints, ShrinePointsRequest, ShrinePointsResponse, ShrineSignUpdate,
    ShrineStand, ShrineWarRequest, ShrineWarResponse,
};
use packets::Packet;

use self::openings::{times, Openings, Seen};
use super::{career, character};
use crate::clock::unix_now;
use crate::outfit::job_of;
use crate::persist::Kept;
use crate::registrar::{Phases, Registrar};
use crate::talk;
use crate::tick::Stage;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Standings>(
        "shrines",
        &[include_str!("../migrations/shrines/0001_shrines.sql")],
    );
    r.state::<Openings>();
    r.state::<Seen>();
    hall::register(r);
    worlds::register(r);
    r.on_start(openings::run);
    r.timer(Stage::Timers, openings::run);
    r.handle(ask, Phases::GAME);
    r.handle(refresh, Phases::GAME);
    r.on_enter(show_sign);
}

/// A shrine, or rather two that open together, by the number that a client knows it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shrine {
    /// Of Anubis and Isis.
    Anubis = 0,
    /// Of Haroeris and Seth.
    Haroeris = 1,
    /// Of Selkis and Neith. Nobody fights for it.
    Selkis = 2,
}

impl Shrine {
    const ALL: [Shrine; 3] = [Shrine::Anubis, Shrine::Haroeris, Shrine::Selkis];
}

/// By the numbers of the shrines ([`Shrine`]).
pub(super) struct Standings(pub(super) Kept<Standing>);

/// How both sides stand for a shrine.
#[derive(Clone, Default)]
pub(super) struct Standing {
    /// The start of its last opening that was decided, in seconds since 1970.
    pub(super) opened: u64,
    /// Whom it is open for: 0 nobody, 1 the traders and the hunters, 2 the thieves, 3 all.
    pub(super) side: u8,
    /// Since that opening.
    pub(super) points: ShrinePoints,
}

fn standing(world: &World, shrine: Shrine) -> Standing {
    let standings = &world.state::<Standings>().0;
    standings.get(shrine as u32).cloned().unwrap_or_default()
}

/// A quest of the war earned the character `uid` `points` for the shrine that a client knows by
/// the number `shrine`. They go to the side of the suit that it wears, as the traders and the
/// hunters are one side and the thieves the other: who wears none earns for nobody. Nobody
/// fights for the shrine of Selkis. The character is told what it earned, and its client shows it
/// as a message; the others are not told, as their clients ask for the points by themselves
/// (0x74E0) [F OpenVSRO, e404152d5].
pub(super) fn credit(world: &mut World, uid: u32, shrine: u8, points: u32) {
    let Some(&shrine) = Shrine::ALL.get(usize::from(shrine)) else {
        return;
    };
    if shrine == Shrine::Selkis {
        return;
    }
    let mut now = standing(world, shrine);
    match job_of(world, uid) {
        Some(Job::Trader | Job::Hunter) => {
            now.points.traders_and_hunters = now.points.traders_and_hunters.saturating_add(points);
        }
        Some(Job::Thief) => now.points.thieves = now.points.thieves.saturating_add(points),
        None => return,
    }
    openings::set(world, shrine, now);
    if let Some(session) = world.session_of(uid) {
        let earned = CharacterPointsUpdate::Kind16 { value: points };
        world.send(session, Packet::CharacterPointsUpdate(earned));
    }
}

/// The highest level that a character has to have been at for the war to concern it.
const LEAST_LEVEL: u8 = 105;

/// 0x74DF.
fn ask(world: &mut World, session: SessionId, request: ShrineWarRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match may_ask(world, uid, &request) {
        Ok(()) => ShrineWarResponse::Stand {
            anubis: stand(world, Shrine::Anubis),
            haroeris: stand(world, Shrine::Haroeris),
        },
        Err(code) => ShrineWarResponse::Refused { code },
    };
    world.send(session, Packet::ShrineWarResponse(answer));
    Ok(())
}

/// Whether the character `uid` is told how both sides stand, or the code of the refusal. At an
/// NPC that is one of its own side.
fn may_ask(world: &World, uid: u32, request: &ShrineWarRequest) -> Result<(), u8> {
    let job = career(world, character(world, uid).id).job;
    let job = job.ok_or(shrine_error::NO_JOB)?;
    if character(world, uid).max_level < LEAST_LEVEL {
        return Err(shrine_error::LEVEL_TOO_LOW);
    }
    let ShrineWarRequest::Npc { unique_id } = *request else {
        return Ok(());
    };
    let npc = talk::near(world, uid, unique_id).or(Err(shrine_error::NO_NPC))?;
    let of_the_thieves = match world.refdata().code_name(npc.ref_id) {
        Some("NPC_SD_M_AREA_MERCHANT" | "NPC_SD_M_AREA_HUNTER") => false,
        Some("NPC_SD_T_AREA_THIEF") => true,
        _ => return Err(shrine_error::NO_NPC),
    };
    let own = of_the_thieves == (job == Job::Thief);
    own.then_some(()).ok_or(shrine_error::OTHER_SIDE)
}

fn stand(world: &World, shrine: Shrine) -> ShrineStand {
    let Standing { side, points, .. } = standing(world, shrine);
    let (table, now) = (&world.state::<Openings>().0[shrine as usize], unix_now());
    ShrineStand {
        side,
        times: times(table.last(now).from, table.next(now)),
        points,
    }
}

/// 0x74E0. The original asks nothing of who sends it.
fn refresh(world: &mut World, session: SessionId, _: ShrinePointsRequest) -> Result<(), Reason> {
    let answer = ShrinePointsResponse {
        anubis: standing(world, Shrine::Anubis).points,
        haroeris: standing(world, Shrine::Haroeris).points,
    };
    world.send(session, Packet::ShrinePointsResponse(answer));
    Ok(())
}

/// The character `uid` came into the game or to another place of it: its client hears whether
/// the sign that opens the window is there (0x34E1).
fn show_sign(world: &mut World, uid: u32) {
    if character(world, uid).max_level < LEAST_LEVEL {
        return;
    }
    let shown = SHRINES.contains(&region(world, uid));
    if let Some(session) = world.session_of(uid) {
        let sign = ShrineSignUpdate { shown };
        world.send(session, Packet::ShrineSignUpdate(sign));
    }
}

/// The regions of the shrines and of the hall in front of them [V PK2, gameworldconfigdata.txt].
const SHRINES: RangeInclusive<u16> = 0x800A..=HALL;
/// The hall is in the world that all share.
const HALL: u16 = 0x8010;

fn region(world: &World, uid: u32) -> u16 {
    character(world, uid).position.region
}
