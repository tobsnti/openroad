//! The blessing of a fortress (0x705E 28): a buff for 30 or 60 minutes that its manager sells to
//! who is of the guild that holds it, or of the union of that. Nobody has two, and the same does
//! not come again within an hour.
//!
//! The checks, their order and their codes are the original's [F OpenVSRO, e404152d5]. **Stated
//! deviations:** if the guild that holds the fortress is in no union, the original sells it to
//! everybody else who is in none too; and who is in no guild hears so at once, not after the price.

use packets::agent::guild_leadership::GP_FOR_BLESSING;
use packets::agent::ingame::ObjectActionUpdate;
use packets::Packet;

use super::applications::row;
use super::cave::guild;
use super::holder;
use super::upgrade::pay;
use crate::placed::MANAGER;
use crate::talk::counter;
use crate::waits::skill_waits;
use crate::world::World;

const NOT_THERE: u16 = 3;
const NO_HOLDER: u16 = 0x2806;
const NO_GUILD: u16 = 0x280B;
const NOT_ENOUGH_POINTS: u16 = 0x280E;
const NOT_ENOUGH_GOLD: u16 = 0x280F;
const NO_BLESSING: u16 = 0x2840;
const FAILED: u16 = 0x2841;
const COOLING: u16 = 0x284A;
/// The code of any skill whose buff another one keeps off.
const HELD: u16 = 0x300C;

/// The character `uid` buys the blessing `id`. Whether it got it: who has one already, or another
/// buff in its place, hears so as of any skill (0xB070), and nothing of the manager.
pub(super) fn buy(
    world: &mut World,
    uid: u32,
    npc: u32,
    fortress: u32,
    id: u32,
) -> Result<bool, u16> {
    counter(world, uid, npc, MANAGER)?;
    row(world, fortress).ok_or(NOT_THERE)?;
    holder(world, fortress).ok_or(NO_HOLDER)?;
    let own = guild(world, uid, fortress, NO_GUILD)?;
    let all = world.refdata().fortress_blessings();
    let data = all.iter().find(|row| row.id == id).ok_or(NO_BLESSING)?;
    if data.fortress_id != fortress {
        return Err(NOT_THERE);
    }
    let (price, points) = (data.gold, data.guild_points);
    let buff = world.refdata().buff(data.skill).ok_or(FAILED)?;
    let place = if all.iter().any(|row| world.has_buff(uid, row.skill)) {
        Err(HELD)
    } else if skill_waits(world, uid, &buff.cast) {
        return Err(COOLING);
    } else {
        world.may_put_buff(uid, &buff)
    };
    let player = world.player(uid).ok_or(NOT_THERE)?;
    let (session, gold) = (player.session, player.character.gold);
    if let Err(error) = place {
        let refused = ObjectActionUpdate::Failure { error };
        world.send(session, Packet::ObjectActionUpdate(refused));
        return Ok(false);
    }
    if gold < price {
        return Err(NOT_ENOUGH_GOLD);
    }
    if world.known_guild(own).ok_or(NO_GUILD)?.points < points {
        return Err(NOT_ENOUGH_POINTS);
    }
    world.spend_guild_points(own, uid, points, GP_FOR_BLESSING);
    pay(world, uid, price);
    world.put_buff(uid, &buff);
    Ok(true)
}
