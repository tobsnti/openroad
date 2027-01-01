//! What the player reads of its guild [F OpenVSRO, e404152d5].

use crate::plugins::error_text::Shown;
use crate::plugins::net::news::Row;

pub const FOUNDED: Row = Row(
    Shown::Both,
    "UIIT_MSG_GUILD_CREATE_RESULT",
    "The guild [%s] is founded.",
);
pub const NOT_YET: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_SECESSION_PENALTY",
    "You left a guild. You can join one again in [%d] days [%d] hours [%d] minutes.",
);
pub const DISBANDED: Row = Row(
    Shown::Both,
    "UIIT_MSG_GUILD_BREAK_RESULT",
    "The guild [%s] is no more.",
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
    "The guild has banned [%s]",
);
pub const JOINED: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_JOIN_RESULT",
    "[%s] is now in your guild.",
);
pub const ONLINE: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_CONNECT",
    "[%s] of your guild is online.",
);
pub const OFFLINE: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_DISCONNECT",
    "[%s] of your guild is offline.",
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
    "The guild has a new notice.",
);
pub const NEW_LEVEL: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_LEVEL_UP_RESULT",
    "The guild is now level %d.",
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
    "The guild has a new master.",
);

/// The guild of this name came into the union.
pub const ALLIED: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_ALLY_JOIN_RESULT",
    "The guild [%s] is now your ally.",
);
pub const UNION_LEFT: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_ALLY_EXIT_RESULT",
    "The guild [%s] is out of the alliance.",
);
pub const UNION_EXPELLED: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_RESPECT_ALLY_EXPEL_RESULT",
    "The alliance has banned the guild [%s].",
);
pub const DISSOLVED: Row = Row(
    Shown::Line,
    "UIIT_MSG_QUESTION_GUILD_RESPECT_ALLY_BREAKUP",
    "The alliance is over.",
);

/// The own guild and the other.
pub const WAR_BEGAN: Row = Row(
    Shown::Notice,
    "UIIT_MSG_GUILDWAR_GOTOWAR",
    "The guilds [%s] and [%s] are now at war.",
);
pub const WAR_CLOSES: Row = Row(
    Shown::Alarm,
    "UIIT_CTL_GUILDWAR_ENDCOUNT",
    "The war of the guilds [%s] and [%s] ends in a minute.",
);
pub const WAR_SECONDS: Row = Row(
    Shown::Notice,
    "UIIT_MSG_GUILDWAR_END_COUNTDOWN",
    "The war is nearly over (%d seconds left)",
);
pub const WAR_WON: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_GUILDWAR_WINERGUILD",
    "You won the war with the guild [%s]",
);
pub const WAR_LOST: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_GUILDWAR_LOSEGUILD",
    "You lost the war with the guild [%s]",
);
/// Who killed, and twice who was killed.
pub const WAR_KILL: Row = Row(
    Shown::Notice,
    "UIIT_MSG_GUILDWAR_KILLNEWS",
    "[%s] struck down [%s] or what belongs to [%s].",
);
/// The two lines of the box for a master that has not the gold it wants to lay down.
pub const NO_STAKE: [(&str, &str); 2] = [
    (
        "UIIT_MSG_GUILDWAR_SUGGESTIONS_01",
        "If the guild master has no guild war points to spend,",
    ),
    (
        "UIIT_MSG_GUILDWAR_SUGGESTIONS_02",
        "the guild can't accept a war.",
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
    "You gave [%s] the title [%s].",
);
/// A post in the war for a fortress, and the member that has it from now on. The original puts the
/// member first, which the English text does not mean.
pub const POST_GIVEN: Row = Row(
    Shown::Confirmation,
    "UIIT_MSG_FORT_POSITION_GRANT_COMPLETE",
    "The position [%s] goes to [%s].",
);
pub const POST_TAKEN: Row = Row(
    Shown::Confirmation,
    "UIIT_MSG_FORT_POSITION_REMOVE_COMPLETE",
    "[%s] has lost the position.",
);
/// Who comes into the game while the guild elects a master.
pub const ELECTION_RUNS: Row = Row(
    Shown::Alarm,
    "UIIT_CTL_MASTERRELEASE_NOTICE",
    "The vote for a master is running.",
);
/// To who started it.
pub const ELECTION_BEGAN: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_MRELEASE_VOTING",
    "The vote for a master starts now.",
);
pub const NOT_VOTE_TIME: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_MRELEASEERR_NOTVOTETIME",
    "You can't call a vote at this time.",
);
/// The guild, and its new master.
pub const ELECTED: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_MRELEASE_BEELETED",
    "[%s] The new guild master is [%s]",
);
pub const NOBODY_ELECTED: Row = Row(
    Shown::Alarm,
    "UIIT_MSG_MRELEASE_BROKEN",
    "The vote for a master failed, its conditions were not met.",
);
