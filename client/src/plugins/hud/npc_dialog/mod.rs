pub mod guild;
pub mod guild_name;
pub mod model;
pub mod ui;

use bevy::prelude::*;

/// The window an NPC talks in.
pub struct NpcDialogPlugin;

impl Plugin for NpcDialogPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<model::NpcDialogState>()
            .init_resource::<guild_name::GuildNameBox>()
            .add_message::<model::OpenStore>()
            .add_message::<model::OpenStorage>()
            .add_message::<model::OpenGuildStorage>()
            .add_message::<guild::GuildLine>()
            .add_systems(
                OnExit(SceneState::GameWorld),
                (ui::cleanup_npc_dialog, guild_name::cleanup_guild_name),
            )
            .add_systems(PostUpdate, ui::despawn_closing_dialogs)
            .add_systems(
                Update,
                (
                    // In the order of the wire: the end of a talk before
                    // what the NPC says in the next.
                    (
                        model::on_talk_started,
                        model::on_select_answer,
                        model::on_close_talk_response,
                        model::on_talk_menu,
                    )
                        .chain(),
                    model::on_talk_response,
                    model::close_on_deselect,
                    model::close_on_walk_away,
                    ui::sync_dialog_window,
                    ui::hide_dialog_while_store_open,
                    ui::tint_dialog_lines,
                    ui::update_npc_dialog_scroll_thumb,
                    (
                        guild::on_guild_line,
                        guild::close_guild_questions,
                        guild_name::sync_guild_name_box,
                    )
                        .chain(),
                )
                    .run_if(super::hud_scenes),
            );
    }
}
