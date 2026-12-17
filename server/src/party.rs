//! Parties, from their founding (0x7060) on.
//!
//! A founding asks its target through the 0x3080 question ([`question`]) and
//! is settled by its end. A party lives in the world under its number, which
//! counts up from 1 as the original's party service counts
//! [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 1 to 5]. Its members are
//! kept by JID, which the client knows them by and which outlasts a teleport's
//! new unique id. The JID is the account's id here [S]: the captured JIDs are
//! the peer's small account numbers [V capture, peer vSRO].
//!
//! The original keeps a party byte per player (0 none, 1 asking or asked,
//! 2 in a party) [F OpenVSRO, 3fd41c714]; here it follows from the parties and
//! the open questions, so it cannot go stale.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use packets::agent::ingame::{InviteResponse, PARTY_CREATION_REFUSED};
use packets::agent::party::{
    PartyCreateResponse, PartyData, PartyJoinResponse, PartyMemberCore, PartyMemberMask,
    PartyPositionDungeon, PartyPositionWorld, PartyUpdate,
};
use packets::region::is_dungeon;
use packets::Packet;

use crate::combat::distance;
use crate::progress::maxima;
use crate::question::{self, End, Topic};
use crate::world::{Phase, Player, Reason, SessionId, World};

/// The lowest level that founds a party [F OpenVSRO, 3fd41c714].
const MIN_LEVEL: u8 = 5;
/// How far the target may stand [F OpenVSRO, 3fd41c714].
const REACH: f32 = 600.0;

// The codes of 0xB060 and 0xB067 `{2, code}` [F OpenVSRO, 3fd41c714]; most
// are named after the client's text keys for them.
/// The uid is not one the client was shown.
const UNKNOWN_TARGET: u16 = 0;
/// The uid is not a player's.
const INVALID_TARGET: u16 = 3;
const TOO_FAR: u16 = 4;
/// The asker's state does not allow it; the client shows no text.
const NOT_NOW: u16 = 0x2C09;
const TOO_LOW_CREATOR_LEVEL: u16 = 0x2C0A;
const CANT_FIND_CREATOR: u16 = 0x2C0E;
const TIMEOUT: u16 = 0x2C10;
const MEMBER_OF_ANOTHER_PARTY: u16 = 0x2C18;
/// The target asks or is asked already.
const ALREADY_ASKED: u16 = 0x2C1F;

/// The u32 behind a member's position: 0x00010001 in every captured record
/// [V capture, peer vSRO]; what it means is [U].
const POSITION_TAIL: u32 = 0x0001_0001;
/// A member's job type: 4, none [F OpenVSRO, 3fd41c714] [V capture, peer vSRO].
const NO_JOB: u8 = 4;

/// The members' JIDs, the leader first.
pub(crate) struct Party {
    members: Vec<u32>,
}

#[derive(Default)]
pub(crate) struct Parties {
    last: u32,
    by_number: BTreeMap<u32, Party>,
}

/// 0x7060: found a party with the character `unique_id`. The checks, their
/// order and their codes (0xB060 `{2, code}`) are the original's, as far as
/// this server has the states they read [F OpenVSRO, 3fd41c714]. Who is in a
/// party, asks or is asked gets no answer, as the original's message filter
/// drops the request; neither does a request for oneself. A target that
/// passes is asked, and the asker hears nothing before the answer
/// [V capture, peer vSRO].
pub(crate) fn create(world: &mut World, session: SessionId, packet: Packet) -> Result<(), Reason> {
    let Packet::PartyCreationRequest(request) = packet else {
        return Err(Reason::NotHandled);
    };
    let Some(Phase::Game { uid, account }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    if party_of(world, account.0).is_some() || question::pending(world, uid) {
        return Err(Reason::NotHandled);
    }
    let (me, target) = (world.player(uid).expect("in the game"), request.unique_id);
    let code = if me.dead {
        NOT_NOW
    } else if me.character.level < MIN_LEVEL {
        TOO_LOW_CREATOR_LEVEL
    } else if target == uid {
        return Err(Reason::NotHandled);
    } else if let Some(code) = refusal(world, session, me, target) {
        code
    } else {
        let topic = Topic::NewParty {
            setup: request.setup,
        };
        question::ask(world, uid, target, topic);
        return Ok(());
    };
    world.send(session, created(Err(code)));
    Ok(())
}

/// Why `target` may not be asked: the client was not shown it, it is no
/// player in the game, it stands too far, it is in a party, or it asks or is
/// asked.
fn refusal(world: &World, session: SessionId, me: &Player, target: u32) -> Option<u16> {
    if !world.knows(session, target) {
        return Some(UNKNOWN_TARGET);
    }
    let Some((other, jid)) = in_game(world, target) else {
        return Some(INVALID_TARGET);
    };
    if distance(me.character.position, other.character.position) > REACH {
        Some(TOO_FAR)
    } else if party_of(world, jid).is_some() {
        Some(MEMBER_OF_ANOTHER_PARTY)
    } else if question::pending(world, target) {
        Some(ALREADY_ASKED)
    } else {
        None
    }
}

/// The end of a founding's question. Any answer byte but 0 is a yes and
/// founds the party, as the original's server reads it [F OpenVSRO, 3fd41c714];
/// otherwise the asker hears why as 0xB060 and the target as 0xB067,
/// `{2, code}` [F OpenVSRO, 3fd41c714]: a no `{1, 0}` is 0x2C0C, a refusal
/// carries the client's code, no answer in time is 0x2C10
/// [V capture, peer vSRO]. If the asker left before the answer, the target
/// hears 0x2C0E.
pub(crate) fn founding_ended(world: &mut World, asker: u32, target: u32, setup: u8, end: End) {
    let code = match end {
        End::Answered(_) if in_game(world, asker).is_none() => CANT_FIND_CREATOR,
        End::Answered(InviteResponse::Answer(0)) => PARTY_CREATION_REFUSED,
        End::Answered(InviteResponse::Answer(_)) => return found(world, asker, target, setup),
        End::Answered(InviteResponse::Refusal { code, .. }) => code,
        End::Expired => TIMEOUT,
    };
    if let Some(asker) = world.player(asker).map(|p| p.session) {
        world.send(asker, created(Err(code)));
    }
    if let Some(target) = world.player(target).map(|p| p.session) {
        world.send(target, joined(Err(code)));
    }
}

/// Founds the next party, `leader` first, and tells both in the original's
/// order [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 5 of 5 foundings]:
/// the leader its 0xB060 and 0x3065 with itself, the member its 0xB067, the
/// leader 0x3864 type 2 with the member, the member 0x3065 with both.
fn found(world: &mut World, leader: u32, member: u32, setup: u8) {
    let [(lead, lead_jid, to_leader), (join, join_jid, to_member)] = [leader, member].map(|uid| {
        let (player, jid) = in_game(world, uid).expect("both are in the game");
        (record(player, jid), jid, player.session)
    });
    world.parties.last += 1;
    let number = world.parties.last;
    let members = vec![lead_jid, join_jid];
    world.parties.by_number.insert(number, Party { members });
    let roster = |members: Vec<PartyMemberCore>| {
        Packet::PartyData(PartyData {
            presence: 0xFF,
            party_number: number,
            master_join_id: Some(lead_jid),
            setup: Some(setup),
            member_count: Some(members.len() as u8),
            members,
        })
    };
    let came = PartyUpdate {
        update_type: 2,
        dismiss_reason: None,
        joined: Some(join.clone()),
        member_id: None,
        removal_code: None,
        member_update: None,
        type9_tail: None,
    };
    world.send(to_leader, created(Ok(lead_jid)));
    world.send(to_leader, roster(vec![lead.clone()]));
    world.send(to_member, joined(Ok(join_jid)));
    world.send(to_leader, Packet::PartyUpdate(came));
    world.send(to_member, roster(vec![lead, join]));
}

/// The number of the party the character of JID `jid` is in.
fn party_of(world: &World, jid: u32) -> Option<u32> {
    let mut parties = world.parties.by_number.iter();
    parties
        .find(|(_, party)| party.members.contains(&jid))
        .map(|(number, _)| *number)
}

/// 0xB060: the asker's answer, its JID or the code.
fn created(outcome: Result<u32, u16>) -> Packet {
    Packet::PartyCreateResponse(PartyCreateResponse {
        result: if outcome.is_ok() { 1 } else { 2 },
        leader_join_id: outcome.ok(),
        error_code: outcome.err(),
    })
}

/// 0xB067: the target's answer, its JID or the code.
fn joined(outcome: Result<u32, u16>) -> Packet {
    Packet::PartyJoinResponse(PartyJoinResponse {
        result: if outcome.is_ok() { 1 } else { 2 },
        own_join_id: outcome.ok(),
        error_code: outcome.err(),
    })
}

/// `uid`'s character and its JID, its account's id, while it is in the game:
/// not while it teleports, nor once its session closed.
fn in_game(world: &World, uid: u32) -> Option<(&Player, u32)> {
    let player = world.player(uid)?;
    match world.phase(player.session)? {
        Phase::Game { account, .. } => Some((player, account.0)),
        _ => None,
    }
}

/// A member's record with every part (mask 0xFF), as 0x3065 and 0x3864 type
/// 2 carry it [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 35 of 35]. HP
/// and MP are tenths of their maxima, truncated, HP in the low half; full is
/// 0xAA. The position is region-local and truncated: in the overworld three
/// u16, where a height below 0 wraps (-33 is 65503), in a dungeon three i32.
/// No guild, no job, and the two learned masteries of the highest levels,
/// the smaller id first of two equal levels, 0 for one missing; a mastery at
/// level 0 is not learned [F OpenVSRO, 3fd41c714].
fn record(player: &Player, jid: u32) -> PartyMemberCore {
    let c = &player.character;
    let (max_hp, max_mp) = maxima(c);
    let tenths = |value: u32, max: u32| (value * 10 / max) as u8;
    let mut masteries = c.masteries.clone();
    masteries.retain(|&(_, level)| level > 0);
    masteries.sort_by_key(|&(id, level)| (Reverse(level), id));
    let mastery = |i: usize| masteries.get(i).map_or(0, |&(id, _)| id);
    let p = c.position;
    let (position_world, position_dungeon) = if is_dungeon(p.region) {
        let (x, y, z) = (p.x as i32, p.y as i32, p.z as i32);
        (None, Some(PartyPositionDungeon { x, y, z }))
    } else {
        let wrap = |v: f32| v as i16 as u16;
        let (x, y, z) = (wrap(p.x), wrap(p.y), wrap(p.z));
        (Some(PartyPositionWorld { x, y, z }), None)
    };
    PartyMemberCore {
        presence: PartyMemberMask::ALL,
        member_id: Some(jid),
        name: Some(c.name.clone()),
        model_id: Some(c.ref_id),
        level: Some(c.level),
        hp_mp: Some(tenths(c.hp, max_hp) | tenths(c.mp, max_mp) << 4),
        region: Some(p.region),
        position_dungeon,
        position_world,
        position_tail: Some(POSITION_TAIL),
        guild_name: Some(String::new()),
        flag: Some(NO_JOB),
        mastery_primary: Some(mastery(0)),
        mastery_secondary: Some(mastery(1)),
    }
}
