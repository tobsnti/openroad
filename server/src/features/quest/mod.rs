//! Quests: an NPC gives one, and the character hunts what it asks for.
//!
//! Idea: what a quest asks and gives is in the reference data
//! ([`crate::quests`]), and one set of rules plays all of them. Kept is only
//! what a character did for its quests ([`journal`]).
//!
//! No capture has a quest that is taken. All here is [F OpenVSRO, e404152d5],
//! and what is not has its mark.

mod hunt;
mod journal;
mod reward;
mod tables;
mod talk;
#[cfg(test)]
mod tests;

use crate::quests::Quest;
use crate::registrar::Registrar;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    hunt::register(r);
    journal::register(r);
    reward::register(r);
    talk::register(r);
}

/// The texts of a quest, by the number at the end of their keys.
#[derive(Clone, Copy)]
enum Text {
    Offer = 1,
    Taken,
    Denied,
    Running,
    Reward,
    Done,
}

/// The key of what the player reads at a point of `quest`.
fn text(quest: &Quest, text: Text) -> String {
    format!("SN_TALK_{}_{:02}", quest.code, text as u8)
}

/// The quest with the number `id`.
fn quest(world: &World, id: u32) -> Option<&Quest> {
    let mut quests = world.refdata().quests().iter();
    quests.find(|quest| quest.id == id)
}
