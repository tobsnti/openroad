//! Quests: an NPC gives one, and the character hunts or gathers what it asks for, uses
//! the tools for that, catches a monster alive, goes to other NPCs, or fights in a world of
//! its own.
//!
//! Idea: what a quest asks and gives is in the reference data
//! ([`crate::quests`]), and one set of rules plays all of them. Kept is only
//! what a character did for its quests ([`journal`]).
//!
//! No capture has a quest that is taken. All here is [F OpenVSRO, e404152d5],
//! and what is not has its mark.

mod abandon;
mod bet;
mod catch;
mod coming;
mod foe;
mod gather;
mod hearts;
mod hours;
mod hunt;
mod journal;
mod marks;
mod news;
mod party;
mod reward;
mod snare;
mod steps;
mod tables;
mod talk;
#[cfg(test)]
mod tests;
mod tombs;
mod tools;
mod trial;
mod turns;
mod visit;

use crate::quests::{Quest, Text};
use crate::registrar::Registrar;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    abandon::register(r);
    bet::register(r);
    catch::register(r);
    coming::register(r);
    gather::register(r);
    hearts::register(r);
    hours::register(r);
    hunt::register(r);
    journal::register(r);
    marks::register(r);
    party::register(r);
    reward::register(r);
    snare::register(r);
    talk::register(r);
    tombs::register(r);
    tools::register(r);
    trial::register(r);
    turns::register(r);
}

/// The key of the last thing that is said of `quest` at a point of it, if there is one.
fn text(quest: &Quest, text: Text) -> Option<String> {
    quest.text(text).last().cloned()
}

/// The quest with the number `id`.
fn quest(world: &World, id: u32) -> Option<&Quest> {
    let mut quests = world.refdata().quests().iter();
    quests.find(|quest| quest.id == id)
}
