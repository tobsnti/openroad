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
    "You can now register for the Battle Arena [%s-%s].",
);
const OPENS_NOTICE: Row = Row(
    Shown::Notice,
    "UIIT_MGS_ARENA_JOIN_GUIDANCE_DISPLAY_NOTIFY",
    "You can now register for the Battle Arena.",
);
const STAYS_OPEN: Row = Row(
    Shown::Line,
    "UIIT_MGS_ARENA_JOIN_ING2",
    "[%s-%s] Registration for the Battle Arena is running.",
);
const HOW_TO: Row = Row(
    Shown::Line,
    "UIIT_MGS_ARENA_JOIN_GUIDANCE",
    "The Battle Arena NPC in town signs you up.",
);
const SOON: Row = Row(
    Shown::Line,
    "UIIT_MGS_ARENA_START_ALARM",
    "The Battle Arena starts in [%d] minutes.",
);
const WHO_CANNOT: Row = Row(
    Shown::Line,
    "UIIT_MSG_ARENA_GAME_ENTERD_ERORR",
    "You must be in a town to register or enter. A PvP suit, a trade, a transport or a guild war keep you out.",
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
        ArenaUpdate::Fights { .. } => line("UIIT_MGS_ARENA_START", "The Battle Arena is on."),
        ArenaUpdate::Ends { .. } => line("UIIT_MGS_ARENA_END", "The Battle Arena is over."),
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
                    "[%s] You are registered.",
                    *kind,
                ),
                ArenaRegistration::Canceled { kind } => (
                    "UIIT_MGS_ARENA_CANCEL_DISPLAY",
                    "[%s] You are no longer registered.",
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
            "Your level does not fit this match.",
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
            "You need a party to register.",
            vec![],
        ),
        ArenaNotice::NoMaster => (
            "UIIT_MGS_ARENA_CANT_PARTICIPATE_ENTRANCE_CONDITION_GUILD",
            "You need a guild to register.",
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
            "[%s] has the flag. Bring it to your camp within 60 seconds.",
            vec![by.clone()],
        ),
        ArenaNotice::FoeTookFlag => (
            "UIIT_MSG_FLAGWAR_PICKUP_FLAG_OTHERTEAM",
            "The other team has the flag.",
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
                "[%s] [%s] put a flag on the pole.",
                vec![word(team), by.clone()],
            )
        }
        ArenaNotice::FlagIsTaken => (
            "UIIT_MSG_FLAGWAR_PLAYER_FLAG_PICKUP",
            "Someone else is taking the flag.",
            vec![],
        ),
        ArenaNotice::FlagIsPlaced => (
            "UIIT_MGS_ARENA_FLAGWAR_PLAYER_PUTDOWN_FLAG",
            "Someone else is putting up a flag.",
            vec![],
        ),
        ArenaNotice::FlagOutOfReach => (
            "UIIT_MGS_ARENA_FLAGWAR_ERR_CANT_PICKING_FLAG_IN_SAFEZONE",
            "You can't take the flag in the Safe Zone.",
            vec![],
        ),
        ArenaNotice::HasFlag => (
            "UIIT_MGS_ARENA_ERR_FLAG_PICKUP",
            "You carry a flag already.",
            vec![],
        ),
        ArenaNotice::BackToGate => (
            "UIIT_MGS_ARENA_END_GUIDANCE",
            "You go back to the start of the Battle Arena in %d s.",
            vec![BACK_IN.to_owned()],
        ),
        ArenaNotice::BagFull => (
            "UIIT_MSG_ARENA_REWARD_MESSAGE_ERR",
            "Your bag is full, so you get no reward.",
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
