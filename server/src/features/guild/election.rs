//! The election of another master, for a guild whose own stays away (0x7105). On the list are
//! the members that have been there lately. They are the voters as well: each looks the list up
//! (0x7106) and has one vote (0x7107), which it can move. Who gets the votes of three in five on
//! the list is the master at once. If nobody does within ten minutes, the old one stays
//! [F OpenVSRO, e404152d5] [F OpenSRO, e34d6276a].
//!
//! Idea: a guild has one election at most, so that needs no number of its own: the client is told
//! that of the guild.

use packets::agent::guild::GuildMember;
use packets::agent::guild_leadership::{
    ElectionEnd, GuildElection, GuildElectionEntry, GuildElectionParticipateRequest,
    GuildElectionRoster, GuildElectionStartAck, GuildElectionStartRequest, GuildElectionUpdate,
    GuildElectionVoteAck, GuildElectionVoteRequest, NO_CHOICE,
};
use packets::Packet;

use super::codes::*;
use super::found::GUILD_OPTION;
use super::master::take_over;
use super::roster::{guild, guild_mut, guild_of, player, present, Guild, Guilds};
use crate::clock::unix_now;
use crate::registrar::{Phases, Registrar};
use crate::talk::counter;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(begin, Phases::GAME);
    r.handle(list, Phases::GAME);
    r.handle(vote, Phases::GAME);
    r.timer(Stage::Timers, tend);
}

/// For so many days the master has to be away, and a member on the list may be. The client's
/// text for the refusal speaks of three.
pub(super) const MASTER_AWAY: u64 = 45;
pub(super) const MEMBER_AWAY: u64 = 7;
pub(super) const DAY: u64 = 24 * 60 * 60;

const LASTS: u64 = 600 * STEPS_PER_SECOND;
/// So often the elections are looked at. From their second minute on, the members hear each time
/// how long theirs still lasts.
const LOOK: u64 = 10 * STEPS_PER_SECOND;
const QUIET: u64 = 60 * STEPS_PER_SECOND;

/// The share of the list that elects, in percent.
const MAJORITY: usize = 60;

#[derive(Clone)]
pub(super) struct Election {
    /// The step it is over.
    pub over: u64,
    list: Vec<Voter>,
}

#[derive(Clone)]
struct Voter {
    /// The character's id in the store.
    member_id: u32,
    /// The place on the list of the one it votes for.
    choice: Option<u8>,
}

impl Election {
    /// The election of the guild `number` as the wire has it at `step`.
    pub fn shown(&self, number: u32, step: u64) -> GuildElection {
        GuildElection {
            election_id: number,
            kind: 0,
            left_ms: self.left_ms(step),
        }
    }

    fn left_ms(&self, step: u64) -> u32 {
        (self.over.saturating_sub(step) * 1000 / STEPS_PER_SECOND) as u32
    }

    fn votes_for(&self, place: u8) -> u8 {
        let votes = self.list.iter().filter(|v| v.choice == Some(place));
        votes.count() as u8
    }
}

impl Guild {
    /// Whether the member at `place` is on the list of an election that runs.
    pub fn elects(&self, place: usize) -> bool {
        let member_id = self.members[place].member_id;
        let election = self.election.as_ref();
        election.is_some_and(|e| e.list.iter().any(|voter| voter.member_id == member_id))
    }

    /// For how many days of the calendar the member has not been in the game.
    fn days_away(&self, member: &GuildMember) -> u64 {
        if !member.is_offline {
            return 0;
        }
        let seen = self.seen.get(&member.member_id).copied().unwrap_or(0);
        (unix_now() / DAY).saturating_sub(seen / DAY)
    }
}

/// 0x7105, by any member. The guild hears of it before the answer.
fn begin(
    world: &mut World,
    session: SessionId,
    request: GuildElectionStartRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = call(world, uid, request.npc_unique_id);
    let answer = GuildElectionStartAck::of(outcome);
    world.send(session, Packet::GuildElectionStartAck(answer));
    Ok(())
}

fn call(world: &mut World, uid: u32, npc: u32) -> Result<(), u16> {
    if counter(world, uid, npc, GUILD_OPTION).is_err() {
        return Err(WRONG_NPC);
    }
    let (number, _) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    let step = world.steps();
    let guild = guild_mut(world, number);
    if guild.election.is_some() {
        return Err(ELECTION_RUNS);
    }
    if guild.days_away(guild.master()) < MASTER_AWAY {
        return Err(MASTER_WAS_THERE);
    }
    let members = guild.members.iter().filter(|m| !m.is_master());
    let lately = members.filter(|m| guild.days_away(m) <= MEMBER_AWAY);
    let voter = |member: &GuildMember| Voter {
        member_id: member.member_id,
        choice: None,
    };
    let election = Election {
        over: step + LASTS,
        list: lately.map(voter).collect(),
    };
    let began = GuildElectionUpdate::Began {
        election: election.shown(number, step),
    };
    guild.election = Some(election);
    announce(world, number, began);
    Ok(())
}

fn announce(world: &mut World, number: u32, update: GuildElectionUpdate) {
    let sessions = present(world, number);
    world.broadcast(&sessions, Packet::GuildElectionUpdate(update));
}

/// 0x7106, wherever the member is. The original also answers who is in another guild.
fn list(
    world: &mut World,
    session: SessionId,
    request: GuildElectionParticipateRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let election_id = request.election_id;
    let own = guild_of(world, uid).filter(|(number, _)| *number == election_id);
    let election = own.and_then(|(number, _)| guild(world, number).election.as_ref());
    let answer = match election {
        None => GuildElectionRoster::refused(NO_SUCH_ELECTION),
        Some(election) => {
            let places = (0u8..).zip(&election.list);
            let entry = |(place, voter): (u8, &Voter)| GuildElectionEntry {
                member_id: voter.member_id,
                votes: election.votes_for(place),
            };
            GuildElectionRoster {
                result: 1,
                election_id,
                left_ms: election.left_ms(world.steps()),
                entries: places.map(entry).collect(),
                error_code: None,
            }
        }
    };
    world.send(session, Packet::GuildElectionRoster(answer));
    Ok(())
}

/// 0x7107. Only a refusal is answered, for all are told of a vote.
fn vote(
    world: &mut World,
    session: SessionId,
    request: GuildElectionVoteRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if let Err(code) = cast(world, uid, request) {
        let refused = GuildElectionVoteAck::of(Err(code));
        world.send(session, Packet::GuildElectionVoteAck(refused));
    }
    Ok(())
}

fn cast(world: &mut World, uid: u32, request: GuildElectionVoteRequest) -> Result<(), u16> {
    if counter(world, uid, request.npc_unique_id, GUILD_OPTION).is_err() {
        return Err(WRONG_NPC);
    }
    let own = guild_of(world, uid).filter(|(number, _)| *number == request.election_id);
    let (number, _) = own.ok_or(NO_SUCH_ELECTION)?;
    let character = player(world, uid).character.id;
    let election = guild_mut(world, number).election.as_mut();
    let election = election.ok_or(NO_SUCH_ELECTION)?;
    let to = request.choice;
    let choice = election.list.get(usize::from(to));
    let elected = choice.ok_or(NOT_ON_THE_LIST)?.member_id;
    let mut voters = election.list.iter_mut();
    let voter = voters.find(|voter| voter.member_id == character);
    let from = voter.ok_or(NOT_ON_THE_LIST)?.choice.replace(to);
    let votes = election.votes_for(to);
    if usize::from(votes) * 100 >= election.list.len() * MAJORITY {
        elect(world, number, elected);
        return Ok(());
    }
    let voted = GuildElectionUpdate::Voted {
        election_id: number,
        from: from.unwrap_or(NO_CHOICE),
        to,
        votes,
    };
    announce(world, number, voted);
    Ok(())
}

/// The guild hears of the end first, and then who may do what from now on.
fn elect(world: &mut World, number: u32, member_id: u32) {
    close(world, number, ElectionEnd::Elected { member_id });
    let mut members = guild(world, number).members.iter();
    if let Some(place) = members.position(|m| m.member_id == member_id) {
        take_over(world, number, place);
    }
}

fn close(world: &mut World, number: u32, end: ElectionEnd) {
    guild_mut(world, number).election = None;
    let over = GuildElectionUpdate::Over {
        election_id: number,
        end,
    };
    announce(world, number, over);
}

/// Breaks off the elections whose time is up, and tells of the time that is left of the others.
fn tend(world: &mut World) {
    let step = world.steps();
    if !fires(step, LOOK) {
        return;
    }
    let open = world.state::<Guilds>().open.iter();
    let all = open.filter_map(|(number, guild)| Some((number, guild.election.as_ref()?)));
    let all = all.map(|(number, election)| (number, election.over, election.left_ms(step)));
    for (election_id, over, left_ms) in all.collect::<Vec<_>>() {
        if over <= step {
            close(world, election_id, ElectionEnd::Broken);
        } else if over + QUIET < step + LASTS {
            let time = GuildElectionUpdate::Time {
                election_id,
                left_ms,
            };
            announce(world, election_id, time);
        }
    }
}
