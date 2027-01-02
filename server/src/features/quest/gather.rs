//! What a quest asks for that monsters drop, and the tools ([`super::tools`]) that they
//! drop for it. A piece falls for one character, nobody else gets it while it is kept for
//! that one, and it counts as long as it is in the bag.

use packets::agent::inventory::InventoryOperationResult;

use super::journal::{changed, open};
use super::{hours, quest, turns};
use crate::features::inventory::api::{answer, take, tell_left, TAKEN};
use crate::quests::{Goal, Quest, Task};
use crate::registrar::Registrar;
use crate::store::Item;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.drops(drops);
    r.wants(|world, uid, ref_id| open(world, uid).any(|(_, goal)| goal.owns(ref_id)));
    r.on_items(count);
}

/// How many of 100 monsters drop a piece or a tool where the original's number is not known.
/// This is our own choice [U].
const CHANCE: f32 = 50.0;

/// What a `monster`, its ref and its rarity, drops for the `goal`, if it does. Those that a tool
/// calls have what there is with it, so many of 100 times.
fn dropped(goal: &Goal, (monster, rarity): (u32, u8)) -> Option<(u32, Option<u8>)> {
    if let Task::Gather { monsters, item } = &goal.task {
        return monsters.contains(&monster).then_some((*item, None));
    }
    goal.tools().find_map(|tool| {
        if tool.monsters.contains(&monster) {
            let its = tool.rarity.is_none_or(|asked| asked == rarity & 0x0F);
            return its.then_some((tool.item, None));
        }
        let called = tool.calls.iter().any(|(called, _)| *called == monster);
        (called && !tool.shared).then_some((tool.piece, Some(tool.chance)))
    })
}

/// How many of 100 monsters of the model `monster` drop something for the `quest`.
fn chance(quest: &Quest, monster: u32) -> f32 {
    let mut known = quest.drops.chances.iter();
    known
        .find(|(model, _)| *model == monster)
        .map(|(_, chance)| *chance)
        .or(quest.drops.others)
        .unwrap_or(CHANCE)
}

/// What `monster`, which the character `killer` killed, drops for quests, and for who is next
/// in turn. For a quest that is one piece at most, or one for each of its goals where the list
/// of the [`Drops`](crate::quests::Drops) says so [F OpenVSRO, e404152d5]. The turn is over
/// once something fell.
fn drops(world: &mut World, killer: u32, monster: u32) -> Vec<(u32, Item)> {
    let Some(monster) = world.monster(monster) else {
        return Vec::new();
    };
    let monster = (monster.ref_id, monster.data.rarity);
    let mut drops = Vec::new();
    for (id, hunters) in turns::in_turn(world, killer, |goal| dropped(goal, monster).is_some()) {
        let uid = hunters[0];
        let several = quest(world, id).is_some_and(|quest| quest.drops.several);
        let goals = open(world, uid).filter(|(quest, _)| quest.id == id);
        let items = goals.filter_map(|(quest, goal)| {
            let (item, called) = dropped(goal, monster)?;
            let known = || chance(quest, monster.0);
            Some((item, called.map_or_else(known, f32::from)))
        });
        let items: Vec<_> = items.collect();
        let most = if several { items.len() } else { 1 };
        let fallen = items.into_iter();
        let fallen = fallen.filter(|(_, chance)| world.chance().f32() * 100.0 < *chance);
        let fallen: Vec<_> = fallen.map(|(item, _)| item).take(most).collect();
        if !fallen.is_empty() {
            turns::had_turn(world, id, uid);
        }
        drops.extend(fallen.into_iter().map(|item| (uid, Item::one(0, item))));
    }
    drops
}

/// The character `uid` has `more` of the item `ref_id` in its bag, or fewer. Its
/// client is told how far its quests are now.
fn count(world: &mut World, uid: u32, ref_id: u32, more: i32) {
    if more > 0 {
        hours::found(world, uid, ref_id);
    }
    changed(world, uid, |goal, now| match goal.item() == Some(ref_id) {
        true => now.saturating_add_signed(-more),
        false => now,
    });
}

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

/// The character `uid` has `count` pieces of `item` less.
pub(super) fn lose(world: &mut World, uid: u32, item: u32, count: u32) {
    let Some(session) = world.session_of(uid) else {
        return;
    };
    for left in take(world, uid, item, count) {
        tell_left(world, session, &left, 0);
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
