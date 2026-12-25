//! The talk in which an NPC gives its quests.
//!
//! Idea: what the character can say leads to what the NPC says next, so each step
//! of the talk is a function and nothing has to be kept between them.

use super::journal::{self, Journals};
use super::quest;
use crate::quests::Quest;
use crate::registrar::Registrar;
use crate::talk::{self, Entry};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.topics(topics);
}

// The texts of a quest, by the number at the end of their keys.
const OFFER: u8 = 1;
const TAKEN: u8 = 2;
const DENIED: u8 = 3;
const RUNNING: u8 = 4;

/// The quests the NPC `npc` has for the character `uid`: those it took, and those
/// it is of the level for and has not finished.
fn topics(world: &World, uid: u32, npc: u32) -> Vec<Entry> {
    let (Some(player), Some(npc)) = (world.player(uid), world.npc(npc)) else {
        return Vec::new();
    };
    let journal = world.state::<Journals>().0.get(player.character.id);
    let has = |quest: &&Quest| {
        let finished = journal.is_some_and(|journal| journal.finished.contains(&quest.id));
        let taken = journal.is_some_and(|journal| journal.taken.contains_key(&quest.id));
        quest.npc == npc.ref_id && !finished && (taken || player.character.level >= quest.level)
    };
    let quests = world.refdata().quests().iter().filter(has);
    let entries = quests.map(|quest| Entry::new(format!("SN_{}", quest.code), open, quest.id));
    entries.collect()
}

/// The character asks for the quest `id`.
fn open(world: &mut World, uid: u32, id: u32) {
    if journal::has_taken(world, uid, id) {
        return last_word(world, uid, id, RUNNING);
    }
    let entries = vec![
        Entry::new("SN_TALK_COMMON_ACCEPT", accept, id),
        Entry::new("SN_TALK_COMMON_DENY", deny, id),
    ];
    say(world, uid, id, OFFER, entries);
}

fn accept(world: &mut World, uid: u32, id: u32) {
    journal::take(world, uid, id);
    last_word(world, uid, id, TAKEN);
}

fn deny(world: &mut World, uid: u32, id: u32) {
    last_word(world, uid, id, DENIED);
}

/// The NPC says the text `text` of the quest `id`, after which there is only to go.
fn last_word(world: &mut World, uid: u32, id: u32, text: u8) {
    let go = |world: &mut World, uid, _| talk::dismiss(world, uid);
    say(
        world,
        uid,
        id,
        text,
        vec![Entry::new("SN_TALK_COMMON_OK", go, id)],
    );
}

fn say(world: &mut World, uid: u32, id: u32, text: u8, entries: Vec<Entry>) {
    if let Some(quest) = quest(world, id) {
        let text = format!("SN_TALK_{}_{text:02}", quest.code);
        talk::say(world, uid, text, entries);
    }
}
