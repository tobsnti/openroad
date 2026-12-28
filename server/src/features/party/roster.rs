//! Who is in which party, and what the members are told of it.

use std::collections::{BTreeMap, BTreeSet};

use packets::agent::chat::chat_type;
use packets::agent::party::{
    PartyCreateResponse, PartyData, PartyJoinResponse, PartyMemberMask, PartySetup, PartyUpdate,
};
use packets::Packet;

use super::codes::{FULL, FULL_SHARED};
use super::member::Member;
use crate::features::guild::api as guild;
use crate::registrar::Registrar;
use crate::tick::Stage;
use crate::world::{Player, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Parties>();
    r.on_leave(gone);
    r.on_enter(back);
    r.channel(chat_type::PARTY, hearers);
    r.timer(Stage::Timers, tell_changes);
}

/// The parties by their number, which counts up from 1 as the original's
/// party service counts [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 1 to 5].
#[derive(Default)]
struct Parties {
    last: u32,
    open: BTreeMap<u32, Party>,
    /// The members that teleport, by their characters' ids in the store.
    under_way: BTreeSet<u32>,
}

pub(super) struct Party {
    pub setup: PartySetup,
    /// The leader first, then in the order they came.
    members: Vec<Member>,
}

// The kinds of 0x3864 [F OpenVSRO, 3fd41c714]; all but the last
// [V capture, peer vSRO].
const DISSOLVED: u8 = 1;
const CAME: u8 = 2;
const WENT: u8 = 3;
const CHANGED: u8 = 6;
const NEW_LEADER: u8 = 9;

/// The u16 of a dissolution, in both captured ones [V capture, peer vSRO];
/// [F OpenVSRO, 3fd41c714] names 0x2C0B. The client shows the same for either.
const DISSOLVED_CODE: u16 = 0x000B;

/// The code of 0xB025 for a line to the party from who has none.
const NO_PARTY: u16 = 0x200A;

/// The lowest level that founds a party [F OpenVSRO, 3fd41c714].
pub(super) const MIN_LEVEL: u8 = 5;

/// Why a member goes, as 0x3864 type 3 says it [F OpenVSRO, 3fd41c714]; the
/// first two [V capture, peer vSRO].
#[derive(Clone, Copy)]
pub(super) enum Why {
    SessionEnded = 1,
    Left = 2,
    Expelled = 4,
}

/// The number of the party the character `uid` is in, and its place in it: 0
/// is the leader's.
pub(super) fn party_of(world: &World, uid: u32) -> Option<(u32, usize)> {
    let character = world.player(uid)?.character.id;
    let mut open = world.state::<Parties>().open.iter();
    open.find_map(|(number, party)| Some((*number, party.place_of(character)?)))
}

/// The party with the number `number`, which [`party_of`] gave.
pub(super) fn party(world: &World, number: u32) -> &Party {
    open(world, number).expect("the party is open")
}

/// The party with the number `number`, unless it is over.
pub(super) fn open(world: &World, number: u32) -> Option<&Party> {
    world.state::<Parties>().open.get(&number)
}

/// Founds a party of `leader` and `member`, both in the game, and returns its
/// number. They are told in the original's order [F OpenVSRO, 3fd41c714]
/// [V capture, peer vSRO: 5 of 5 foundings]: the leader its 0xB060 with its JID
/// and a roster of itself, then the second comes in like any other ([`join`]).
pub(super) fn found(world: &mut World, leader: u32, member: u32, setup: u8) -> Option<u32> {
    let (session, first) = coming(world, leader)?;
    let founded = PartyCreateResponse {
        result: 1,
        leader_join_id: Some(first.jid),
        error_code: None,
    };
    let parties = world.state_mut::<Parties>();
    parties.last += 1;
    let number = parties.last;
    let party = Party {
        setup: PartySetup(setup),
        members: vec![first],
    };
    let roster = party.roster(number);
    parties.open.insert(number, party);
    world.send(session, Packet::PartyCreateResponse(founded));
    world.send(session, roster);
    join(world, number, member);
    Some(number)
}

/// The character `uid`, in the game, comes into the party `number`. It is told
/// its own JID (0xB067), the members its record (0x3864 type 2), and it the
/// whole roster (0x3065) [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 8 of
/// 8].
pub(super) fn join(world: &mut World, number: u32, uid: u32) {
    let Some((session, member)) = coming(world, uid) else {
        return;
    };
    let joined = PartyJoinResponse {
        result: 1,
        own_join_id: Some(member.jid),
        error_code: None,
    };
    let came = PartyUpdate {
        joined: Some(member.record(PartyMemberMask::ALL)),
        ..update(CAME)
    };
    world.send(session, Packet::PartyJoinResponse(joined));
    tell(world, number, came);
    let party = party_mut(world, number);
    party.members.push(member);
    let roster = party.roster(number);
    world.send(session, roster);
}

/// The character `uid` as a member, with its session.
pub(super) fn coming(world: &World, uid: u32) -> Option<(SessionId, Member)> {
    let (player, jid) = (world.player(uid)?, world.jid(uid)?);
    let guild = guild::name_of(world, player.character.id);
    let member = Member::new(player, &world.boosts(uid), jid, guild);
    Some((player.session, member))
}

/// The member at `place` goes out of the party `number`, and all members hear
/// it, that one too. Of two no party is left. Where the leader goes, the next
/// in the list leads [F OpenVSRO, 3fd41c714].
pub(super) fn leave(world: &mut World, number: u32, place: usize, why: Why) {
    let members = &party(world, number).members;
    if members.len() <= 2 {
        tell(world, number, dissolved());
        world.state_mut::<Parties>().open.remove(&number);
        return;
    }
    let went = PartyUpdate {
        member_id: Some(members[place].jid),
        removal_code: Some(why as u8),
        ..update(WENT)
    };
    tell(world, number, went);
    let party = party_mut(world, number);
    party.members.remove(place);
    if place == 0 {
        let leads = PartyUpdate {
            type9_tail: Some(party.leader().jid),
            ..update(NEW_LEADER)
        };
        tell(world, number, leads);
    }
}

/// A character leaves the world. A member that teleports stays one; a member
/// whose session ends goes out of its party.
fn gone(world: &mut World, uid: u32) {
    let Some(character) = world.player(uid).map(|p| p.character.id) else {
        return;
    };
    let member = party_of(world, uid);
    let teleports = world.session_of(uid).is_some();
    let under_way = &mut world.state_mut::<Parties>().under_way;
    if teleports {
        if member.is_some() {
            under_way.insert(character);
        }
        return;
    }
    under_way.remove(&character);
    if let Some((number, place)) = member {
        leave(world, number, place, Why::SessionEnded);
    }
}

/// A character is in the game. The client of a member that teleported was told
/// nothing on the way, so it gets the roster, or hears that the party is over
/// where it is no member any more [F OpenVSRO, 3fd41c714].
fn back(world: &mut World, uid: u32) {
    let player = world.player(uid);
    let player = player.expect("a character in the game has a player");
    let (session, character) = (player.session, player.character.id);
    if !world.state_mut::<Parties>().under_way.remove(&character) {
        return;
    }
    let news = match party_of(world, uid) {
        Some((number, _)) => party(world, number).roster(number),
        None => Packet::PartyUpdate(dissolved()),
    };
    world.send(session, news);
}

/// Tells the members of every party what changed of the others: one part of
/// one member in an 0x3864 type 6 [V capture, peer vSRO: 135 of 135]. A member
/// that teleports waits until it is back.
fn tell_changes(world: &mut World) {
    let mut open = std::mem::take(&mut world.state_mut::<Parties>().open);
    let mut news = Vec::new();
    if !open.is_empty() {
        let players = world.players().map(|(uid, p)| (p.character.id, (uid, p)));
        let players: BTreeMap<u32, (u32, &Player)> = players.collect();
        for party in open.values_mut() {
            party.catch_up(world, &players, &mut news);
        }
    }
    world.state_mut::<Parties>().open = open;
    for (others, change) in news {
        world.broadcast(&others, Packet::PartyUpdate(change));
    }
}

/// Who hears a line of the character `uid` to its party: the members that are
/// in the game. Without a party its client is told 0x200A
/// [F OpenVSRO, 3fd41c714] [V capture, peer vSRO].
fn hearers(world: &World, uid: u32) -> Result<Vec<SessionId>, u16> {
    let (number, _) = party_of(world, uid).ok_or(NO_PARTY)?;
    Ok(present(world, number))
}

/// The members of the party `number` that are in the game; the client of one
/// that teleports takes no frame (`features/travel/loading.rs`).
fn present(world: &World, number: u32) -> Vec<SessionId> {
    let party = party(world, number);
    let players = world.players().map(|(_, player)| player);
    let present = players.filter(|p| party.has(p.character.id));
    present.map(|p| p.session).collect()
}

/// Sends `update` to the members of the party `number` that are in the game.
fn tell(world: &mut World, number: u32, update: PartyUpdate) {
    let present = present(world, number);
    world.broadcast(&present, Packet::PartyUpdate(update));
}

fn party_mut(world: &mut World, number: u32) -> &mut Party {
    let open = &mut world.state_mut::<Parties>().open;
    open.get_mut(&number).expect("the party is open")
}

fn dissolved() -> PartyUpdate {
    PartyUpdate {
        dismiss_reason: Some(DISSOLVED_CODE),
        ..update(DISSOLVED)
    }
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
    pub fn is_full(&self) -> bool {
        self.members.len() >= usize::from(self.setup.capacity())
    }

    /// Whether another member fits.
    pub fn room(&self) -> Result<(), u16> {
        match self.is_full() {
            true if self.setup.is_exp_shared() => Err(FULL_SHARED),
            true => Err(FULL),
            false => Ok(()),
        }
    }

    /// The place of the member with the JID `jid`.
    pub fn place(&self, jid: u32) -> Option<usize> {
        let mut members = self.members.iter();
        members.position(|m| m.jid == jid)
    }

    pub fn leader(&self) -> &Member {
        &self.members[0]
    }

    pub fn size(&self) -> u8 {
        self.members.len() as u8
    }

    /// The place of the character with this id in the store, if it is a member.
    pub fn place_of(&self, character: u32) -> Option<usize> {
        let mut members = self.members.iter();
        members.position(|m| m.character == character)
    }

    /// Whether the character with this id in the store is a member.
    pub fn has(&self, character: u32) -> bool {
        self.place_of(character).is_some()
    }

    /// Takes over what changed of the members since the last step, and adds it
    /// to `news` with the sessions that hear it. `players` are the characters
    /// in the game by their ids in the store.
    fn catch_up(
        &mut self,
        world: &World,
        players: &BTreeMap<u32, (u32, &Player)>,
        news: &mut Vec<(Vec<SessionId>, PartyUpdate)>,
    ) {
        let present = |m: &Member| players.get(&m.character).map(|(_, p)| (m.jid, p.session));
        let present: Vec<(u32, SessionId)> = self.members.iter().filter_map(present).collect();
        for member in &mut self.members {
            let Some(&(uid, player)) = players.get(&member.character) else {
                continue;
            };
            let guild = guild::name_of(world, member.character);
            for part in member.catch_up(player, &world.boosts(uid), guild) {
                let others = present.iter().filter(|(jid, _)| *jid != member.jid);
                let change = PartyUpdate {
                    member_id: Some(member.jid),
                    member_update: Some(member.record(part)),
                    ..update(CHANGED)
                };
                news.push((others.map(|(_, session)| *session).collect(), change));
            }
        }
    }

    /// The whole party (0x3065): its number, the leader's JID, the setup and
    /// every member's record.
    fn roster(&self, number: u32) -> Packet {
        let members = self.members.iter();
        let members: Vec<_> = members.map(|m| m.record(PartyMemberMask::ALL)).collect();
        Packet::PartyData(PartyData {
            presence: 0xFF,
            party_number: number,
            master_join_id: Some(self.leader().jid),
            setup: Some(self.setup.0),
            member_count: Some(self.size()),
            members,
        })
    }
}
