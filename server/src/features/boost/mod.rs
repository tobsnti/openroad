//! Items that raise what a kill gives for a time: the scrolls of experience
//! (TypeIDs 3/3/13/14) and the items they list (3/3/3/10), which events hand out on
//! their own too.
//!
//! Idea: what such an item gives is a parameter of the character that runs for a
//! time. The item behind it says which: `Param1` is the seconds, `Param2` the code
//! of the parameter and `Param3` the percent it adds [V PK2]. A scroll only lists
//! such items in its `Desc2`, so one scroll raises the EXP and the SP-EXP at once.
//! An effect runs until a second in Unix time, noted when it starts, so it runs on
//! while its character is away, and a death does not end it
//! [F OpenVSRO, e404152d5: `CGItemExpendable::UseDataStreams`]. What it adds is
//! told to whoever reckons with a value ([`Boosts`]), so nothing is taken back when
//! it ends. The client is told when it starts (0x325F), again for the rest when its
//! character comes into the game, and when it ends (0x3261).
//!
//! The other streams of a scroll are not here: limits of use, quests, skills and
//! buff items, which the premium time and the second berserk have, and `thp`, the
//! time of the berserk. A scroll with one is not used.
//!
//! [`Boosts`]: crate::boosts::Boosts

mod item;
mod running;
mod tables;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    item::register(r);
    running::register(r);
}
