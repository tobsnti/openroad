//! The hunt for the monsters a quest asks for.

use super::journal::{goals, Journals, Kills};
use super::news::news;
use crate::quests::Quest;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.on_kill(killed);
}

/// The last hit of the character `killer` killed `monster`. This counts for the
/// killer alone, whoever else hurt it.
fn killed(world: &mut World, killer: u32, monster: u32) {
    let (Some(player), Some(monster)) = (world.player(killer), world.monster(monster)) else {
        return;
    };
    let (character, session) = (player.character.id, player.session);
    let Some(journal) = world.state::<Journals>().0.get(character) else {
        return;
    };
    let mut journal = journal.clone();
    let mut told = Vec::new();
    for quest in world.refdata().quests() {
        let before = journal.counts(quest, &player.character.bag);
        if let Some(kills) = journal.taken.get_mut(&quest.id) {
            count(quest, kills, monster.ref_id);
        }
        let after = journal.counts(quest, &player.character.bag);
        if let Some((before, after)) = before.zip(after) {
            told.extend(news(quest, journal.times(quest.id), &before, &after));
        }
    }
    if told.is_empty() {
        return;
    }
    world.state_mut::<Journals>().0.insert(character, journal);
    for packet in told {
        world.send(session, packet);
    }
}

/// Adds a kill of `monster` to the `kills` for each goal of `quest` that asks for
/// one more.
fn count(quest: &Quest, kills: &mut Kills, monster: u32) {
    for (number, goal) in goals(quest).filter(|(_, goal)| goal.item.is_none()) {
        let kills = kills.entry(number).or_default();
        if goal.monsters.contains(&monster) && *kills < goal.count {
            *kills += 1;
        }
    }
}
