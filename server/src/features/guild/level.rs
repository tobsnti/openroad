//! The level of a guild: what it has room for, and the next one, which the
//! master buys at an NPC for guilds (0x70FA). It never sinks. The numbers, the
//! checks, their order and their codes are the original's
//! [F OpenVSRO, 3fd41c714].

use packets::agent::guild::{GuildChange, GuildPromoteAck, GuildPromoteRequest, GuildUpdate};
use packets::agent::guild_leadership::GP_FOR_LEVEL;
use packets::agent::guild_union::UnionGuildChange;
use packets::Packet;

use super::codes::*;
use super::found::GUILD_OPTION;
use super::master::mastered_by;
use super::roster::{guild, guild_mut, player, tell};
use super::{history, union};
use crate::features::inventory::api::tell_gold;
use crate::registrar::{Phases, Registrar};
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

pub(super) struct Level {
    /// How many members a guild has at most, those that are not in the game too.
    pub members: usize,
    /// The slots of its storage. At level 1 it has none yet.
    pub storage: u8,
    /// What the next level costs: gold of the master, and points of the guild.
    next: Option<(u64, u32)>,
}

const LEVELS: [Level; 5] = [
    Level::new(15, 0, Some((3_000_000, 5_400))),
    Level::new(20, 30, Some((9_000_000, 50_400))),
    Level::new(25, 60, Some((15_000_000, 135_000))),
    Level::new(35, 90, Some((21_000_000, 378_000))),
    Level::new(50, 120, None),
];

impl Level {
    const fn new(members: usize, storage: u8, next: Option<(u64, u32)>) -> Self {
        Self {
            members,
            storage,
            next,
        }
    }

    /// The level `number`, from 1 to 5.
    pub fn of(number: u8) -> &'static Self {
        &LEVELS[usize::from(number) - 1]
    }
}

pub(super) fn register(r: &mut Registrar) {
    r.handle(promote, Phases::GAME);
}

/// 0x70FA, at an NPC for guilds.
fn promote(
    world: &mut World,
    session: SessionId,
    request: GuildPromoteRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = rise(world, uid, request.npc_unique_id);
    let answer = GuildPromoteAck::of(outcome);
    world.send(session, Packet::GuildPromoteAck(answer));
    Ok(())
}

fn rise(world: &mut World, uid: u32, npc: u32) -> Result<(), u16> {
    if counter(world, uid, npc, GUILD_OPTION).is_err() {
        return Err(WRONG_NPC);
    }
    let (number, _) = mastered_by(world, uid)?;
    let (level, held) = (guild(world, number).level, guild(world, number).points);
    let (gold, points) = Level::of(level).next.ok_or(HIGHEST_LEVEL)?;
    if player(world, uid).character.gold < gold {
        return Err(NOT_ENOUGH_GOLD_TO_RISE);
    }
    let left = held.checked_sub(points).ok_or(NOT_ENOUGH_POINTS)?;
    let guild = guild_mut(world, number);
    (guild.level, guild.points) = (level + 1, left);
    let change = GuildChange::level(level + 1, left);
    tell(world, number, GuildUpdate::Guild { change });
    union::tell_others(world, UnionGuildChange::level(number, level + 1));
    history::note(world, number, uid, points, GP_FOR_LEVEL);
    let master = world.player_mut(uid).expect("it has the gold");
    master.character.gold -= gold;
    tell_gold(world, uid, 0);
    Ok(())
}
