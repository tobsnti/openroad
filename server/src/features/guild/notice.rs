//! The guild's notice, a title and a text for all members (0x70F9). The checks,
//! their order and their codes are the original's [F OpenVSRO, 3fd41c714].

use std::ops::RangeInclusive;

use packets::agent::guild::{GuildChange, GuildNoticeEditAck, GuildNoticeEditRequest, GuildUpdate};
use packets::Packet;

use super::codes::*;
use super::roster::{guild, guild_mut, guild_of, tell};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(write, Phases::GAME);
}

/// How long the title and the text are, in bytes.
const TITLE: RangeInclusive<usize> = 1..=128;
const TEXT: RangeInclusive<usize> = 1..=2048;

/// 0x70F9. Who writes hears the notice with the others, before its answer
/// [V capture, peer vSRO].
fn write(
    world: &mut World,
    session: SessionId,
    request: GuildNoticeEditRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = put_up(world, uid, request.title, request.message);
    let answer = GuildNoticeEditAck::of(outcome);
    world.send(session, Packet::GuildNoticeEditAck(answer));
    Ok(())
}

fn put_up(world: &mut World, uid: u32, title: String, text: String) -> Result<(), u16> {
    let (number, place) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    let guild = guild(world, number);
    if !guild.is_master(place) && !guild.rights(place).can_edit_notice() {
        return Err(PERMISSION_DENIED);
    }
    if !TITLE.contains(&title.len()) {
        return Err(INVALID_NOTICE_TITLE);
    }
    if !TEXT.contains(&text.len()) {
        return Err(INVALID_NOTICE_TEXT);
    }
    let guild = guild_mut(world, number);
    guild.notice = title.clone();
    guild.message = text.clone();
    let change = GuildChange::notice(title, text);
    tell(world, number, GuildUpdate::Guild { change });
    Ok(())
}
