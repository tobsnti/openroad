//! What a fortress brings the guild that holds it when a war ends: an item for its master, and
//! SP-EXP for all of its union who are still in there [F OpenVSRO, e404152d5]. A fortress
//! without rows in the user's data brings nothing, and nobody hears of it.

use packets::agent::siege::SiegeUpdate;
use packets::Packet;
use sro_textdata::siegereward::RefSiegeFortressReward;

use super::applications::{tell_guild, tell_union};
use super::{holder, kin, those_in};
use crate::features::inventory::api::{stow, tell_given, GIVEN};
use crate::features::progress::api::gain;
use crate::store::Item;
use crate::world::World;

/// The kinds of [`RefSiegeFortressReward`].
const ITEM: u8 = 1;
const SP_EXP: u8 = 5;

pub(super) fn pay(world: &mut World, fortress: u32) {
    let rows = world.refdata().war_rewards().holding.rows().iter();
    let rows = rows.filter(|row| row.fortress_id == fortress).copied();
    let rows: Vec<RefSiegeFortressReward> = rows.collect();
    let Some(guild) = holder(world, fortress).filter(|_| !rows.is_empty()) else {
        return;
    };
    for row in &rows {
        match row.kind {
            ITEM => reward_master(world, guild, Item::new(0, row.value, row.count)),
            SP_EXP => {
                let is_its =
                    |uid: &u32| world.guild_of(*uid).is_some_and(|of| kin(world, guild, of));
                let its: Vec<u32> = those_in(world, fortress).filter(is_its).collect();
                for uid in its {
                    let level = world.player(uid).expect("it is in there").character.level;
                    gain(world, uid, uid, 0, sp_exp(world, level, row.value));
                }
            }
            _ => {}
        }
    }
    let tell = match rows.iter().any(|row| row.kind == SP_EXP) {
        true => tell_union,
        false => tell_guild,
    };
    tell(world, guild, SiegeUpdate::Rewarded);
}

/// `times` the EXP of a monster of `level`.
pub(super) fn sp_exp(world: &World, level: u8, times: u32) -> u32 {
    let of_level = world.refdata().levels().mob_exp(level).unwrap_or(0);
    of_level.saturating_mul(times)
}

/// Its master gets `item`, but only if it is in the game.
fn reward_master(world: &mut World, guild: u32, item: Item) {
    let master = world.known_guild(guild).map(|its| its.master);
    let master = master.and_then(|name| world.player_named(name));
    let Some((uid, session)) = master.map(|(uid, player)| (uid, player.session)) else {
        return;
    };
    match stow(world, uid, item, GIVEN) {
        Ok(got) => tell_given(world, session, &got),
        Err(_) => {
            let full = SiegeUpdate::RewardDidNotFit { other: 0 };
            world.send(session, Packet::SiegeUpdate(full));
        }
    }
}
