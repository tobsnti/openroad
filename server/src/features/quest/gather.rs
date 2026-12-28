//! What a quest asks for that monsters drop. A piece falls for one character,
//! nobody else gets it while it is kept for that one, and it counts as long as it
//! is in the bag.

use packets::agent::inventory::InventoryOperationResult;

use super::journal::{open, Journals};
use super::news::news;
use super::{quest, turns};
use crate::features::inventory::api::answer;
use crate::quests::{Goal, Task};
use crate::registrar::Registrar;
use crate::store::Item;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.drops(drops);
    r.wants(|world, uid, ref_id| open(world, uid).any(|(_, goal)| goal.item() == Some(ref_id)));
    r.on_items(count);
}

/// How many of 100 monsters drop a piece. This is our own choice: the original's
/// number is not known [U].
const CHANCE: u8 = 50;

/// What `monster`, which the character `killer` killed, drops for quests: for each
/// quest one piece for a goal at most, and for who is next in turn. Its turn is
/// over once something fell.
fn drops(world: &mut World, killer: u32, monster: u32) -> Vec<(u32, Item)> {
    let Some(monster) = world.monster(monster) else {
        return Vec::new();
    };
    let monster = monster.ref_id;
    let asks = |goal: &Goal| match &goal.task {
        Task::Gather { monsters, .. } => monsters.contains(&monster),
        _ => false,
    };
    let mut drops = Vec::new();
    for (quest, hunters) in turns::in_turn(world, killer, asks) {
        let uid = hunters[0];
        let goals = open(world, uid).filter(|(open, goal)| open.id == quest && asks(goal));
        let mut items: Vec<u32> = goals.filter_map(|(_, goal)| goal.item()).collect();
        items.retain(|_| world.chance().u8(..100) < CHANCE);
        if !items.is_empty() {
            turns::had_turn(world, quest, uid);
        }
        drops.extend(items.into_iter().map(|item| (uid, Item::one(0, item))));
    }
    drops
}

/// The character `uid` has `more` of the item `ref_id` in its bag, or fewer. Its
/// client is told how far its quests are now.
fn count(world: &mut World, uid: u32, ref_id: u32, more: i32) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let session = player.session;
    let Some(journal) = world.state::<Journals>().0.get(player.character.id) else {
        return;
    };
    let mut told = Vec::new();
    for quest in world.refdata().quests() {
        let Some(after) = journal.counts(quest, &player.character.bag) else {
            continue;
        };
        let mut before = after.clone();
        for (goal, count) in quest.goals.iter().zip(&mut before) {
            if goal.item() == Some(ref_id) {
                *count = count.saturating_add_signed(-more);
            }
        }
        told.extend(news(quest, journal.times(quest.id), &before, &after));
    }
    for packet in told {
        world.send(session, packet);
    }
}

/// The item log's number for an item that the server takes [F OpenVSRO, e404152d5].
const TAKEN: u8 = 41;

/// Takes every piece of `items` out of the bag of the character `uid`, which gives
/// them to an NPC or has given up their quest.
pub(super) fn hand_in(world: &mut World, uid: u32, items: &[u32]) {
    let Some(player) = world.player_mut(uid) else {
        return;
    };
    let session = player.session;
    let bag = &mut player.character.bag;
    let given = bag.extract_if(.., |held| items.contains(&held.ref_id));
    let mut given: Vec<Item> = given.collect();
    given.sort_unstable_by_key(|item| item.slot);
    for mut item in given {
        world.log_item(TAKEN, (uid, None), &mut item);
        let slot = item.slot;
        let gone = InventoryOperationResult::Removed { slot, kind: 0 };
        world.send(session, answer(Ok(gone)));
    }
}

/// What the character `uid` has in its bag for the quest `id` alone.
pub(super) fn things(world: &World, uid: u32, id: u32) -> Vec<u32> {
    let (Some(player), Some(quest)) = (world.player(uid), quest(world, id)) else {
        return Vec::new();
    };
    let items = player.character.bag.iter().map(|held| held.ref_id);
    items.filter(|item| quest.owns(*item)).collect()
}
