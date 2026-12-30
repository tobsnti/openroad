//! Guilds: found one at the NPC for guilds (0x70F0) and disband it there
//! (0x70F1), ask others in (0x70F3), leave (0x70F2) or throw one out (0x70F4),
//! set what a member may do (0x7104), give one a nickname (0x7256), hand the
//! guild over (0x7103) or elect another master ([`election`]), write a notice
//! (0x70F9), give it points (0x7258), raise its level (0x70FA), look up what the
//! points went for (0x7501), share a storage ([`storage`]), talk to the members,
//! write them all one letter ([`letters`]), call them to the master ([`recall`]),
//! bring guilds together in a union ([`union`]), give both a crest ([`crest`]) and fight
//! others ([`war`]). What the scrolls of its mercenaries ask of it, it answers ([`soldiers`]).
//!
//! Idea: a guild is the list of its members, and each is kept as the record the
//! wire has of it (0x3101) ([`roster`]). It names a member by the character's
//! id in the store, so it keeps one that teleports or logs out ([`presence`]).
//! Who goes for good waits for three days before the next guild ([`penalty`]).
//! The guilds and the penalties outlive the server ([`tables`]).

pub(crate) mod api;
mod codes;
mod crest;
mod election;
mod found;
mod history;
mod invite;
mod leave;
mod letters;
mod level;
mod master;
mod nickname;
mod notice;
mod penalty;
mod points;
mod presence;
mod recall;
mod roster;
pub(crate) mod soldiers;
mod storage;
mod tables;
#[cfg(test)]
mod tests;
mod union;
mod war;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    roster::register(r);
    presence::register(r);
    penalty::register(r);
    found::register(r);
    invite::register(r);
    leave::register(r);
    master::register(r);
    election::register(r);
    nickname::register(r);
    notice::register(r);
    letters::register(r);
    points::register(r);
    level::register(r);
    history::register(r);
    recall::register(r);
    soldiers::register(r);
    crest::register(r);
    storage::register(r);
    union::register(r);
    war::register(r);
}
