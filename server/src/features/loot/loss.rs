//! What a death costs a character from its bag. Of 101 by a monster that is no robber of
//! its, or by an enemy in a guild war, from level 11 on, 6 cost it what lies in one of its
//! slots, a stack as a whole. It lands beside the character, and whoever comes first may
//! have it [F OpenVSRO, e404152d5].
//!
//! At the original a murderer loses more often, and first what it wears. Nobody
//! can be one here yet.

use packets::agent::ingame::CharacterDied;
use sro_textdata::itemdata::ItemDataRow;

use super::throw::let_go;
use crate::features::combat::api::SPARED_LEVEL;
use crate::features::inventory::api::answer;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::Character;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.on_death(died);
}

/// The character `uid` died and loses what [`lost`] says, unless a foe of its job killed it
/// or one in free battle. Its client is told as if it had thrown it away.
fn died(world: &mut World, uid: u32, _by: u32, cause: u8) {
    if !matches!(cause, CharacterDied::MONSTER | CharacterDied::GUILD_WAR) {
        return;
    }
    let mut chance = world.chance().fork();
    let player = world.player(uid).expect("who died is in the world");
    let session = player.session;
    if let Some(at) = lost(&player.character, world.refdata(), &mut chance) {
        let done = let_go(world, uid, at);
        world.send(session, answer(Ok(done)));
    }
}

/// Which item of its bag a death costs `character`, if any. Each is as likely,
/// and if the one that is drawn is to stay, none is lost.
///
/// The level is the one the death left it: who falls from level 11 to 10 keeps
/// everything, while the original draws by the level before.
pub(super) fn lost(
    character: &Character,
    data: &RefData,
    chance: &mut fastrand::Rng,
) -> Option<usize> {
    let bag = &character.bag;
    if character.level <= SPARED_LEVEL || bag.is_empty() || chance.u8(..101) >= 6 {
        return None;
    }
    let at = chance.usize(..bag.len());
    data.item(bag[at].ref_id).is_some_and(falls).then_some(at)
}

/// Whether a death can cost a character this item. It keeps the equipment of a
/// Seal (rarity 2) or a set (6), event items and what holds a monster.
fn falls(row: &ItemDataRow) -> bool {
    let stays = match row.type_ids() {
        Some((3, 1, ..)) => matches!(row.rarity(), 2 | 6),
        Some((3, 2, ..) | (3, 3, 9, _)) => true,
        _ => false,
    };
    row.falls_at_death() && !stays
}
