//! What the player reads of its guild [F OpenVSRO, e404152d5].

use crate::plugins::error_text::Shown;
use crate::plugins::net::news::Row;

pub const FOUNDED: Row = Row(
    Shown::Both,
    "UIIT_MSG_GUILD_CREATE_RESULT",
    "[%s]guild has been created.",
);
pub const NOT_YET: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_SECESSION_PENALTY",
    "Due to guild leave penalty, guild can be set after [%d]day [%d]hour [%d]minute later.",
);
pub const DISBANDED: Row = Row(
    Shown::Both,
    "UIIT_MSG_GUILD_BREAK_RESULT",
    "[%s]guild has been disbanded.",
);
/// The player left the guild of this name.
pub const LEFT: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_EXIT_RESULT",
    "Have left [%s]guild.",
);
pub const EXPELLED: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_EXPULSION_RESULT",
    "[%s]has been banned from the guild",
);
pub const JOINED: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_JOIN_RESULT",
    "[%s]has joined your guild.",
);
pub const ONLINE: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_CONNECT",
    "Guild member [%s]has logged on.",
);
pub const OFFLINE: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_DISCONNECT",
    "Guild member [%s]has logged off.",
);
/// The title of the notice, for the player that logs in.
pub const NOTICE_TITLE: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_CONNECT_NOTICE",
    "Guild post \"%s\"",
);
pub const NEW_NOTICE: Row = Row(
    Shown::Notice,
    "UIIT_MSG_GUILD_COMMON_KNOW_REMIND_UPDATE",
    "Guild notice has been refreshed.",
);
pub const NEW_LEVEL: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_LEVEL_UP_RESULT",
    "Guild level has been increased to %d.",
);
/// The player gave its guild this many points.
pub const GIVEN: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_GP_SUBSCRIPION_RESULT",
    "Contributed [%d]GP.",
);
/// The player made another member the master. The original has a window of its
/// own for it.
pub const HANDED_OVER: Row = Row(
    Shown::Both,
    "UIIT_MSG_MLEAVE_SUCCESS",
    "Leadership has been successfully transferred.",
);

/// The guild of this name came into the union.
pub const ALLIED: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_ALLY_JOIN_RESULT",
    "An alliance with [%s]guild has been formed.",
);
pub const UNION_LEFT: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_ALLY_EXIT_RESULT",
    "[%s]guild has left the alliance.",
);
pub const UNION_EXPELLED: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_RESPECT_ALLY_EXPEL_RESULT",
    "[%s]guild has been banned from the guild alliance.",
);
pub const DISSOLVED: Row = Row(
    Shown::Line,
    "UIIT_MSG_QUESTION_GUILD_RESPECT_ALLY_BREAKUP",
    "Guild alliance has been broken.",
);
