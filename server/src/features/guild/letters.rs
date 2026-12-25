//! Whom a member may write one letter to at once (0x730C).

use packets::agent::letter::letter_group;

use super::roster::{guild, guild_of, Guild};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    // Who is not in the guild is left out, and nobody is told.
    r.letter_group(letter_group::GUILD, |world, uid, mut names| {
        let members = &of_level(world, uid, 3)?.members;
        names.retain(|name| members.iter().any(|m| m.name.eq_ignore_ascii_case(name)));
        Ok(names)
    });
    // The original client offers the masters of the union, but its server lets
    // any name pass.
    r.letter_group(letter_group::UNION, |world, uid, names| {
        of_level(world, uid, 4)?;
        Ok(names)
    });
}

/// Why a character cannot write to many. The codes, the levels and what is in
/// [`register`] are all [F OpenVSRO, e404152d5].
const NO_GUILD: u16 = 0x6416;
const LEVEL_TOO_LOW: u16 = 0x6415;

/// The guild of the character `uid`, if it is at `level` or above.
fn of_level(world: &World, uid: u32, level: u8) -> Result<&Guild, u16> {
    let (number, _) = guild_of(world, uid).ok_or(NO_GUILD)?;
    let guild = guild(world, number);
    match guild.level >= level {
        true => Ok(guild),
        false => Err(LEVEL_TOO_LOW),
    }
}
