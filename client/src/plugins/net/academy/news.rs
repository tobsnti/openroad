//! What the player reads of its academy [F OpenVSRO, e404152d5].

use packets::agent::academy::{ACADEMY_GUARDIAN, ACADEMY_LEADER};

use crate::plugins::error_text::Shown;
use crate::plugins::net::news::Row;

pub const FOUNDED: Row = Row(
    Shown::Line,
    "UIIT_MSG_TC_OPEN_SUCCESS",
    "An Academy has been established.",
);
pub const DISBANDED: Row = Row(
    Shown::Notice,
    "UIIT_STT_TC_DISSOLUTION_SUCCESS",
    "Academy has been disbanded.",
);
/// The player came into an academy.
pub const ENTERED: Row = Row(
    Shown::Notice,
    "UIIT_STT_TC_JOIN_ANNOUNCE",
    "Joined Academy.",
);
pub const JOINED: Row = Row(
    Shown::Line,
    "UIIT_MSG_TC_MACHING_JOINING_MEMBER",
    "[%s] has been added to the Academy.",
);
pub const LEFT: Row = Row(
    Shown::Notice,
    "UIIT_STT_TC_OUT_TRAININGCAMP_ANNOUNCE",
    "You have left the Academy.",
);
pub const OTHER_LEFT: Row = Row(
    Shown::Line,
    "UIIT_STT_TC_OUT_TRAININGCAMP_OTHER_USER",
    "[%s] has left the Academy.",
);
pub const EXPELLED: Row = Row(
    Shown::Notice,
    "UIIT_MSG_TC_EXPULSION_RESULT_ANNOUNCE",
    "You have been banned from the Academy.",
);
pub const OTHER_EXPELLED: Row = Row(
    Shown::Line,
    "UIIT_MSG_TC_EXPULSION_RESULT",
    "[%s] has been banned from the Academy.",
);
pub const GRADUATED: Row = Row(
    Shown::Notice,
    "UIIT_STT_TC_GRADUATION_CONGRATULATIONS",
    "Congratulations for graduating.",
);
pub const OTHER_GRADUATED: Row = Row(
    Shown::Line,
    "UIIT_STT_TC_GRADUATION_ANNOUNCE",
    "[%s] has graduated.",
);
/// The savings of the player do not grow any more.
pub const SAVINGS_OVER: Row = Row(
    Shown::Line,
    "UIIT_CTL_TC_SAVE_BUFF_TIME_OVER",
    "Cumulate time of cumulated buff has expired. Experience points will not be cumulated.",
);
/// The one of this name gave the player points.
pub const GIFT: Row = Row(
    Shown::Line,
    "UIIT_MSG_TC_RECIEVE_BUFF",
    "Received accumulated buff from [%s].",
);
/// The player could not share its savings.
pub const LEADER_AWAY: Row = Row(
    Shown::Line,
    "UIIT_MSG_TC_PASS_ERROR",
    "Transfer can only proceed when Guardian is online.",
);
/// What the member is, and its name.
pub const ONLINE: Row = Row(
    Shown::Line,
    "UIIT_MSG_TC_CONNECT2",
    "%s [%s] has logged on to the game.",
);
pub const OFFLINE: Row = Row(
    Shown::Line,
    "UIIT_MSG_TC_DISCONNECT2",
    "%s [%s] has logged out of the game.",
);
/// The title of the notice, for the player that logs in.
pub const NOTICE_TITLE: Row = Row(
    Shown::Line,
    "UIIT_STT_TC_COMMON_KNOW",
    "Academy Notice “%s”",
);
pub const NEW_NOTICE: Row = Row(
    Shown::Notice,
    "UIIT_MSG_TC_COMMON_KNOW_REMIND_UPDATE",
    "The Academy notice has been updated.",
);
/// The player asked the one of this name in.
pub const ASKED: Row = Row(
    Shown::Line,
    "UIIT_STT_TC_PROPOSAL_PENDING",
    "Request for Academy registration to [%s] is in process.",
);

/// What a member of this role is called where it logs on and off: the key, and the English text.
pub fn title(role: u8) -> (&'static str, &'static str) {
    match role {
        ACADEMY_LEADER => ("UIIT_STT_TC_GUARDIAN", "Guardian"),
        ACADEMY_GUARDIAN => ("UIIT_STT_TC_ASSISTANT_GUARDIAN", "Asst. guardian"),
        _ => ("UIIT_STT_TC_STUDENT", "Novice apprentice"),
    }
}
