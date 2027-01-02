pub mod academy;
pub mod arena;
pub mod blessing;
pub mod cave;
pub mod flag_war;
pub mod former_jobs;
pub mod guild;
pub mod guild_level;
pub mod guild_name;
pub mod job;
pub mod job_alias;
pub mod mercenaries;
pub mod model;
pub mod ranking;
pub mod return_point;
pub mod staff;
pub mod taxes;
pub mod trade_info;
pub mod ui;
pub mod ways;
pub mod winch;

use bevy::prelude::*;

use crate::core::hands::HandsAppExt;

/// The window an NPC talks in.
pub struct NpcDialogPlugin;

impl Plugin for NpcDialogPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<model::NpcDialogState>()
            .init_resource::<crate::plugins::net::job::OwnTrade>()
            .init_resource::<crate::plugins::hud::shrine_war::GateUsers>()
            .init_resource::<winch::WinchGate>()
            .init_resource::<ways::GateWays>()
            .init_resource::<arena::ArenaManager>()
            .init_resource::<flag_war::FlagWarHost>()
            .init_resource::<taxes::NpcTax>()
            .init_resource::<return_point::AskedGate>()
            .add_message::<model::OpenStore>()
            .add_message::<model::OpenStorage>()
            .add_message::<model::OpenGuildStorage>()
            .add_message::<model::OpenConsignment>()
            .add_message::<model::OpenGrant>()
            .add_message::<academy::FoundAcademy>()
            .add_message::<arena::ChooseArena>()
            .add_message::<flag_war::ChooseFlagWar>()
            .add_message::<return_point::ChooseReturnPoint>()
            .add_message::<guild::GuildLine>()
            .add_message::<job::JobLine>()
            .add_message::<trade_info::OpenTradeInfo>()
            .hold_hands_while(|state: Res<model::NpcDialogState>| state.waits_for_an_answer())
            .add_systems(
                OnEnter(SceneState::GameWorld),
                (trade_info::request_layouts, ranking::request_layouts),
            )
            .add_systems(OnExit(SceneState::GameWorld), ui::cleanup_npc_dialog)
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
                    (model::on_talk_response, ways::on_ways),
                    model::close_on_deselect,
                    model::close_on_walk_away,
                    ui::sync_dialog_window,
                    ui::hide_dialog_while_store_open,
                    ui::tint_dialog_lines,
                    (
                        academy::on_found_academy,
                        guild::on_guild_line,
                        mercenaries::on_mercenary_line,
                        job::on_job_line,
                        job::on_reward,
                        former_jobs::show_former_jobs,
                        job_alias::sync_alias_box,
                        guild::close_guild_questions,
                        winch::end_with_the_gate,
                        staff::show_page,
                    )
                        .chain(),
                    (
                        trade_info::open_trade_info,
                        trade_info::read_rates,
                        trade_info::fill_traders,
                        trade_info::fill_rates,
                        trade_info::end_rest,
                    )
                        .chain(),
                    (ranking::open_ranking, ranking::fill_ranking).chain(),
                    (
                        return_point::on_line,
                        return_point::on_answer,
                        return_point::on_kept,
                    ),
                )
                    .run_if(super::hud_scenes),
            );
    }
}
