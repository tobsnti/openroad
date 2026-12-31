//! What the server tells of the rounds and of the fight that the player is in, as lines of the
//! system messages [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::barena::{
    ArenaGame, ArenaKind, ArenaNotice, ArenaRegistration, ArenaSide, ArenaUpdate,
};

use super::game_label;
use crate::plugins::error_text::Shown;
use crate::plugins::hud::npc_dialog::arena::kind_label;
use crate::plugins::hud::yes_no::UiText;
use crate::plugins::net::news::{News, NewsTeller, Row};

const OPENS: Row = Row(
    Shown::Line,
    "UIIT_MGS_ARENA_JOIN_GUIDANCE_DISPLAY",
    "Battle Arena [%s-%s] registration has begun.",
);
const OPENS_NOTICE: Row = Row(
    Shown::Notice,
    "UIIT_MGS_ARENA_JOIN_GUIDANCE_DISPLAY_NOTIFY",
    "Battle Arena registration is now open.",
);
const STAYS_OPEN: Row = Row(
    Shown::Line,
    "UIIT_MGS_ARENA_JOIN_ING2",
    "[%s-%s] Battle Arena registration period.",
);
const HOW_TO: Row = Row(
    Shown::Line,
    "UIIT_MGS_ARENA_JOIN_GUIDANCE",
    "To participate in the Battle Arena, please speak with the town's Battle Arena NPC.",
);
const SOON: Row = Row(
    Shown::Line,
    "UIIT_MGS_ARENA_START_ALARM",
    "Battle Arena will begin in [%d] minutes.",
);
const WHO_CANNOT: Row = Row(
    Shown::Line,
    "UIIT_MSG_ARENA_GAME_ENTERD_ERORR",
    "Players cannot register or enter if they are not in town, wear a PVP suit, trade, are on a \
     transport or in a guild war.",
);
/// The seconds from the news that a fight is over to the way back, as the original says them.
const BACK_IN: &str = "10";

pub(super) fn tell(mut updates: MessageReader<ArenaUpdate>, mut teller: NewsTeller) {
    for update in updates.read() {
        for line in news(update, &teller) {
            teller.tell(line);
        }
    }
}

fn news(update: &ArenaUpdate, teller: &NewsTeller) -> Vec<News> {
    let word = |(key, english): UiText| teller.text(key, english).to_owned();
    let line = |key, english| vec![News(Row(Shown::Line, key, english), vec![])];
    let each = |row: Row, kind: ArenaKind, games: u16| {
        let games = ArenaGame::ALL
            .into_iter()
            .filter(move |game| games & game.bit() != 0);
        games.map(move |game| News(row, vec![word(kind_label(kind)), word(game_label(game))]))
    };
    let soon = |minutes: &str| {
        let minutes = News(SOON, vec![minutes.to_owned()]);
        vec![minutes, News(WHO_CANNOT, vec![])]
    };
    match update {
        ArenaUpdate::Opens { kind, games } => each(OPENS, *kind, *games)
            .chain([News(OPENS_NOTICE, vec![]), News(HOW_TO, vec![])])
            .collect(),
        ArenaUpdate::StaysOpen { kind, games } => each(STAYS_OPEN, *kind, *games)
            .chain([News(HOW_TO, vec![])])
            .collect(),
        ArenaUpdate::Shuts { .. } => line(
            "UIIT_MGS_ARENA_JOIN_WINDOW_COMPLETION",
            "Registration period has ended.",
        ),
        ArenaUpdate::InFiveMinutes { .. } => soon("5"),
        ArenaUpdate::InOneMinute { .. } => soon("1"),
        ArenaUpdate::Fights { .. } => line("UIIT_MGS_ARENA_START", "The Battle Arena has started."),
        ArenaUpdate::Ends { .. } => line("UIIT_MGS_ARENA_END", "The Battle Arena has ended."),
        ArenaUpdate::Notice { notice } => noted(notice, word),
        ArenaUpdate::Gathers { .. } | ArenaUpdate::Rewards { .. } => vec![],
    }
}

/// The original has no words for some, and says nothing then.
fn noted(notice: &ArenaNotice, word: impl Fn(UiText) -> String) -> Vec<News> {
    let (key, english, values) = match notice {
        ArenaNotice::Registration { change } => {
            let (key, english, kind) = match change {
                ArenaRegistration::Registered { kind } => (
                    "UIIT_MGS_ARENA_JOIN_WINDOW_COMPLETION_DISPLAY",
                    "[%s] Registration has been completed.",
                    *kind,
                ),
                ArenaRegistration::Canceled { kind } => (
                    "UIIT_MGS_ARENA_CANCEL_DISPLAY",
                    "[%s] Registration has been canceled.",
                    *kind,
                ),
            };
            (key, english, vec![word(kind_label(kind))])
        }
        ArenaNotice::AlreadyRegistered => (
            "UIIT_MGS_ARENA_ALREADY_JOIN_ERR",
            "You have already registered.",
            vec![],
        ),
        ArenaNotice::NotRegistered => (
            "UIIT_MGS_ARENA_UNKNOWN_USER",
            "You are not registered.",
            vec![],
        ),
        ArenaNotice::Shut => (
            "UIIT_MGS_ARENA_CANT_PARTICIPATE_RIGHT_NOW",
            "Registration is currently closed.",
            vec![],
        ),
        ArenaNotice::LevelTooLow => (
            "UIIT_MSG_FLAGWAR_GAME_JOIN_LEVEL_ERORR",
            "You may not participate in the match because you do not meet the required level.",
            vec![],
        ),
        ArenaNotice::TooFew => (
            "UIIT_MSG_FLAGWAR_GAME_CANCEL",
            "Match has been cancelled because too few participants have registered.",
            vec![],
        ),
        ArenaNotice::CannotEnter => (
            "UIIT_MGS_ARENA_ENTRANCE_FAIL",
            "Failed to enter Arena.",
            vec![],
        ),
        ArenaNotice::Busy => (WHO_CANNOT.1, WHO_CANNOT.2, vec![]),
        ArenaNotice::NoLeader => (
            "UIIT_MGS_ARENA_CANT_PARTICIPATE_ENTRANCE_CONDITION_PARTY",
            "Unable to register. You are not in a party.",
            vec![],
        ),
        ArenaNotice::NoMaster => (
            "UIIT_MGS_ARENA_CANT_PARTICIPATE_ENTRANCE_CONDITION_GUILD",
            "Unable to register. You are not in a guild.",
            vec![],
        ),
        ArenaNotice::WrongSuit => (
            "UIIT_MGS_ARENA_CANT_PARTICIPATE_ENTRANCE_CONDITION",
            "Players must wear job suits in Job Matching, and none in any other.",
            vec![],
        ),
        ArenaNotice::Points { points } => (
            "UIIT_MGS_ARENA_SCORE_ACQUISITION",
            "Earn [%d]points.",
            vec![points.to_string()],
        ),
        ArenaNotice::FlagTaken { by } => (
            "UIIT_MSG_FLAGWAR_PICKUP_FLAG_OURTEAM",
            "[%s] has obtained the flag. It needs to be placed in your camp within 60 seconds.",
            vec![by.clone()],
        ),
        ArenaNotice::FoeTookFlag => (
            "UIIT_MSG_FLAGWAR_PICKUP_FLAG_OTHERTEAM",
            "Opponent team has obtained the flag.",
            vec![],
        ),
        ArenaNotice::FlagDropped => (
            "UIIT_MSG_FLAGWAR_FLAG_DROP",
            "Flag has been dropped.",
            vec![],
        ),
        ArenaNotice::FlagPlaced { side, by } => {
            let team = match side {
                ArenaSide::A => ("UIIT_MGS_ARENA_FLAGWAR_RED", "Red Team"),
                ArenaSide::B => ("UIIT_MGS_ARENA_FLAGWAR_BLUE", "Blue Team"),
            };
            (
                "UIIT_MGS_ARENA_FLAGWAR_INSTALLED_DISPLAY",
                "[%s] [%s] placed a flag in flagpole.",
                vec![word(team), by.clone()],
            )
        }
        ArenaNotice::FlagIsTaken => (
            "UIIT_MSG_FLAGWAR_PLAYER_FLAG_PICKUP",
            "Another player is obtaining the flag.",
            vec![],
        ),
        ArenaNotice::FlagIsPlaced => (
            "UIIT_MGS_ARENA_FLAGWAR_PLAYER_PUTDOWN_FLAG",
            "Other player is placing a flag.",
            vec![],
        ),
        ArenaNotice::FlagOutOfReach => (
            "UIIT_MGS_ARENA_FLAGWAR_ERR_CANT_PICKING_FLAG_IN_SAFEZONE",
            "Unable to capture the flag while in the Safe Zone.",
            vec![],
        ),
        ArenaNotice::HasFlag => (
            "UIIT_MGS_ARENA_ERR_FLAG_PICKUP",
            "You already have a flag.",
            vec![],
        ),
        ArenaNotice::BackToGate => (
            "UIIT_MGS_ARENA_END_GUIDANCE",
            "You will now be moved to the starting point of the Battle Arena in %d sec(s).",
            vec![BACK_IN.to_owned()],
        ),
        ArenaNotice::BagFull => (
            "UIIT_MSG_ARENA_REWARD_MESSAGE_ERR",
            "Inventory is full. Unable to acquire reward.",
            vec![],
        ),
        ArenaNotice::Refused
        | ArenaNotice::PartyTooSmall
        | ArenaNotice::GuildTooSmall
        | ArenaNotice::AtFlagpole
        | ArenaNotice::Score { .. }
        | ArenaNotice::FlagScore { .. }
        | ArenaNotice::Clock { .. } => return vec![],
    };
    vec![News(Row(Shown::Line, key, english), values)]
}
