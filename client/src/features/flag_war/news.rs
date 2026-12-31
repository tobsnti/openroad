//! What the player is told of Capture the Flag: each a line of the system messages and a notice over
//! the world [F OpenVSRO, e404152d5].

use packets::agent::barena::ArenaSide;
use packets::agent::flagwar::{FlagWarNotice, FlagWarOffer, FlagWarUpdate};

use crate::plugins::error_text::Shown;
use crate::plugins::net::news::{News, Row};

const JOINED: Row = both(
    "UIIT_MSG_FLAGWAR_GAME_JOIN_SUCCES",
    "Match registration has been accepted.",
);
const WITHDRAWN: Row = both(
    "UIIT_MSG_FLAGWAR_GAME_JOIN_CANCEL",
    "Match registration has been cancelled.",
);
const WHO_CANNOT: Row = Row(
    Shown::Line,
    "UIIT_MSG_FLAGWAR_GAME_ENTERD_ERORR",
    "You cannot enter, or request to enter, the Forgotten world while outside of a town, in the \
     Job mode, in the Free PvP mode, while dead, on a moving quest, carrying out an exchange, \
     engaged in a guild war, or while trading.",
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
                "Capture the Flag will start in 10 minutes. Those who would like to participate \
                 in it, please register at Event So-Ok located in each town.",
            ),
            FlagWarUpdate::InFiveMinutes => (
                "UIIT_MSG_FLAGWAR_STANDBY_5",
                "Capture the Flag will start in 5 minutes. Those who would like to participate \
                 in it, please register at Event So-Ok located in each town.",
            ),
            FlagWarUpdate::InOneMinute => (
                "UIIT_MSG_FLAGWAR_STANDBY_1",
                "Capture the Flag will start in 1 minute. Those who would like to participate in \
                 it, please register at Event So-Ok located in each town.",
            ),
            FlagWarUpdate::Gathers => ("UIIT_MSG_FLAGWAR_GAME_START", "The match has started."),
            FlagWarUpdate::Fights { world } if self.world == Some(*world) => (
                "UIIT_MSG_FLAGWAR_GAME_START_MISSION",
                "The match has started. Defeat the monsters and obtain the key.",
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
                "You may not register at this time.",
            ),
            FlagWarNotice::LevelTooLow => (
                "UIIT_MSG_FLAGWAR_GAME_JOIN_LEVEL_ERORR",
                "You may not participate in the match because you do not meet the required level. \
                 (Can be participated from level 20 or above)",
            ),
            FlagWarNotice::TooFew => (
                "UIIT_MSG_FLAGWAR_GAME_CANCEL",
                "Match has been cancelled because the required number of participants has not been \
                 met.",
            ),
            FlagWarNotice::GateShut => (
                "UIIT_MSG_FLAGWAR_FLAGZONE_CANNOT_ENTER",
                "You cannot enter because the door has not opened.",
            ),
            FlagWarNotice::FlagTaken { by } => {
                names.push(by.clone());
                (
                    "UIIT_MSG_FLAGWAR_PICKUP_FLAG_OURTEAM",
                    "[%s] has obtained the flag. The flag needs to be attached to the flagpole in \
                     your camp within 60 seconds.",
                )
            }
            FlagWarNotice::FoeTookFlag => (
                "UIIT_MSG_FLAGWAR_PICKUP_FLAG_OTHERTEAM",
                "Opponent team has obtained the flag. You must either kill the player with the \
                 flag or obtain the flag from opponent camp's flagpole.",
            ),
            FlagWarNotice::KeyFound { side, by, .. } if is_own(side) => {
                names.push(by.clone());
                (
                    "UIIT_MSG_FLAGWAR_PICKUP_MASTERKEY",
                    "[%s] has obtained the key and the door has opened. Please obtain the flag.",
                )
            }
            FlagWarNotice::FlagDropped => {
                ("UIIT_MSG_FLAGWAR_FLAG_DROP", "Flag has been dropped.")
            }
            FlagWarNotice::FlagPlaced { side, by } if is_own(side) => {
                names.push(by.clone());
                (
                    "UIIT_MSG_FLAGWAR_FLAG_MISSION_CLEAR",
                    "[%s] has attached the flag to the flagpole.",
                )
            }
            FlagWarNotice::FlagPlaced { .. } => (
                "UIIT_MSG_FLAGWAR_FLAG_MISSION_FAIL",
                "Opponent team has attached the flag to the flagpole. You need to bring back the \
                 flag from the opponent camp.",
            ),
            FlagWarNotice::Won => (
                "UIIT_MSG_FLAGWAR_GAME_WIN",
                "You have won the match. Reward has been given in your inventory. You will return \
                 to town in 1 minute.",
            ),
            FlagWarNotice::Lost => ("UIIT_MSG_FLAGWAR_GAME_LOSE", "You have lost the match."),
            FlagWarNotice::Drawn => (
                "UIIT_MSG_FLAGWAR_GAME_DRAW",
                "The match has ended in a draw.",
            ),
            FlagWarNotice::FlagIsTaken | FlagWarNotice::FlagIsPlaced => (
                "UIIT_MSG_FLAGWAR_PLAYER_FLAG_PICKUP",
                "Another player is obtaining the flag.",
            ),
            FlagWarNotice::KeyFound { .. }
            | FlagWarNotice::BackToCamp
            | FlagWarNotice::Clock { .. }
            | FlagWarNotice::FlagOutOfReach => return None,
        };
        Some(News(both(key, english), names))
    }
}
