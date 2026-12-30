//! The line of an NPC for Capture the Flag: to register for it, or to take that back.
//!
//! Idea: the answer to its selection (0xB045) says which of the two it has. What the line does is
//! up to `features::flag_war` [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::flagwar::FlagWarOffer;

/// What the NPC that was selected last has of it.
#[derive(Resource, Default, PartialEq)]
pub struct FlagWarHost(pub Option<FlagWarOffer>);

/// "The player wants this": consumed by `features::flag_war`.
#[derive(Message, Debug, PartialEq)]
pub struct ChooseFlagWar(pub FlagWarOffer);

pub fn label(offer: FlagWarOffer) -> (&'static str, &'static str) {
    match offer {
        FlagWarOffer::Register => (
            "UIIT_MSG_FLAGWAR_GAME_JOIN_REQ",
            "Capture the Flag Match Registration",
        ),
        FlagWarOffer::Withdraw => (
            "UIIT_MSG_FLAGWAR_GAME_JOIN_REQ_CANCEL",
            "Cancel \"Capture the Flag\" Match Registration",
        ),
    }
}
