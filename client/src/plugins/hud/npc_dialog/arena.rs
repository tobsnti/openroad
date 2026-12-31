//! The lines of the manager of the Battle Arena: to register for the round that is open, or to take
//! that back.
//!
//! Idea: the answer to its selection (0xB045) says what there is ([`ArenaOffer`]). The line of a
//! round leads to a page with its rules, and from there to the windows of `features::arena`,
//! which ask the server [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::barena::{ArenaKind, ArenaOffer};

/// What the manager that was selected last offers. `None` after another NPC.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct ArenaManager(pub Option<ArenaOffer>);

/// A round that players can register for, and its games as [`ArenaOffer`] has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArenaRound {
    pub kind: ArenaKind,
    pub games: u16,
}

/// "Let the player choose what to register for": consumed by `features::arena`.
#[derive(Message, Debug, PartialEq)]
pub struct ChooseArena(pub ArenaRound);

/// What a line of the manager does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArenaLine {
    /// Tells the rules of the round.
    Explain(ArenaRound),
    Register(ArenaRound),
    Cancel,
}

impl ArenaLine {
    /// The one that the talk begins with.
    pub fn of(ArenaManager(offer): &ArenaManager) -> Option<Self> {
        match (*offer)? {
            ArenaOffer::None => None,
            ArenaOffer::Registered => Some(Self::Cancel),
            ArenaOffer::Open { kind, games } => Some(Self::Explain(ArenaRound { kind, games })),
        }
    }

    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Explain(round) => kind_label(round.kind),
            Self::Register(_) => ("UIIT_STT_ARENA_NPC_JOIN", "Arena Registration"),
            Self::Cancel => ("UIIT_STT_ARENA_NPC_CANCEL", "Cancel Registration"),
        }
    }
}

pub fn kind_label(kind: ArenaKind) -> (&'static str, &'static str) {
    match kind {
        ArenaKind::Random => ("UIIT_STT_ARENA_RANDOMMATCH", "Random matching Arena"),
        ArenaKind::Party => ("UIIT_STT_ARENA_PARTY", "Party collision Arena"),
        ArenaKind::Guild => ("UIIT_STT_ARENA_GUILD", "Guild collision Arena"),
        ArenaKind::Job => ("UIIT_STT_ARENA_JOB", "Job collision Arena"),
    }
}

/// The key of what the manager says of the rounds of `kind`.
pub fn rules(kind: ArenaKind) -> &'static str {
    match kind {
        ArenaKind::Random => "SN_NPC_BATTLE_ARENA_MANAGER_RANDOMMATCH_BS",
        ArenaKind::Party => "SN_NPC_BATTLE_ARENA_MANAGER_PARTY_BS",
        ArenaKind::Guild => "SN_NPC_BATTLE_ARENA_MANAGER_GUILD_BS",
        ArenaKind::Job => "SN_NPC_BATTLE_ARENA_MANAGER_JOB_BS",
    }
}
