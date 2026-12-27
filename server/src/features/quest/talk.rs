//! The talk in which an NPC gives its quests.
//!
//! Idea: what the character can say leads to what the NPC says next, so each step
//! of the talk is a function and nothing has to be kept between them.

use super::journal::{self, Journals, DONE};
use super::{quest, reward, text, Text};
use crate::quests::Quest;
use crate::registrar::Registrar;
use crate::talk::{self, Entry};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.topics(topics);
}

/// The quests the NPC `npc` has for the character `uid`: those it took, and those
/// it is of the level for and can do again or for the first time, once it has done
/// those that come before.
fn topics(world: &World, uid: u32, npc: u32) -> Vec<Entry> {
    let (Some(player), Some(npc)) = (world.player(uid), world.npc(npc)) else {
        return Vec::new();
    };
    let journal = world.state::<Journals>().0.get(player.character.id);
    let times = |id| journal.map_or(0, |journal| journal.times(id));
    let can_take = |quest: &Quest| {
        let left = quest.times == 0 || times(quest.id) < quest.times.into();
        let next = quest.after.iter().all(|before| times(*before) > 0);
        left && next && player.character.level >= quest.level
    };
    let has = |quest: &&Quest| {
        let taken = journal.is_some_and(|journal| journal.taken.contains_key(&quest.id));
        quest.npc == npc.ref_id && (taken || can_take(quest))
    };
    let quests = world.refdata().quests().iter().filter(has);
    let entries = quests.map(|quest| Entry::new(format!("SN_{}", quest.code), open, quest.id));
    entries.collect()
}

/// The character asks for the quest `id`.
fn open(world: &mut World, uid: u32, id: u32) {
    match journal::state(world, uid, id) {
        None => {
            let words = if journal::times(world, uid, id) > 0 {
                Text::Again
            } else {
                Text::Offer
            };
            let entries = vec![
                Entry::new("SN_TALK_COMMON_ACCEPT", accept, id),
                Entry::new("SN_TALK_COMMON_DENY", deny, id),
            ];
            say(world, uid, id, words, entries);
        }
        Some(DONE) if reward::has_room(world, uid, id) => reward::show(world, uid, id),
        Some(DONE) => last_word(world, uid, id, Text::NoRoom),
        Some(_) => last_word(world, uid, id, Text::Running),
    }
}

fn accept(world: &mut World, uid: u32, id: u32) {
    journal::take(world, uid, id);
    last_word(world, uid, id, Text::Taken);
}

fn deny(world: &mut World, uid: u32, id: u32) {
    last_word(world, uid, id, Text::Denied);
}

/// The NPC says `words` of the quest `id`, after which there is only to go.
fn last_word(world: &mut World, uid: u32, id: u32, words: Text) {
    let go = |world: &mut World, uid, _| talk::dismiss(world, uid);
    let entries = vec![Entry::new("SN_TALK_COMMON_OK", go, id)];
    say(world, uid, id, words, entries);
}

fn say(world: &mut World, uid: u32, id: u32, words: Text, entries: Vec<Entry>) {
    if let Some(quest) = quest(world, id) {
        talk::say(world, uid, text(quest, words), entries);
    }
}
