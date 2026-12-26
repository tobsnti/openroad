//! What the player can do about a guild at an NPC that offers [`GUILD`](super::model::GUILD).
//!
//! The NPC's menu has one line for it, by the player's place in the guild. Each is asked about in
//! the box of `hud::petition` before the request goes out. A founding asks for the name first
//! ([`super::guild_name`]), then whether it is right, then for the gold [F OpenVSRO, e404152d5].
//!
//! The original's menu has more for a member: the guild's next level, a new master, the storage.
//! They are not here yet.

use bevy::prelude::*;

use super::guild_name::open_name_box;
use super::model::NpcDialogState;
use crate::plugins::hud::modal_dialog::BoxBuilder;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::plugins::textdata::ClientUiStrings;

/// On the root of a box that the player opened at the NPC of this unique id.
#[derive(Component)]
pub struct AtNpc(pub u32);

/// The menu's line for guilds, and the message that the player picked it.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuildLine {
    Found,
    Disband,
    Leave,
}

impl GuildLine {
    /// The line for the player of this name.
    pub fn of(roster: &GuildRoster, name: &str) -> Self {
        match roster.member(name) {
            None => GuildLine::Found,
            Some(member) if member.is_master() => GuildLine::Disband,
            Some(_) => GuildLine::Leave,
        }
    }

    /// The key of its text, and what to show without one.
    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            GuildLine::Found => ("UIIT_CTL_GUILD_CREATE", "Create a new guild"),
            GuildLine::Disband => ("UIIT_CTL_GUILD_BREAK", "Disband the guild"),
            GuildLine::Leave => ("UIIT_CTL_GUILD_SECESSION", "Leave guild."),
        }
    }
}

/// A picked line asks for the name of the guild, or whether to do it.
pub fn on_guild_line(
    mut lines: MessageReader<GuildLine>,
    dialog: Res<NpcDialogState>,
    ids: Query<&NetworkId>,
    boxes: BoxBuilder,
    mut pending: ResMut<PendingPetition>,
    mut commands: Commands,
) {
    for line in lines.read() {
        let Some(id) = dialog.npc().and_then(|npc| ids.get(npc).ok()) else {
            continue;
        };
        let npc = id.0;
        match line {
            GuildLine::Found => open_name_box(npc, &boxes, &mut commands),
            GuildLine::Disband => pending.0 = Some(Question::Guild(GuildAction::Disband { npc })),
            GuildLine::Leave => pending.0 = Some(Question::Guild(GuildAction::Leave { npc })),
        }
    }
}

/// The server takes these requests only from who has the NPC selected, so what is still asked
/// goes with the NPC's menu.
pub fn close_guild_questions(
    dialog: Res<NpcDialogState>,
    boxes: Query<Entity, With<AtNpc>>,
    mut pending: ResMut<PendingPetition>,
    mut commands: Commands,
) {
    if dialog.npc().is_some() {
        return;
    }
    for root in &boxes {
        commands.entity(root).despawn();
    }
    let asks = matches!(
        pending.0,
        Some(Question::GuildName { .. } | Question::Guild(_))
    );
    if asks {
        pending.0 = None;
    }
}

/// Whether the name is right, as the box asks it.
pub fn name_question(name: &str, ui: &ClientUiStrings) -> Vec<String> {
    let row = ui.get_or(
        "UIIT_MSG_GUILD_QUESTION_NAME_CONFIRM",
        "Will you name your guild as [%s]?",
    );
    vec![format_template(row, &[name])]
}

/// What the box asks before the action goes out, line by line; nothing for one it does not ask
/// about.
pub fn question(action: &GuildAction, ui: &ClientUiStrings) -> Vec<String> {
    let row = |key, fallback| ui.get_or(key, fallback).to_string();
    match action {
        GuildAction::Found { name, .. } => {
            let price = ui.get_or(
                "UIIT_MSG_GUILD_QUESTION_CREATE",
                "If you pay 0.5 million gold, [%s]guild will be created",
            );
            let ask = row(
                "UIIT_MSG_GUILD_QUESTION_CREATE_CONFIRM",
                "Will you pay the required gold and create a new guild?",
            );
            vec![format_template(price, &[name]), ask]
        }
        GuildAction::Disband { .. } => vec![row(
            "UIIT_MSG_GUILD_BREAK_CONFIRM",
            "Will you disband the guild?",
        )],
        GuildAction::Leave { .. } => vec![row(
            "UIIT_MSG_GUILD_SECESSION_CONFIRM",
            "Sure about leaving guild?",
        )],
        GuildAction::Invite(_)
        | GuildAction::Kick(_)
        | GuildAction::EditNotice { .. }
        | GuildAction::Promote { .. }
        | GuildAction::Donate(_) => Vec::new(),
    }
}
