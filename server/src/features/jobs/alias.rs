//! The alias, which the others read while a character wears the suit of its job
//! (0x70E3).

use packets::agent::job::{
    job_error, JobAliasRequest, JobAliasResponse, JOB_ALIAS_CHECK, JOB_ALIAS_TAKE,
};
use packets::Packet;

use super::{career, character, master, pay, serves, set_career, Careers};
use crate::names::is_allowed;
use crate::outfit::in_suit;
use crate::registrar::{Phases, Registrar};
use crate::store::Character;
use crate::world::{Reason, SessionId, World};

/// For another alias, for each level of the character. The first is free.
const PRICE: u64 = 50_000;

pub(super) fn register(r: &mut Registrar) {
    r.handle(name, Phases::GAME);
}

/// 0x70E3.
fn name(world: &mut World, session: SessionId, request: JobAliasRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let named = named(world, uid, &request);
    let JobAliasRequest { kind, alias, .. } = request;
    let answer = match named {
        Ok(()) => JobAliasResponse::Granted { kind, alias },
        Err(code) => JobAliasResponse::Refused { code, kind, alias },
    };
    world.send(session, Packet::JobAliasResponse(answer));
    Ok(())
}

fn named(world: &mut World, uid: u32, request: &JobAliasRequest) -> Result<(), u16> {
    let JobAliasRequest { kind, alias, .. } = request;
    let npc = master(world, uid, request.npc_unique_id)?;
    let Character {
        id,
        ref_id,
        level,
        gold,
        ..
    } = *character(world, uid);
    let mut career = career(world, id);
    serves(world, npc, career.job.ok_or(job_error::NO_JOB)?)?;
    if in_suit(character(world, uid)) {
        return Err(job_error::IN_SUIT);
    }
    if !is_allowed(alias) || !(2..=12).contains(&alias.len()) {
        return Err(job_error::NO_ALIAS);
    }
    let price = match (*kind, career.alias.is_empty()) {
        (JOB_ALIAS_CHECK, _) | (JOB_ALIAS_TAKE, true) => 0,
        (JOB_ALIAS_TAKE, false) => PRICE * u64::from(level),
        _ => return Err(job_error::OTHER_GUILD),
    };
    if gold < price {
        return Err(job_error::NOT_ENOUGH_GOLD);
    }
    is_free(world, alias)?;
    if *kind == JOB_ALIAS_TAKE {
        career.alias.clone_from(alias);
        career.origin = world.refdata().country(ref_id).unwrap_or(0);
        set_career(world, id, career);
        pay(world, uid, price);
    }
    Ok(())
}

/// An error if a character has the alias or this name. That the case makes no
/// difference is ours [U].
fn is_free(world: &World, alias: &str) -> Result<(), u16> {
    let mut careers = world.state::<Careers>().0.iter();
    if careers.any(|(_, career)| career.alias.eq_ignore_ascii_case(alias)) {
        return Err(job_error::ALIAS_TAKEN);
    }
    match world.character_named(alias) {
        Some(_) => Err(job_error::NAME_TAKEN),
        None => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// The character `uid` goes by `alias` in the suit of its job.
    pub(crate) fn goes_by(world: &mut World, uid: u32, alias: &str) {
        let id = character(world, uid).id;
        let mut career = career(world, id);
        career.alias = alias.to_owned();
        set_career(world, id, career);
    }
}
