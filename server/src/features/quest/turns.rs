//! Whose quests a character hunts for: its own, or in turn those of its party.
//!
//! Idea: a party that shares its EXP and its items hunts for all of its members.
//! For each quest they take turns, and only who still needs something has one.

use std::collections::BTreeMap;

use super::journal::open;
use crate::quests::{Goal, Quest, Text};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Turns>();
    r.on_leave(|world, uid| {
        for turns in world.state_mut::<Turns>().0.values_mut() {
            turns.retain(|&turn| turn != uid);
        }
    });
}

/// For each quest the characters that had a turn, by their unique ids. Who had it
/// longest ago is the first.
#[derive(Default)]
struct Turns(BTreeMap<u32, Vec<u32>>);

/// Who needs what the character `killer` hunted: for each quest with an open goal
/// that `asks` for it, the unique ids of those that have this goal, in turn. Who
/// had no turn yet comes first, and of them the leader.
pub(super) fn in_turn(
    world: &World,
    killer: u32,
    asks: impl Fn(&Goal) -> bool,
) -> BTreeMap<u32, Vec<u32>> {
    let Some(player) = world.player(killer) else {
        return BTreeMap::new();
    };
    let gainers = world.gainers(killer, player.character.position);
    let mut together = world.sharers(killer);
    together.retain(|uid| gainers.iter().any(|(gainer, _)| gainer == uid));
    let mut hunters = BTreeMap::<u32, Vec<u32>>::new();
    for uid in together {
        for (quest, _) in open(world, uid).filter(|(_, goal)| asks(goal)) {
            if suits(world, killer, quest) {
                hunters.entry(quest.id).or_default().push(uid);
            }
        }
    }
    for (quest, hunters) in &mut hunters {
        hunters.dedup();
        let turns = world.state::<Turns>().0.get(quest);
        hunters.sort_by_key(|uid| turns?.iter().position(|turn| turn == uid));
    }
    hunters
}

/// Whether the character `uid` hunts in the company that `quest` asks for, which can be
/// a party that shares its EXP and its items ([`Text::Alone`]).
pub(super) fn suits(world: &World, uid: u32, quest: &Quest) -> bool {
    quest.text(Text::Alone).is_empty() || in_company(world, uid)
}

/// Whether the character `uid` is in a party that shares its EXP and its items.
pub(super) fn in_company(world: &World, uid: u32) -> bool {
    world.hunters(uid).len() > 1 && world.sharers(uid).len() > 1
}

/// The character `uid` had its turn with the quest `quest`.
pub(super) fn had_turn(world: &mut World, quest: u32, uid: u32) {
    let turns = world.state_mut::<Turns>().0.entry(quest).or_default();
    turns.retain(|&turn| turn != uid);
    turns.push(uid);
}
