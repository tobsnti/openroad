//! Founding an academy (0x7470) at a keeper of a warehouse, and ending it (0x7471) from
//! wherever its leader is.

use packets::agent::academy::{
    AcademyCreationRequest, AcademyCreationResponse, AcademyDisbandAck, AcademyDisbandRequest,
    ACADEMY_BEGAN_LATELY, ACADEMY_ENDED_LATELY,
};
use packets::Packet;

use super::board;
use super::codes::*;
use super::penalty::{self, Barred, DAY};
use super::roster::{self, academy, academy_of, player};
use crate::clock::unix_now;
use crate::features::inventory::api::tell_gold;
use crate::placed::WAREHOUSE;
use crate::registrar::{Phases, Registrar};
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(found, Phases::GAME);
    r.handle(disband, Phases::GAME);
}

/// What an academy costs, and the lowest level that founds one
/// [F OpenVSRO, e404152d5: CGObjPC::CheckCreateCamp].
const PRICE: u64 = 100_000;
const MIN_LEVEL: u8 = 60;

/// An academy stays for a week at least, and who ended one waits as long for the next
/// [F OpenVSRO, e404152d5: CTrainingCampCommon::GetFirstWeekSecondsLeft].
const WEEK: u64 = 7 * DAY;

/// 0x7470. The founder is told its gold, then the academy
/// [F OpenVSRO, e404152d5: CTrainingCampManager::OnCampCreated].
fn found(
    world: &mut World,
    session: SessionId,
    request: AcademyCreationRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match may_found(world, uid, request.npc_unique_id) {
        Ok(()) => {
            let player = world.player_mut(uid).ok_or(Reason::NotHandled)?;
            player.character.gold -= PRICE;
            tell_gold(world, uid, 0);
            let number = roster::found(world, uid);
            AcademyCreationResponse {
                result: 1,
                academy: Some(roster::record(world, number)),
                error_code: None,
                seconds_left: None,
            }
        }
        Err(code) => AcademyCreationResponse {
            result: 2,
            academy: None,
            error_code: Some(code),
            seconds_left: (code == ACADEMY_ENDED_LATELY)
                .then(|| penalty::left(world, uid, Barred::Founding).unwrap_or(0)),
        },
    };
    world.send(session, Packet::AcademyCreationResponse(answer));
    Ok(())
}

fn may_found(world: &World, uid: u32, npc: u32) -> Result<(), u16> {
    let character = &player(world, uid).character;
    if character.level < MIN_LEVEL {
        return Err(TOO_LOW_LEVEL);
    }
    if character.gold < PRICE {
        return Err(NOT_ENOUGH_GOLD);
    }
    if academy_of(world, uid).is_some() {
        return Err(IN_ANOTHER_ACADEMY);
    }
    if penalty::left(world, uid, Barred::Founding).is_some() {
        return Err(ACADEMY_ENDED_LATELY);
    }
    if counter(world, uid, npc, WAREHOUSE).is_err() {
        return Err(WRONG_NPC);
    }
    Ok(())
}

/// 0x7471. All hear that the academy ends, before the leader has its answer.
fn disband(world: &mut World, session: SessionId, _: AcademyDisbandRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (error_code, seconds_left) = match may_disband(world, uid) {
        Ok(number) => {
            let leader = player(world, uid).character.id;
            roster::disband(world, number);
            board::take_off(world, number);
            penalty::impose(world, leader, Barred::Founding, WEEK);
            (None, None)
        }
        Err((code, left)) => (Some(code), left),
    };
    let answer = AcademyDisbandAck {
        result: if error_code.is_none() { 1 } else { 2 },
        error_code,
        seconds_left,
    };
    world.send(session, Packet::AcademyDisbandAck(answer));
    Ok(())
}

/// The academy the character `uid` may end, or why it may not, with the seconds it has to
/// wait where that is the reason.
fn may_disband(world: &World, uid: u32) -> Result<u32, (u16, Option<u32>)> {
    let (number, place) = academy_of(world, uid).ok_or((INVALID_TARGET, None))?;
    let academy = academy(world, number);
    if !academy.members[place].is_leader() {
        return Err((NOT_FOR_THIS_ROLE, None));
    }
    match (academy.founded + WEEK).saturating_sub(unix_now()) {
        0 => Ok(number),
        left => Err((ACADEMY_BEGAN_LATELY, Some(left as u32))),
    }
}
