//! What a quest asks for that monsters drop. A piece falls for who killed the
//! monster, nobody else gets it while it is kept for that one, and it counts as
//! long as it is in the bag.

use packets::agent::inventory::InventoryOperationResult;

use super::journal::Journals;
use super::news::news;
use crate::features::inventory::api::answer;
use crate::quests::Goal;
use crate::registrar::Registrar;
use crate::store::Item;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.drops(drops);
    r.wants(|world, uid, ref_id| missing(world, uid).any(|(item, _)| item == ref_id));
    r.on_items(count);
}

/// How many of 100 monsters drop a piece. This is our own choice: the original's
/// number is not known [U].
const CHANCE: u8 = 50;

/// The items that the quests of the character `uid` ask for and that it has not
/// enough of, each with its goal.
fn missing(world: &World, uid: u32) -> impl Iterator<Item = (u32, &Goal)> {
    let player = world.player(uid);
    let quests = player.into_iter().flat_map(move |player| {
        let character = &player.character;
        let journal = world.state::<Journals>().0.get(character.id);
        let quests = world.refdata().quests().iter();
        quests.filter_map(move |quest| Some((quest, journal?.counts(quest, &character.bag)?)))
    });
    let goals = quests.flat_map(|(quest, counts)| quest.goals.iter().zip(counts));
    let open = goals.filter(|(goal, count)| *count < goal.count);
    open.filter_map(|(goal, _)| Some((goal.item?, goal)))
}

/// What `monster` drops for the quests of the character `killer`, one piece for a
/// goal at most.
fn drops(world: &mut World, killer: u32, monster: u32) -> Vec<(u32, Item)> {
    let Some(monster) = world.monster(monster) else {
        return Vec::new();
    };
    let hunted = missing(world, killer).filter(|(_, goal)| goal.monsters.contains(&monster.ref_id));
    let mut items: Vec<u32> = hunted.map(|(item, _)| item).collect();
    items.retain(|_| world.chance().u8(..100) < CHANCE);
    let items = items.into_iter();
    items.map(|item| (killer, Item::one(0, item))).collect()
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
            if goal.item == Some(ref_id) {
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
/// them to an NPC.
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
