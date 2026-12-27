//! The commands of the game masters (0x7010), each for an account whose level
//! is high enough ([`level`]). A player's account may give none.
//!
//! Idea: a command is a function that changes the world and says how it went.
//! The right, the answer (0xB010) and the log are the same for all of them and
//! stand here once. What a command does is the original's [F OpenVSRO,
//! e404152d5]; where that one stays silent or reports a success that was none,
//! this server says what went wrong.

pub(crate) mod api;
mod body;
mod level;
mod look;
mod monsters;
mod places;
mod tables;
#[cfg(test)]
mod tests;

use packets::agent::ingame::{
    gm_error, GmCommand, GmReport, GmResponse, BODY_STATE_GM_INVINCIBLE, BODY_STATE_GM_INVISIBLE,
    GM_RESULT_FAIL, GM_RESULT_OK,
};
use packets::Packet;

use crate::features::combat::api::slay;
use crate::features::travel::api::start_teleport;
use crate::registrar::{Phases, Registrar};
use crate::store::{AccountId, Position};
use crate::world::{Player, Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    body::register(r);
    level::register(r);
    r.handle(request, Phases::GAME);
}

/// What a command did.
#[derive(Default)]
struct Done {
    report: GmReport,
    /// Who leaves for another place. It goes once the answer is sent: a client
    /// that changes its place drops every frame until its new record.
    goes: Option<(u32, Position)>,
}

/// How a command went, or why it failed ([`gm_error`]).
type Outcome = Result<Done, u16>;

/// 0x7010. Whether the account may is asked first [F OpenVSRO, e404152d5].
fn request(world: &mut World, session: SessionId, command: GmCommand) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let account = world.jid(uid).ok_or(Reason::NotHandled)?;
    let level = world.gm_level(AccountId(account));
    let code = command.code();
    let allowed = level::least(code).is_some_and(|least| level >= least);
    let line = format!("gm: account {account} (level {level}) as {uid}: {command:?}");
    let outcome = if allowed {
        carry_out(world, uid, command)
    } else {
        Err(gm_error::NOT_ALLOWED)
    };
    let (result, gm_command_id, done) = match outcome {
        Ok(done) => (GM_RESULT_OK, code, done),
        Err(why) => (GM_RESULT_FAIL, why, Done::default()),
    };
    eprintln!("{line}: {result} {gm_command_id:#06x}");
    let answer = GmResponse {
        result,
        gm_command_id,
        report: done.report,
    };
    world.send(session, Packet::GmResponse(answer));
    if let Some((uid, to)) = done.goes {
        start_teleport(world, uid, to);
    }
    Ok(())
}

fn carry_out(world: &mut World, uid: u32, command: GmCommand) -> Outcome {
    // These fail with their own number, for the original has no other for them.
    let own = command.code();
    match command {
        GmCommand::FindUser { name } => look::find(world, &name),
        GmCommand::GoTown => places::home(world, uid),
        GmCommand::ToTown { name } => places::home(world, named(world, &name)?.0),
        GmCommand::WorldStatus => Ok(look::count(world)),
        GmCommand::Stat { name } => look::values(world, &name),
        GmCommand::LoadMonster {
            ref_id,
            count,
            rarity,
        } => {
            let called = monsters::call(world, uid, (ref_id, rarity), count);
            called.map(|_| Done::default()).ok_or(own)
        }
        GmCommand::MakeItem { ref_id, value } => {
            let made = monsters::make(world, uid, ref_id, value);
            made.map(|()| Done::default()).ok_or(own)
        }
        GmCommand::MoveToUser { name } => places::join(world, uid, &name),
        GmCommand::Zoe { ref_id, count } => {
            let called = monsters::call(world, uid, (ref_id, 0), count).ok_or(own)?;
            for monster in called {
                slay(world, Some(uid), monster);
            }
            Ok(Done::default())
        }
        GmCommand::Ban { name } => look::cut_off(world, &name),
        GmCommand::Invisible => body::toggle(world, uid, BODY_STATE_GM_INVISIBLE),
        GmCommand::Invincible => body::toggle(world, uid, BODY_STATE_GM_INVINCIBLE),
        GmCommand::PosTo { to } => places::go(world, uid, to),
        GmCommand::RecallUser { name, to } => places::fetch(world, uid, &name, to),
        GmCommand::MobKill { unique_id, silent } => {
            let by = (silent == 0).then_some(uid);
            let slain = slay(world, by, unique_id);
            slain.then(Done::default).ok_or(own)
        }
        _ => Err(gm_error::NO_COMMAND),
    }
}

/// The character `name` with its unique id, if it is in the game. Capitals make
/// no other name.
fn named<'a>(world: &'a World, name: &str) -> Result<(u32, &'a Player), u16> {
    let id = world.character_named(name).ok_or(gm_error::NOBODY)?;
    let mut players = world.players();
    let found = players.find(|(_, player)| player.character.id == id);
    found.ok_or(gm_error::NOBODY)
}
