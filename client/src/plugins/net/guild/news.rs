//! What the player reads of its guild, where the original tells it: as a line,
//! as a notice over the world, or as both [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::plugins::error_text::Shown;
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::textdata::Tables;

/// A row of the player's `textuisystem.txt`: where it is shown, its key, and
/// the English text for where no textdata is loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row(Shown, &'static str, &'static str);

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

/// A row, and what stands in it.
#[derive(Debug, PartialEq, Eq)]
pub struct News(pub Row, pub Vec<String>);

/// Tells the player what happened in the guild. A client without a window has
/// nowhere to, and logs it.
#[derive(SystemParam)]
pub struct GuildNews<'w> {
    log: Option<ResMut<'w, SystemMessageLog>>,
    toasts: Option<MessageWriter<'w, ShowToast>>,
    tables: Option<Res<'w, Tables>>,
}

impl GuildNews<'_> {
    pub fn tell(&mut self, News(Row(shown, key, english), values): News) {
        let template = match &self.tables {
            Some(tables) => tables.ui_strings.get_or(key, english),
            None => english,
        };
        let values: Vec<&str> = values.iter().map(String::as_str).collect();
        let text = format_template(template, &values);
        info!("guild: {text}");
        if let (Shown::Notice | Shown::Both, Some(toasts)) = (shown, &mut self.toasts) {
            toasts.write(ShowToast::new(ToastKind::Warning, text.clone()));
        }
        if let (Shown::Line | Shown::Both, Some(log)) = (shown, &mut self.log) {
            log.tell(text);
        }
    }
}
