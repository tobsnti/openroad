//! Academies ("Training Camps"): a character of level 60 founds one at a keeper of a
//! warehouse (0x7470), ends it (0x7471), asks up to two guardians and five
//! apprentices in (0x7472), throws one out (0x7473) and writes a notice (0x7477). A
//! member may leave (0x7474), or graduate (0x7475), which the leader may have it do as well
//! (0x7476). All talk to each other and see each other on the map.
//!
//! Idea: as with the guilds, an academy is the list of its members, each named by the
//! character's id in the store, so that it keeps one that teleports or logs out
//! ([`roster`], [`presence`]). Who ends one, expels an apprentice or leaves has to
//! wait before it does so again ([`penalty`]). Both outlive the server ([`tables`]).
//!
//! An apprentice puts by points as it hunts, and shares them with its leader (0x7483), which
//! gives both more EXP ([`savings`]).
//!
//! What its graduates think of an academy gives it an [`honor`] rank every night, and the best
//! are listed at a keeper of a warehouse (0x7478). Who trained them well gets honor points, which
//! pay for weapons at the keeper's store ([`spend`]).
//!
//! An academy that has room says so on a [`board`] (0x747A to 0x747D), and who reads it
//! applies there (0x747E, [`apply`]).
//!
//! The rules, their order and their codes are the original's
//! [F OpenVSRO, e404152d5: CGObjPC::OnCampCreateReq to OnCampReqB477].

mod apply;
mod board;
mod codes;
mod found;
mod graduate;
mod honor;
mod invite;
mod leave;
mod notice;
mod penalty;
mod presence;
mod roster;
mod savings;
mod spend;
mod tables;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    roster::register(r);
    presence::register(r);
    savings::register(r);
    penalty::register(r);
    found::register(r);
    invite::register(r);
    leave::register(r);
    graduate::register(r);
    honor::register(r);
    spend::register(r);
    notice::register(r);
    board::register(r);
    apply::register(r);
}
