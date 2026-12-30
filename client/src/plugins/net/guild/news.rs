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
/// The player made another member the master.
pub const HANDED_OVER: Row = Row(
    Shown::Alarm,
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

/// The own guild and the other.
pub const WAR_BEGAN: Row = Row(
    Shown::Notice,
    "UIIT_MSG_GUILDWAR_GOTOWAR",
    "The war between [%s]guild and [%s]guild has now started.",
);
pub const WAR_CLOSES: Row = Row(
    Shown::Alarm,
    "UIIT_CTL_GUILDWAR_ENDCOUNT",
    "The war between [%s]guild and [%s]guild is to close in a minute.",
);
pub const WAR_SECONDS: Row = Row(
    Shown::Notice,
    "UIIT_MSG_GUILDWAR_END_COUNTDOWN",
    "Until the end of war (%d seconds left)",
);
pub const WAR_WON: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_GUILDWAR_WINERGUILD",
    "Won the war against [%s]guild",
);
pub const WAR_LOST: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_GUILDWAR_LOSEGUILD",
    "Lost the war against [%s]guild",
);
/// Who killed, and twice who was killed.
pub const WAR_KILL: Row = Row(
    Shown::Notice,
    "UIIT_MSG_GUILDWAR_KILLNEWS",
    "[%s]killed [%s]or [%s]'s belonging.",
);
/// The two lines of the box for a master that has not the gold it wants to lay down.
pub const NO_STAKE: [(&str, &str); 2] = [
    (
        "UIIT_MSG_GUILDWAR_SUGGESTIONS_01",
        "If the leader of guild doesn't have guild war points to spend,",
    ),
    (
        "UIIT_MSG_GUILDWAR_SUGGESTIONS_02",
        "You can't accept the war proposal.",
    ),
];
pub const NO_PRIZE: Row = Row(
    Shown::Alarm,
    "UIIT_CTL_GUILDWAR_NOTCOMPENSATION",
    "No refundable rewards.",
);
/// A member, and the nickname it has from now on.
pub const NICKNAMED: Row = Row(
    Shown::Confirmation,
    "UIIT_MSG_GUILD_NAME_GRANT_RESULT",
    "You have designated [%s]as [%s].",
);
/// A post in the war for a fortress, and the member that has it from now on. The original puts the
/// member first, which the English text does not mean.
pub const POST_GIVEN: Row = Row(
    Shown::Confirmation,
    "UIIT_MSG_FORT_POSITION_GRANT_COMPLETE",
    "[%s] position is provided to [%s].",
);
pub const POST_TAKEN: Row = Row(
    Shown::Confirmation,
    "UIIT_MSG_FORT_POSITION_REMOVE_COMPLETE",
    "Position of [%s] is removed.",
);
/// Who comes into the game while the guild elects a master.
pub const ELECTION_RUNS: Row = Row(
    Shown::Alarm,
    "UIIT_CTL_MASTERRELEASE_NOTICE",
    "Vote for a leader is in progress.",
);
/// To who started it.
pub const ELECTION_BEGAN: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_MRELEASE_VOTING",
    "The voting for the leader has just started.",
);
pub const NOT_VOTE_TIME: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_MRELEASEERR_NOTVOTETIME",
    "Elections cannot be called during this period.",
);
/// The guild, and its new master.
pub const ELECTED: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_MRELEASE_BEELETED",
    "[%s] Guild's new Guildmaster is now [%s]",
);
pub const NOBODY_ELECTED: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_MRELEASE_BROKEN",
    "The election of the leader has been cancelled due to inability to satisfy requirements.",
);
