//! The hunt for the monsters a quest asks for.

use super::journal::{goals, open, Journals};
use super::news::news;
use super::{quest, turns};
use crate::quests::Goal;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.on_kill(killed);
}

/// The last hit of the character `killer` killed `monster`, whoever else hurt it.
/// For a quest this counts for who is next in turn. If that one needs no more of
/// them then, it counts for the one after it, too.
fn killed(world: &mut World, killer: u32, monster: u32) {
    let Some(monster) = world.monster(monster) else {
        return;
    };
    let monster = (monster.ref_id, monster.data.rarity);
    let asks = |goal: &Goal| asks(goal, monster);
    for (quest, hunters) in turns::in_turn(world, killer, asks) {
        for uid in hunters {
            count(world, uid, quest, monster);
            turns::had_turn(world, quest, uid);
            if open(world, uid).any(|(open, goal)| open.id == quest && asks(goal)) {
                break;
            }
        }
    }
}

/// Whether a kill of `monster`, its ref and its rarity, counts for `goal`. That it
/// was a party monster does not matter [F OpenVSRO, e404152d5].
fn asks(goal: &Goal, (monster, rarity): (u32, u8)) -> bool {
    goal.item.is_none()
        && goal.monsters.contains(&monster)
        && goal.rarity.is_none_or(|asked| asked == rarity & 0x0F)
}

/// Adds a kill of `monster` to each goal of the quest `id` that asks for it, for
/// the character `uid`, and tells its client.
fn count(world: &mut World, uid: u32, id: u32, monster: (u32, u8)) {
    let (Some(player), Some(quest)) = (world.player(uid), quest(world, id)) else {
        return;
    };
    let (session, character) = (player.session, &player.character);
    let Some(journal) = world.state::<Journals>().0.get(character.id) else {
        return;
    };
    let mut journal = journal.clone();
    let before = journal.counts(quest, &character.bag);
    if let Some(kills) = journal.taken.get_mut(&id) {
        for (number, goal) in goals(quest).filter(|(_, goal)| asks(goal, monster)) {
            let kills = kills.entry(number).or_default();
            *kills = goal.count.min(*kills + 1);
        }
    }
    let after = journal.counts(quest, &character.bag);
    let told = before.zip(after);
    let told = told.map(|(before, after)| news(quest, journal.times(id), &before, &after));
    let character = character.id;
    world.state_mut::<Journals>().0.insert(character, journal);
    for packet in told.into_iter().flatten() {
        world.send(session, packet);
    }
}
