//! Quests: an NPC gives one, and the character hunts or gathers what it asks for.
//!
//! Idea: what a quest asks and gives is in the reference data
//! ([`crate::quests`]), and one set of rules plays all of them. Kept is only
//! what a character did for its quests ([`journal`]).
//!
//! No capture has a quest that is taken. All here is [F OpenVSRO, e404152d5],
//! and what is not has its mark.

mod abandon;
mod gather;
mod hunt;
mod journal;
mod news;
mod reward;
mod tables;
mod talk;
#[cfg(test)]
mod tests;
mod turns;

use crate::quests::Quest;
use crate::registrar::Registrar;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    abandon::register(r);
    gather::register(r);
    hunt::register(r);
    journal::register(r);
    reward::register(r);
    talk::register(r);
    turns::register(r);
}

/// What the NPC of a quest says, in the order of [`Quest::texts`].
#[derive(Clone, Copy)]
enum Text {
    Offer,
    Again,
    Taken,
    Denied,
    Running,
    NoRoom,
    Reward,
    Done,
}

/// The key of what the player reads at a point of `quest`.
fn text(quest: &Quest, text: Text) -> String {
    let number = quest.texts[text as usize];
    format!("SN_TALK_{}_{number:02}", quest.code)
}

/// The quest with the number `id`.
fn quest(world: &World, id: u32) -> Option<&Quest> {
    let mut quests = world.refdata().quests().iter();
    quests.find(|quest| quest.id == id)
}
