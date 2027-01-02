//! The hunt for the monsters a quest asks for, and for characters in the shrines.

use super::gather::hand_in;
use super::journal::{self, goals, open};
use super::tools::find;
use super::{quest, turns};
use crate::gameworld::SHRINES;
use crate::outfit;
use crate::quests::{Goal, Task};
use crate::registrar::{Death, Registrar};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.on_kill(killed);
    r.on_death(slain);
}

/// The last hit of the character `killer` killed `monster`, whoever else hurt it.
fn killed(world: &mut World, killer: u32, monster: u32) {
    let Some(monster) = world.monster(monster) else {
        return;
    };
    let monster = (monster.ref_id, monster.data.rarity);
    count(world, killer, |goal| asks(goal, monster));
}

/// Whether a kill of `monster`, its ref and its rarity, counts for `goal`. That it
/// was a party monster does not matter [F OpenVSRO, e404152d5].
fn asks(goal: &Goal, (monster, rarity): (u32, u8)) -> bool {
    match &goal.task {
        Task::Hunt {
            monsters,
            rarity: asked,
        } => monsters.contains(&monster) && asked.is_none_or(|asked| asked == rarity & 0x0F),
        _ => false,
    }
}

/// A character died by a blow. In the shrines and the hall in front of them it counts by the
/// suit that it wears and the level that it had. The job of who struck it does not matter
/// [F OpenVSRO, e404152d5].
fn slain(world: &mut World, death: Death) {
    let Some(fallen) = world.player(death.uid) else {
        return;
    };
    if !SHRINES.contains(&fallen.character.position.region) {
        return;
    }
    let Some(worn) = outfit::job_of(world, death.uid) else {
        return;
    };
    count(world, death.by, |goal| match &goal.task {
        Task::Slay { jobs, level } => jobs.contains(&worn) && *level <= death.level,
        _ => false,
    });
}

/// What the character `killer` killed counts for each quest with a goal that `asks` for it, for
/// who is next in turn or for everyone ([`Share`](crate::quests::Share)). If who is next needs no
/// more of them then, it counts for the one after it, too.
fn count(world: &mut World, killer: u32, asks: impl Fn(&Goal) -> bool) {
    for (quest, hunters) in turns::in_turn(world, killer, &asks) {
        for uid in hunters {
            journal::advance(world, uid, quest, |quest, deeds| {
                for (number, goal) in goals(quest).filter(|(_, goal)| asks(goal)) {
                    let kills = deeds.entry(number).or_default();
                    *kills = goal.count.min(*kills + 1);
                }
            });
            prove(world, uid, quest);
            turns::had_turn(world, quest, uid);
            if open(world, uid).any(|(open, goal)| open.id == quest && asks(goal)) {
                break;
            }
        }
    }
}

/// Once the character `uid` has nothing left to hunt for the quest `id`, what it was given with it
/// becomes the proof of that.
fn prove(world: &mut World, uid: u32, id: u32) {
    let proof = quest(world, id).and_then(|quest| quest.proof);
    let Some([(given, _), (proof, _)]) = proof else {
        return;
    };
    if open(world, uid).all(|(quest, _)| quest.id != id) {
        hand_in(world, uid, &[given]);
        find(world, uid, proof);
    }
}
