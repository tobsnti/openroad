//! The academy's notice, a title and a text for all members (0x7477)
//! [F OpenVSRO, e404152d5: CTrainingCampManager::RequestNotice].

use std::ops::RangeInclusive;

use packets::agent::academy::{AcademyNoticeEditAck, AcademyNoticeEditRequest, AcademyUpdate};
use packets::Packet;

use super::codes::*;
use super::roster::{academy, academy_mut, academy_of, tell};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(write, Phases::GAME);
}

/// How long the title and the text are, in bytes.
const TITLE: RangeInclusive<usize> = 1..=128;
const TEXT: RangeInclusive<usize> = 1..=2048;

/// 0x7477. Who writes hears the notice with the others, before its answer.
fn write(
    world: &mut World,
    session: SessionId,
    request: AcademyNoticeEditRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = put_up(world, uid, request);
    let answer = AcademyNoticeEditAck::of(outcome);
    world.send(session, Packet::AcademyNoticeEditAck(answer));
    Ok(())
}

fn put_up(world: &mut World, uid: u32, request: AcademyNoticeEditRequest) -> Result<(), u16> {
    let AcademyNoticeEditRequest { title, notice } = request;
    let (number, place) = academy_of(world, uid).ok_or(NO_ACADEMY)?;
    if !academy(world, number).members[place].is_leader() {
        return Err(NOT_FOR_THIS_ROLE);
    }
    if !TITLE.contains(&title.len()) || !TEXT.contains(&notice.len()) {
        return Err(INVALID_NOTICE);
    }
    let academy = academy_mut(world, number);
    academy.title.clone_from(&title);
    academy.notice.clone_from(&notice);
    tell(world, number, AcademyUpdate::Notice { title, notice });
    Ok(())
}
