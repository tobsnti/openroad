//! Who is in which party: coming in, going out, and what the members are told
//! of it.

use std::collections::BTreeMap;

use packets::agent::party::{
    PartyCreateResponse, PartyData, PartyJoinResponse, PartyMemberCore, PartyUpdate,
};
use packets::Packet;

use super::member;
use crate::registrar::Registrar;
use crate::world::{SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Parties>();
    r.on_leave(left_the_world);
}

/// The parties by their number, which counts up from 1 as the original's
/// party service counts [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 1 to 5].
#[derive(Default)]
struct Parties {
    last: u32,
    open: BTreeMap<u32, Party>,
}

struct Party {
    setup: u8,
    /// The leader first, then in the order they came.
    members: Vec<Member>,
}

struct Member {
    /// The character's id in the store.
    character: u32,
    /// What the others were last told of it.
    record: PartyMemberCore,
}

// The kinds of 0x3864 [F OpenVSRO, 3fd41c714] [V capture, peer vSRO].
const DISSOLVED: u8 = 1;
const CAME: u8 = 2;

/// The u16 of a dissolution, in both captured ones [V capture, peer vSRO];
/// [F OpenVSRO, 3fd41c714] names 0x2C0B. The client shows the same for either.
const DISSOLVED_CODE: u16 = 0x000B;

/// The number of the party the character `uid` is in.
pub(super) fn party_of(world: &World, uid: u32) -> Option<u32> {
    let character = world.player(uid)?.character.id;
    let mut open = world.state::<Parties>().open.iter();
    open.find(|(_, party)| party.members.iter().any(|m| m.character == character))
        .map(|(number, _)| *number)
}

/// Founds a party of `leader` and `member`, both in the game. They are told
/// in the original's order [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 5 of
/// 5 foundings]: the leader its 0xB060 with its JID and a roster of itself,
/// then the second comes in like any other ([`join`]).
pub(super) fn found(world: &mut World, leader: u32, member: u32, setup: u8) {
    let Some((session, first)) = coming(world, leader) else {
        return;
    };
    let founded = PartyCreateResponse {
        result: 1,
        leader_join_id: first.record.member_id,
        error_code: None,
    };
    let parties = world.state_mut::<Parties>();
    parties.last += 1;
    let number = parties.last;
    let party = Party {
        setup,
        members: vec![first],
    };
    let roster = party.roster(number);
    parties.open.insert(number, party);
    world.send(session, Packet::PartyCreateResponse(founded));
    world.send(session, roster);
    join(world, number, member);
}

/// The character `uid`, in the game, comes into the party `number`: it is
/// told its own JID (0xB067), the members its record (0x3864 type 2), and it
/// the whole roster (0x3065) [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 8
/// of 8].
pub(super) fn join(world: &mut World, number: u32, uid: u32) {
    let Some((session, member)) = coming(world, uid) else {
        return;
    };
    let joined = PartyJoinResponse {
        result: 1,
        own_join_id: member.record.member_id,
        error_code: None,
    };
    let came = PartyUpdate {
        joined: Some(member.record.clone()),
        ..update(CAME)
    };
    world.send(session, Packet::PartyJoinResponse(joined));
    tell(world, number, came);
    let Some(party) = world.state_mut::<Parties>().open.get_mut(&number) else {
        return;
    };
    party.members.push(member);
    let roster = party.roster(number);
    world.send(session, roster);
}

/// The character `uid` as a member, with its session.
fn coming(world: &World, uid: u32) -> Option<(SessionId, Member)> {
    let (player, jid) = (world.player(uid)?, member::jid(world, uid)?);
    let member = Member {
        character: player.character.id,
        record: member::record(player, jid),
    };
    Some((player.session, member))
}

/// A character leaves the world. By a teleport it stays a member; when its
/// session ends, it leaves its party, and a party of two is dissolved
/// [F OpenVSRO, 3fd41c714].
fn left_the_world(world: &mut World, uid: u32) {
    if world.session_of(uid).is_some() {
        return;
    }
    if let Some(number) = party_of(world, uid) {
        let dissolved = PartyUpdate {
            dismiss_reason: Some(DISSOLVED_CODE),
            ..update(DISSOLVED)
        };
        tell(world, number, dissolved);
        world.state_mut::<Parties>().open.remove(&number);
    }
}

/// Sends `update` to the members of party `number` that are in the game. One
/// that teleports is left out: its client takes no frame until it is loaded
/// again.
fn tell(world: &mut World, number: u32, update: PartyUpdate) {
    let Some(party) = world.state::<Parties>().open.get(&number) else {
        return;
    };
    let member = |id| party.members.iter().any(|m| m.character == id);
    let present: Vec<SessionId> = world
        .players()
        .filter(|(_, player)| member(player.character.id))
        .map(|(_, player)| player.session)
        .collect();
    world.broadcast(&present, Packet::PartyUpdate(update));
}

/// An 0x3864 of `kind` without its tail.
fn update(kind: u8) -> PartyUpdate {
    PartyUpdate {
        update_type: kind,
        dismiss_reason: None,
        joined: None,
        member_id: None,
        removal_code: None,
        member_update: None,
        type9_tail: None,
    }
}

impl Party {
    /// The whole party (0x3065): its number, the leader's JID, the setup and
    /// every member's record.
    fn roster(&self, number: u32) -> Packet {
        let members: Vec<PartyMemberCore> = self.members.iter().map(|m| m.record.clone()).collect();
        Packet::PartyData(PartyData {
            presence: 0xFF,
            party_number: number,
            master_join_id: members.first().and_then(|leader| leader.member_id),
            setup: Some(self.setup),
            member_count: Some(members.len() as u8),
            members,
        })
    }
}
