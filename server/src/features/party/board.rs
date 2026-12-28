//! The board where a party looks for members: its list (0x706C), and an entry
//! put up (0x7069), changed (0x706A) and taken down (0x706B). The checks,
//! their order and their codes are the original's, as far as this server has
//! the states they read [F OpenVSRO, 3fd41c714].
//!
//! Idea: an entry belongs to a party, or to a character that has none yet and
//! founds one with the first who comes. So a party's entry stays where it is
//! when another member leads. A party's number is given once, so the entry of
//! a party that is over is nobody's: the list passes over it, and its time
//! runs out.

use std::collections::BTreeMap;

use packets::agent::job::Job;
use packets::agent::party::{
    PartyMatchCreationRequest, PartyMatchCreationResponse, PartyMatchDeleteRequest,
    PartyMatchDeleteResponse, PartyMatchEditedRequest, PartyMatchEditedResponse, PartyMatchEntry,
    PartyMatchForm, PartyMatchListPage, PartyMatchListRequest, PartyMatchListResponse,
    PARTY_PURPOSE_THIEF, PARTY_PURPOSE_TRADER,
};
use packets::Packet;

use super::asked;
use super::codes::*;
use super::member::Member;
use super::roster::{self, party_of, MIN_LEVEL};
use crate::clock::unix_now;
use crate::outfit::job_of;
use crate::registrar::{Phases, Registrar};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Board>();
    r.on_leave(gone);
    r.handle(list, Phases::GAME);
    r.handle(put_up, Phases::GAME);
    r.handle(change, Phases::GAME);
    r.handle(take_down, Phases::GAME);
    r.timer(Stage::Timers, expire);
}

/// The entries on a page [F OpenVSRO, 3fd41c714].
const PAGE: usize = 23;

/// An entry stays for an hour after it was put up or last changed
/// [F OpenVSRO, 3fd41c714].
const LIFETIME: u64 = 60 * 60 * STEPS_PER_SECOND;

/// The longest title taken, in bytes. The value is ours, the original's is
/// unknown [U]: far more than anybody types, and a page of them fits a frame.
const MAX_TITLE: usize = 1024;

/// Whether an entry may be for `purpose` when it is of somebody who wears the suit of `job`,
/// and whether such a one may apply for it: traders and hunters have a purpose of their own, so
/// do thieves, and the others are for who wears none [F OpenVSRO, e404152d5].
pub(super) fn fits(purpose: u8, job: Option<Job>) -> bool {
    match job {
        Some(Job::Trader | Job::Hunter) => purpose == PARTY_PURPOSE_TRADER,
        Some(Job::Thief) => purpose == PARTY_PURPOSE_THIEF,
        None => ![PARTY_PURPOSE_TRADER, PARTY_PURPOSE_THIEF].contains(&purpose),
    }
}

/// The entries by their numbers, which count up apart from the parties'
/// [V capture, peer vSRO: entry 5 of party 9].
#[derive(Default)]
struct Board {
    last: u32,
    entries: BTreeMap<u32, Entry>,
}

pub(super) struct Entry {
    owner: Owner,
    setup: u8,
    pub purpose: u8,
    pub level_min: u8,
    pub level_max: u8,
    title: String,
    /// When it was put up or last changed: as the list shows it (Unix time)
    /// and in steps.
    at: u32,
    since: u64,
}

enum Owner {
    /// The party with this number.
    Party(u32),
    /// A character without one, as the leader it would be.
    Alone(Member),
}

/// 0x706C: a page of the list (0xB06C), in the order of the numbers; one too
/// far is page 0. The asker's entry comes first on every page and again in its
/// place [F OpenVSRO, 3fd41c714] [V capture, peer vSRO].
fn list(
    world: &mut World,
    session: SessionId,
    request: PartyMatchListRequest,
) -> Result<(), Reason> {
    let own = entry_of(world, world.uid(session)?);
    let entries = world.state::<Board>().entries.iter();
    let listed = entries.filter_map(|(number, entry)| entry.listed(world, *number));
    let listed: Vec<PartyMatchEntry> = listed.collect();
    let pages = listed.len().div_ceil(PAGE);
    let page = Some(usize::from(request.page_index)).filter(|page| *page < pages);
    let page = page.unwrap_or(0);
    let first = listed.iter().filter(|entry| Some(entry.number) == own);
    let shown = first.chain(listed.iter().skip(page * PAGE).take(PAGE));
    let parties: Vec<PartyMatchEntry> = shown.cloned().collect();
    let page = PartyMatchListPage {
        page_count: pages as u8,
        page_index: page as u8,
        party_count: parties.len() as u8,
        parties,
    };
    let answer = PartyMatchListResponse {
        result: 1,
        page: Some(page),
        error_code: None,
    };
    world.send(session, Packet::PartyMatchListResponse(answer));
    Ok(())
}

/// 0x7069: put up an entry for the party one leads, or alone; answered with
/// 0xB069.
fn put_up(
    world: &mut World,
    session: SessionId,
    request: PartyMatchCreationRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if request.title.len() > MAX_TITLE {
        return Err(Reason::NotHandled);
    }
    let form = owner(world, uid, &request).map(|owner| {
        let entry = Entry {
            owner,
            setup: request.setup,
            purpose: request.purpose,
            level_min: request.level_min,
            level_max: request.level_max,
            title: request.title,
            at: unix_now() as u32,
            since: world.steps(),
        };
        let board = world.state_mut::<Board>();
        board.last += 1;
        let form = entry.form(board.last);
        board.entries.insert(board.last, entry);
        form
    });
    let answer = PartyMatchCreationResponse {
        result: if form.is_ok() { 1 } else { 2 },
        error_code: form.as_ref().err().copied(),
        entry: form.ok(),
    };
    world.send(session, Packet::PartyMatchCreationResponse(answer));
    Ok(())
}

/// Whose the entry is that the character `uid` asks to put up, or why it may
/// not.
fn owner(world: &World, uid: u32, request: &PartyMatchCreationRequest) -> Result<Owner, u16> {
    let (party, own) = (party_of(world, uid), entry_of(world, uid));
    let (_, me) = roster::coming(world, uid).expect("a character in the game has a session");
    match party {
        None if own.is_some() || asked(world, uid) => return Err(RECORD_DUPLICATE),
        None if me.level < MIN_LEVEL => return Err(TOO_LOW_CREATOR_LEVEL),
        Some((_, place)) if place != 0 => return Err(NOT_LEADER),
        _ if !fits(request.purpose, me.job) => return Err(WRONG_JOB),
        _ => {}
    }
    let Some((number, _)) = party else {
        return Ok(Owner::Alone(me));
    };
    let party = roster::party(world, number);
    if own.is_some() {
        Err(RECORD_AGAIN)
    } else if party.setup.0 != request.setup {
        Err(OTHER_SETUP)
    } else if party.is_full() {
        Err(ALREADY_FULL)
    } else {
        Ok(Owner::Party(number))
    }
}

/// 0x706A: change one's entry, but not its setup; answered with 0xB06A. Its
/// time starts anew.
fn change(
    world: &mut World,
    session: SessionId,
    request: PartyMatchEditedRequest,
) -> Result<(), Reason> {
    let (uid, number) = (world.uid(session)?, request.party_number);
    if request.title.len() > MAX_TITLE {
        return Err(Reason::NotHandled);
    }
    let form = may_change(world, uid, &request).map(|()| {
        let since = world.steps();
        let entry = entry_mut(world, number);
        entry.purpose = request.purpose;
        entry.level_min = request.level_min;
        entry.level_max = request.level_max;
        entry.title = request.title;
        entry.at = unix_now() as u32;
        entry.since = since;
        entry.form(number)
    });
    let answer = PartyMatchEditedResponse {
        result: if form.is_ok() { 1 } else { 2 },
        error_code: form.as_ref().err().copied(),
        entry: form.ok(),
    };
    world.send(session, Packet::PartyMatchEditedResponse(answer));
    Ok(())
}

fn may_change(world: &World, uid: u32, request: &PartyMatchEditedRequest) -> Result<(), u16> {
    let entry = led(world, uid, request.party_number)?;
    if !fits(request.purpose, job_of(world, uid)) {
        return Err(WRONG_JOB);
    }
    match entry.setup == request.setup {
        true => Ok(()),
        false => Err(ENTRY_HAS_OTHER_SETUP),
    }
}

/// 0x706B: take one's entry down; answered with 0xB06B.
fn take_down(
    world: &mut World,
    session: SessionId,
    request: PartyMatchDeleteRequest,
) -> Result<(), Reason> {
    let (uid, number) = (world.uid(session)?, request.number);
    let taken = led(world, uid, number).map(|_| number);
    if taken.is_ok() {
        world.state_mut::<Board>().entries.remove(&number);
    }
    let answer = PartyMatchDeleteResponse {
        result: if taken.is_ok() { 1 } else { 2 },
        error_code: taken.err(),
        number: taken.ok(),
    };
    world.send(session, Packet::PartyMatchDeleteResponse(answer));
    Ok(())
}

/// The entry `number`, if the character `uid` leads it: the one it put up
/// alone, or that of the party it leads.
pub(super) fn led(world: &World, uid: u32, number: u32) -> Result<&Entry, u16> {
    if party_of(world, uid).is_some_and(|(_, place)| place != 0) {
        return Err(NOT_LEADER);
    }
    let own = entry_of(world, uid).ok_or(CANT_FIND_ENTRY)?;
    let entry = entry(world, number).ok_or(CANT_FIND_ENTRY)?;
    match own == number {
        true => Ok(entry),
        false => Err(NOT_LEADER),
    }
}

/// The entry `number`; its party may be over.
pub(super) fn entry(world: &World, number: u32) -> Option<&Entry> {
    world.state::<Board>().entries.get(&number)
}

fn entry_mut(world: &mut World, number: u32) -> &mut Entry {
    let entries = &mut world.state_mut::<Board>().entries;
    entries.get_mut(&number).expect("the entry is up")
}

/// The number of the entry of the character `uid`: its party's, or the one it
/// put up alone.
pub(super) fn entry_of(world: &World, uid: u32) -> Option<u32> {
    let character = world.player(uid)?.character.id;
    let party = party_of(world, uid).map(|(number, _)| number);
    let own = |entry: &Entry| match &entry.owner {
        Owner::Party(number) => party == Some(*number),
        Owner::Alone(leader) => leader.character == character,
    };
    let mut entries = world.state::<Board>().entries.iter();
    entries.find_map(|(number, entry)| own(entry).then_some(*number))
}

/// Whether the character `uid` may found a party with the setup `setup`: an
/// entry it put up alone names the setup it is looking for members with
/// [F OpenVSRO, 3fd41c714].
pub(super) fn may_found(world: &World, uid: u32, setup: u8) -> Result<(), u16> {
    let entry = entry_of(world, uid).and_then(|number| entry(world, number));
    match entry.is_none_or(|entry| entry.setup == setup) {
        true => Ok(()),
        false => Err(OTHER_SETUP),
    }
}

/// Founds a party of `leader` and `member`, both in the game. An entry the
/// leader put up alone becomes the party's.
pub(super) fn found(world: &mut World, leader: u32, member: u32, setup: u8) {
    let entry = entry_of(world, leader);
    let party = roster::found(world, leader, member, setup);
    if let (Some(entry), Some(party)) = (entry, party) {
        entry_mut(world, entry).owner = Owner::Party(party);
    }
}

/// The character `uid` comes into the party of the entry `number`, or founds it
/// with `leader`, who put the entry up alone.
pub(super) fn admit(world: &mut World, number: u32, leader: u32, uid: u32) {
    let entry = entry(world, number).expect("the entry is up");
    let setup = entry.setup;
    match entry.owner {
        Owner::Party(party) => roster::join(world, party, uid),
        Owner::Alone(_) => found(world, leader, uid, setup),
    }
}

/// A character leaves the world. The entry it put up alone goes with its
/// session and stays through a teleport.
fn gone(world: &mut World, uid: u32) {
    let Some(character) = world.player(uid).map(|p| p.character.id) else {
        return;
    };
    if world.session_of(uid).is_none() {
        let entries = &mut world.state_mut::<Board>().entries;
        entries.retain(|_, entry| match &entry.owner {
            Owner::Alone(leader) => leader.character != character,
            Owner::Party(_) => true,
        });
    }
}

fn expire(world: &mut World) {
    let now = world.steps();
    let entries = &mut world.state_mut::<Board>().entries;
    entries.retain(|_, entry| now - entry.since < LIFETIME);
}

impl Entry {
    /// The entry as its leader's client is told it.
    fn form(&self, number: u32) -> PartyMatchForm {
        PartyMatchForm {
            party_number: number,
            unknown: match self.owner {
                Owner::Party(party) => party,
                Owner::Alone(_) => 0,
            },
            setup: self.setup,
            purpose: self.purpose,
            level_min: self.level_min,
            level_max: self.level_max,
            title: self.title.clone(),
        }
    }

    /// Who leads it, and how many are in its party; none where that is over.
    pub fn leader<'a>(&'a self, world: &'a World) -> Option<(&'a Member, u8)> {
        match &self.owner {
            Owner::Party(party) => {
                let party = roster::open(world, *party)?;
                Some((party.leader(), party.size()))
            }
            Owner::Alone(leader) => Some((leader, 1)),
        }
    }

    /// Whether another member fits into its party.
    pub fn room(&self, world: &World) -> Result<(), u16> {
        match self.owner {
            Owner::Party(party) => roster::open(world, party).ok_or(CANT_FIND_ENTRY)?.room(),
            Owner::Alone(_) => Ok(()),
        }
    }

    /// The entry as the list shows it; none where its party is over.
    fn listed(&self, world: &World, number: u32) -> Option<PartyMatchEntry> {
        let (leader, members) = self.leader(world)?;
        Some(PartyMatchEntry {
            number,
            registered_at: self.at,
            master_name: leader.name.clone(),
            race_type: world.refdata().country(leader.model).unwrap_or(0),
            member_count: members,
            setup: self.setup,
            purpose: self.purpose,
            level_min: self.level_min,
            level_max: self.level_max,
            title: self.title.clone(),
        })
    }
}
