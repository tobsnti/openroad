//! The scroll with which the master of a guild calls it to where it stands. Whoever is in the
//! game is asked whether to come, which [`crate::features::travel`] does. The next scroll works
//! an hour later, however often its user leaves the game meanwhile [F OpenVSRO, e404152d5].

use packets::agent::inventory::ITEM_USE_ERROR_REUSE_DELAY;

use super::codes::*;
use super::roster::{guild, guild_of, here, player};
use crate::clock::unix_now;
use crate::features::travel::api::{call, may_call};
use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_recalls.sql")];
    r.persist::<Recalls>("guild_recall", steps);
    r.item_use((3, 3, 12, 3), may_recall, recall);
    r.on_erase(|world, character| {
        world.state_mut::<Recalls>().0.remove(character.id);
    });
}

/// By the characters' ids in the store.
pub(super) struct Recalls(pub Kept<Recall>);

#[derive(Clone)]
pub(super) struct Recall {
    /// When the character may use the next scroll, in Unix time.
    pub again: u64,
}

/// What the item data says of a scroll: for how many seconds no other works, how many the
/// gauge of a member shows that comes, and the level the guild needs.
fn terms(world: &World, ref_id: u32) -> Option<(u64, u32, u8)> {
    let row = world.refdata().item(ref_id)?;
    let seconds = |n| u32::try_from(row.param(n)? / 1000).ok();
    let level = row.param(3)?.try_into().ok()?;
    Some((seconds(1)?.into(), seconds(2)?, level))
}

fn may_recall(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    let (number, place) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    let guild = guild(world, number);
    let (_, _, level) = terms(world, ref_id).ok_or(NOT_QUALIFIED)?;
    if !guild.is_master(place) || guild.level < level {
        return Err(NOT_QUALIFIED);
    }
    may_call(world, uid)?;
    let character = player(world, uid).character.id;
    match world.state::<Recalls>().0.get(character) {
        Some(last) if last.again > unix_now() => Err(ITEM_USE_ERROR_REUSE_DELAY),
        _ => Ok(()),
    }
}

fn recall(world: &mut World, uid: u32, ref_id: u32) {
    let asked = "it was asked whether the character may";
    let (number, _) = guild_of(world, uid).expect(asked);
    let (wait, seconds, _) = terms(world, ref_id).expect(asked);
    let character = player(world, uid).character.id;
    let again = unix_now() + wait;
    let recalls = &mut world.state_mut::<Recalls>().0;
    recalls.insert(character, Recall { again });
    let members = here(world, number).map(|(member, _)| member);
    let others = Vec::from_iter(members.filter(|member| *member != uid));
    call(world, uid, &others, seconds);
}
