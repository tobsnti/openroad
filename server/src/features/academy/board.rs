//! The board where an academy looks for members: its list (0x747D), and an entry put up
//! (0x747A), changed (0x747B) and taken down (0x747C). The checks, their order and their
//! codes are the original's [F OpenVSRO, e404152d5: CTrainingCampManager::OnRegisterRecruit
//! to OnRecruitListPage].
//!
//! Idea: an entry belongs to an academy, which has one at most, and its leader answers who
//! applies for it ([`super::apply`]). So it is up only while the leader is in the game, and
//! is not stored.

use std::collections::BTreeMap;

use packets::agent::academy::{ACADEMY_APPRENTICE, ACADEMY_GUARDIAN};
use packets::agent::academy_match::{
    AcademyMatchCreationRequest, AcademyMatchCreationResponse, AcademyMatchDeleteRequest,
    AcademyMatchDeleteResponse, AcademyMatchEditedRequest, AcademyMatchEditedResponse,
    AcademyMatchEntry, AcademyMatchForm, AcademyMatchListPage, AcademyMatchListRequest,
    AcademyMatchListResponse, ACADEMY_SEEKS_APPRENTICES, ACADEMY_SEEKS_GUARDIANS,
};
use packets::Packet;

use super::codes::*;
use super::honor;
use super::penalty::{self, Barred};
use super::roster::{academy, academy_of, player};
use crate::clock::unix_now;
use crate::outfit::in_suit;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Board>();
    r.on_leave(gone);
    r.handle(list, Phases::GAME);
    r.handle(put_up, Phases::GAME);
    r.handle(change, Phases::GAME);
    r.handle(take_down, Phases::GAME);
}

/// The entries on a page, besides the asker's own
/// [F OpenVSRO, e404152d5: CRegMatchMgr::RebuildListMsgs].
const PAGE: usize = 99;

/// The longest title taken, in bytes. The value is ours: the client takes 50 characters, and
/// a page of such titles fits a frame.
const MAX_TITLE: usize = 200;

/// The entries by their numbers, which count up from 1.
#[derive(Default)]
struct Board {
    last: u32,
    entries: BTreeMap<u32, Entry>,
}

pub(super) struct Entry {
    /// The number of the academy.
    pub academy: u32,
    /// [`AcademyMatchForm::seeks`].
    seeks: u8,
    title: String,
    /// When it was put up or last changed, in Unix time.
    at: u32,
}

/// 0x747D: a page of the list (0xB47D), in the order of the numbers; one too far is page 0.
/// The entry of the asker's academy comes first on every page, and again in its place
/// [F OpenVSRO, e404152d5: CTrainingCampManager::OnRecruitListPage].
fn list(
    world: &mut World,
    session: SessionId,
    request: AcademyMatchListRequest,
) -> Result<(), Reason> {
    let own = academy_of(world, world.uid(session)?);
    let own = own.and_then(|(academy, _)| entry_of(world, academy));
    let up = &world.state::<Board>().entries;
    let pages = up.len().div_ceil(PAGE);
    let page = Some(usize::from(request.page)).filter(|page| *page < pages);
    let page = page.unwrap_or(0);
    let on_page = up.keys().copied().skip(page * PAGE).take(PAGE);
    let shown = own.into_iter().chain(on_page);
    let page = AcademyMatchListPage {
        page_count: pages as u8,
        page_index: page as u8,
        entries: shown.map(|number| listed(world, number)).collect(),
    };
    let answer = AcademyMatchListResponse {
        result: 1,
        page: Some(page),
        error_code: None,
    };
    world.send(session, Packet::AcademyMatchListResponse(answer));
    Ok(())
}

/// The entry `number` as the list shows it. No honor rank yet.
fn listed(world: &World, number: u32) -> AcademyMatchEntry {
    let entry = &world.state::<Board>().entries[&number];
    let academy = academy(world, entry.academy);
    let leader = &academy.leader().who;
    AcademyMatchEntry {
        entry: entry.form(number),
        registered_at: entry.at,
        level: leader.level,
        highest_level: leader.max_level,
        leader_ref_id: leader.ref_id,
        leader: leader.name.clone(),
        graduates: academy.graduates,
        honor_rank: honor::rank_of(world, entry.academy),
        guardians: academy.count(ACADEMY_GUARDIAN) as u32,
        apprentices: academy.count(ACADEMY_APPRENTICE) as u32,
    }
}

/// 0x747A: the leader puts up an entry; answered with 0xB47A. The numbers in it are the
/// server's, whatever the client sent.
fn put_up(
    world: &mut World,
    session: SessionId,
    request: AcademyMatchCreationRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let AcademyMatchForm { seeks, title, .. } = valid(request.entry)?;
    let form = may_put_up(world, uid, seeks).map(|academy| {
        let entry = Entry {
            academy,
            seeks,
            title,
            at: unix_now() as u32,
        };
        let board = world.state_mut::<Board>();
        board.last += 1;
        let form = entry.form(board.last);
        board.entries.insert(board.last, entry);
        form
    });
    let graduates = |form: &AcademyMatchForm| academy(world, form.academy_id).graduates;
    let answer = AcademyMatchCreationResponse {
        result: if form.is_ok() { 1 } else { 2 },
        graduates: form.as_ref().ok().map(graduates),
        error_code: form.as_ref().err().copied(),
        entry: form.ok(),
    };
    world.send(session, Packet::AcademyMatchCreationResponse(answer));
    Ok(())
}

/// The academy the character `uid` may put up an entry for that looks for `seeks`, or why it
/// may not.
fn may_put_up(world: &World, uid: u32, seeks: u8) -> Result<u32, u16> {
    if in_suit(&player(world, uid).character) {
        return Err(WEARS_A_SUIT);
    }
    let number = led(world, uid)?;
    if penalty::left(world, uid, Barred::Inviting).is_some() {
        return Err(EXPELLED_LATELY);
    }
    if entry_of(world, number).is_some() {
        return Err(HAS_ENTRY);
    }
    for role in sought(seeks) {
        academy(world, number).room_for(role)?;
    }
    Ok(number)
}

/// 0x747B: the leader changes its entry; answered with 0xB47B. It may look for a role there is
/// no room for [F OpenVSRO, e404152d5: CTrainingCampManager::OnUpdateRecruit].
fn change(
    world: &mut World,
    session: SessionId,
    request: AcademyMatchEditedRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let form = valid(request.entry)?;
    let form = own_entry(world, uid, form.number).map(|entry| {
        entry.seeks = form.seeks;
        entry.title = form.title;
        entry.at = unix_now() as u32;
        entry.form(form.number)
    });
    let answer = AcademyMatchEditedResponse {
        result: if form.is_ok() { 1 } else { 2 },
        error_code: form.as_ref().err().copied(),
        entry: form.ok(),
    };
    world.send(session, Packet::AcademyMatchEditedResponse(answer));
    Ok(())
}

/// The entry `number`, if the character `uid` leads the academy it is of.
fn own_entry(world: &mut World, uid: u32, number: u32) -> Result<&mut Entry, u16> {
    let own = entry_of(world, led(world, uid)?).ok_or(NO_ENTRY)?;
    let entries = &mut world.state_mut::<Board>().entries;
    let entry = entries.get_mut(&own).filter(|_| own == number);
    entry.ok_or(NOT_ONES_ENTRY)
}

/// 0x747C: the leader takes its entry down; answered with 0xB47C.
fn take_down(
    world: &mut World,
    session: SessionId,
    request: AcademyMatchDeleteRequest,
) -> Result<(), Reason> {
    let (uid, number) = (world.uid(session)?, request.number);
    let taken = match led(world, uid) {
        Ok(academy) if entry_of(world, academy) == Some(number) => {
            take_off(world, academy);
            Ok(number)
        }
        Ok(_) => Err(NOT_ONES_ENTRY),
        Err(code) => Err(code),
    };
    let answer = AcademyMatchDeleteResponse {
        result: if taken.is_ok() { 1 } else { 2 },
        error_code: taken.err(),
        number: taken.ok(),
    };
    world.send(session, Packet::AcademyMatchDeleteResponse(answer));
    Ok(())
}

/// The academy `number` has no entry any more.
pub(super) fn take_off(world: &mut World, number: u32) {
    let entries = &mut world.state_mut::<Board>().entries;
    entries.retain(|_, entry| entry.academy != number);
}

/// The entry of the academy `number` goes when there is no room left for anybody it looks for.
/// The leader is not told: its client sees that the academy is full
/// [F OpenVSRO, e404152d5: CTrainingCampManager::ProcessMentorJob].
pub(super) fn take_off_if_full(world: &mut World, number: u32) {
    let academy = academy(world, number);
    let entry = entry_of(world, number).and_then(|entry_number| entry(world, entry_number));
    let is_full = |entry: &Entry| sought(entry.seeks).all(|role| academy.room_for(role).is_err());
    if entry.is_some_and(is_full) {
        take_off(world, number);
    }
}

/// A character leaves the world. The entry of a leader goes with its session and stays
/// through a teleport.
fn gone(world: &mut World, uid: u32) {
    if world.session_of(uid).is_some() {
        return;
    }
    if let Ok(number) = led(world, uid) {
        take_off(world, number);
    }
}

/// The number of the academy the character `uid` leads.
fn led(world: &World, uid: u32) -> Result<u32, u16> {
    let (number, place) = academy_of(world, uid).ok_or(IN_NO_ACADEMY)?;
    match academy(world, number).members[place].is_leader() {
        true => Ok(number),
        false => Err(NOT_FOR_THIS_ROLE),
    }
}

/// The entry `number`, if it is up.
pub(super) fn entry(world: &World, number: u32) -> Option<&Entry> {
    world.state::<Board>().entries.get(&number)
}

/// The number of the entry of the academy `academy`.
pub(super) fn entry_of(world: &World, academy: u32) -> Option<u32> {
    let mut entries = world.state::<Board>().entries.iter();
    let own = entries.find(|(_, entry)| entry.academy == academy);
    own.map(|(number, _)| *number)
}

/// What a leader writes names whom it looks for, and has a title. The original's client sends
/// nothing else [F OpenVSRO, e404152d5: CIFMentorMatch].
fn valid(form: AcademyMatchForm) -> Result<AcademyMatchForm, Reason> {
    let both = ACADEMY_SEEKS_APPRENTICES | ACADEMY_SEEKS_GUARDIANS;
    let has_title = (1..=MAX_TITLE).contains(&form.title.len());
    ((1..=both).contains(&form.seeks) && has_title)
        .then_some(form)
        .ok_or(Reason::NotHandled)
}

/// The roles [`AcademyMatchForm::seeks`] stands for: each has a bit
/// [F OpenVSRO, e404152d5: CTrainingCampManager::OnRegisterRecruit].
fn sought(seeks: u8) -> impl Iterator<Item = u8> {
    let roles = [
        (ACADEMY_SEEKS_APPRENTICES, ACADEMY_APPRENTICE),
        (ACADEMY_SEEKS_GUARDIANS, ACADEMY_GUARDIAN),
    ];
    let sought = roles.into_iter().filter(move |(bit, _)| seeks & bit != 0);
    sought.map(|(_, role)| role)
}

impl Entry {
    pub fn looks_for(&self, role: u8) -> bool {
        sought(self.seeks).any(|sought| sought == role)
    }

    fn form(&self, number: u32) -> AcademyMatchForm {
        AcademyMatchForm {
            number,
            academy_id: self.academy,
            seeks: self.seeks,
            title: self.title.clone(),
        }
    }
}
