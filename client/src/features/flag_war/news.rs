//! What the player is told of Capture the Flag: each a line of the system messages and a notice over
//! the world [F OpenVSRO, e404152d5].

use packets::agent::barena::ArenaSide;
use packets::agent::flagwar::{FlagWarNotice, FlagWarOffer, FlagWarUpdate};

use crate::plugins::error_text::Shown;
use crate::plugins::net::news::{News, Row};

const JOINED: Row = both(
    "UIIT_MSG_FLAGWAR_GAME_JOIN_SUCCES",
    "You are signed up for the match.",
);
const WITHDRAWN: Row = both(
    "UIIT_MSG_FLAGWAR_GAME_JOIN_CANCEL",
    "You are no longer signed up for the match.",
);
const WHO_CANNOT: Row = Row(
    Shown::Line,
    "UIIT_MSG_FLAGWAR_GAME_ENTERD_ERORR",
    "You must be alive and in a town to enter the Forgotten World. Job mode, Free PvP, a moving quest, an exchange, a guild war or a trade keep you out.",
);

const fn both(key: &'static str, english: &'static str) -> Row {
    Row(Shown::Both, key, english)
}

/// Who is told, as far as the words depend on that.
pub(super) struct Hearer {
    /// What it asked for last.
    pub asked: Option<FlagWarOffer>,
    pub side: Option<ArenaSide>,
    /// The game world it is in.
    pub world: Option<u16>,
}

impl Hearer {
    /// The original has no words for some, and says nothing then.
    pub fn news(&self, update: &FlagWarUpdate) -> Option<News> {
        let (key, english) = match update {
            FlagWarUpdate::Opens => (
                "UIIT_MSG_FLAGWAR_STANDBY_10",
                "Capture the Flag starts in 10 minutes. Sign up with So-Ok, the event NPC in each town.",
            ),
            FlagWarUpdate::InFiveMinutes => (
                "UIIT_MSG_FLAGWAR_STANDBY_5",
                "Capture the Flag starts in 5 minutes. Sign up with So-Ok, the event NPC in each town.",
            ),
            FlagWarUpdate::InOneMinute => (
                "UIIT_MSG_FLAGWAR_STANDBY_1",
                "Capture the Flag starts in 1 minute. Sign up with So-Ok, the event NPC in each town.",
            ),
            FlagWarUpdate::Gathers => ("UIIT_MSG_FLAGWAR_GAME_START", "The match has started."),
            FlagWarUpdate::Fights { world } if self.world == Some(*world) => (
                "UIIT_MSG_FLAGWAR_GAME_START_MISSION",
                "The match is on. Kill the monsters to get the key.",
            ),
            FlagWarUpdate::Over => ("UIIT_MSG_FLAGWAR_GAME_END", "The match has ended."),
            FlagWarUpdate::Notice { notice } => return self.noted(notice),
            FlagWarUpdate::Fights { .. }
            | FlagWarUpdate::Shuts
            | FlagWarUpdate::Ends
            | FlagWarUpdate::AtFlagpole { .. } => return None,
        };
        Some(News(both(key, english), vec![]))
    }

    fn noted(&self, notice: &FlagWarNotice) -> Option<News> {
        let is_own = |side: &ArenaSide| self.side == Some(*side);
        let mut names = vec![];
        let (key, english) = match notice {
            FlagWarNotice::Done => {
                let withdrew = self.asked == Some(FlagWarOffer::Withdraw);
                let row = if withdrew { WITHDRAWN } else { JOINED };
                return Some(News(row, names));
            }
            FlagWarNotice::CannotCome | FlagWarNotice::CannotRegister => {
                return Some(News(WHO_CANNOT, names));
            }
            FlagWarNotice::Shut => (
                "UIIT_MSG_FLAGWAR_GAME_START_NOT_ENTER",
                "You can't sign up right now.",
            ),
            FlagWarNotice::LevelTooLow => (
                "UIIT_MSG_FLAGWAR_GAME_JOIN_LEVEL_ERORR",
                "Your level does not fit this match. (It needs level 20 or more.)",
            ),
            FlagWarNotice::TooFew => (
                "UIIT_MSG_FLAGWAR_GAME_CANCEL",
                "There are too few players, so the match is off.",
            ),
            FlagWarNotice::GateShut => (
                "UIIT_MSG_FLAGWAR_FLAGZONE_CANNOT_ENTER",
                "The door is still closed.",
            ),
            FlagWarNotice::FlagTaken { by } => {
                names.push(by.clone());
                (
                    "UIIT_MSG_FLAGWAR_PICKUP_FLAG_OURTEAM",
                    "[%s] has the flag. Bring it to the pole in your camp within 60 seconds.",
                )
            }
            FlagWarNotice::FoeTookFlag => (
                "UIIT_MSG_FLAGWAR_PICKUP_FLAG_OTHERTEAM",
                "The other team has the flag. Kill the player who carries it, or take the flag from the pole in their camp.",
            ),
            FlagWarNotice::KeyFound { side, by, .. } if is_own(side) => {
                names.push(by.clone());
                (
                    "UIIT_MSG_FLAGWAR_PICKUP_MASTERKEY",
                    "[%s] has the key and the door is open. Go and get the flag.",
                )
            }
            FlagWarNotice::FlagDropped => {
                ("UIIT_MSG_FLAGWAR_FLAG_DROP", "Flag has been dropped.")
            }
            FlagWarNotice::FlagPlaced { side, by } if is_own(side) => {
                names.push(by.clone());
                (
                    "UIIT_MSG_FLAGWAR_FLAG_MISSION_CLEAR",
                    "[%s] put the flag on the pole.",
                )
            }
            FlagWarNotice::FlagPlaced { .. } => (
                "UIIT_MSG_FLAGWAR_FLAG_MISSION_FAIL",
                "The other team put the flag on its pole. Get it back from their camp.",
            ),
            FlagWarNotice::Won => (
                "UIIT_MSG_FLAGWAR_GAME_WIN",
                "Your team won. The reward is in your bag. You go back to town in 1 minute.",
            ),
            FlagWarNotice::Lost => ("UIIT_MSG_FLAGWAR_GAME_LOSE", "Your team lost."),
            FlagWarNotice::Drawn => (
                "UIIT_MSG_FLAGWAR_GAME_DRAW",
                "The match is a draw.",
            ),
            FlagWarNotice::FlagIsTaken | FlagWarNotice::FlagIsPlaced => (
                "UIIT_MSG_FLAGWAR_PLAYER_FLAG_PICKUP",
                "Someone else is taking the flag.",
            ),
            FlagWarNotice::KeyFound { .. }
            | FlagWarNotice::BackToCamp
            | FlagWarNotice::Clock { .. }
            | FlagWarNotice::FlagOutOfReach => return None,
        };
        Some(News(both(key, english), names))
    }
}
