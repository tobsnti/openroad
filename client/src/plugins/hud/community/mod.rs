pub mod blocking;
pub mod combat;
pub mod crest;
pub mod friend;
pub mod gp_history;
pub mod guild;
pub mod guild_points;
pub mod guild_scroll;
pub mod hostile;
pub mod letter;
pub mod letter_alarm;
pub mod letter_guild;
pub mod letter_sub;
pub mod mailbox;
pub mod members;
pub mod model;
pub mod name_box;
pub mod new_friend;
pub mod new_master;
pub mod nickname;
pub mod notice_write;
pub mod page;
pub mod posts;
pub mod relations;
pub mod rights;
pub mod ui;
pub mod union;
pub mod war_box;
pub mod war_prize;

use bevy::prelude::*;

/// Self-registration for the community window (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct CommunityPlugin;

impl Plugin for CommunityPlugin {
    fn build(&self, app: &mut App) {
        use crate::plugins::hud::focus::confirm_focused_dialog_on_enter;
        use crate::plugins::hud::inventory::model::on_item_consumed;
        use crate::scenes::SceneState;

        app.init_resource::<model::CommunityState>()
            .init_resource::<blocking::BlockingView>()
            .init_resource::<combat::CombatView>()
            .init_resource::<crest::CrestBox>()
            .init_resource::<friend::FriendView>()
            .init_resource::<guild::GuildPane>()
            .init_resource::<hostile::HostileView>()
            .init_resource::<letter_guild::GuildLetter>()
            .init_resource::<letter_sub::SendPause>()
            .init_resource::<mailbox::Letters>()
            .init_resource::<mailbox::PickedLetter>()
            .init_resource::<members::MembersView>()
            .init_resource::<notice_write::GuildNoticeWrite>()
            .init_resource::<relations::RelationsHalf>()
            .init_resource::<union::UnionView>()
            .init_resource::<new_master::MasterBox>()
            .init_resource::<war_box::WarBox>()
            .add_message::<guild_scroll::GuildScroll>()
            .add_systems(OnEnter(SceneState::GameWorld), ui::spawn_community_window)
            .add_systems(
                OnExit(SceneState::GameWorld),
                (
                    ui::cleanup_community_window,
                    guild::forget_guild,
                    mailbox::cleanup_letters,
                    notice_write::cleanup_guild_notice_write,
                    war_box::forget_war_box,
                ),
            )
            .add_systems(
                Update,
                (
                    war_box::on_war_declared,
                    war_box::close_unanswered,
                    war_box::clear_war_box,
                    war_box::draw_terms,
                    war_box::draw_declare,
                    war_box::draw_take_on,
                    war_box::lock_terms,
                    war_box::watch_stake,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(
                Update,
                (
                    new_master::on_candidates,
                    new_master::clear_master_box,
                    new_master::draw_hand_over,
                    new_master::draw_election,
                    new_master::show_tick,
                    new_master::show_election,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(
                Update,
                (
                    crest::draw_crest_box,
                    gp_history::show_history,
                    guild_scroll::ask_first,
                    guild_scroll::use_scrolls,
                    guild_scroll::tell_used.before(on_item_consumed),
                    new_friend::on_new_friend,
                    war_prize::ask_to_fetch,
                )
                    .run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(
                Update,
                (
                    mailbox::on_letter_list,
                    mailbox::on_letter_news,
                    mailbox::on_letter_read,
                    mailbox::on_letter_deleted,
                    mailbox::on_letter_sent,
                    mailbox::on_group_letter_sent,
                    mailbox::ask_for_letters,
                    letter_alarm::apply_letter_alarm,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(
                Update,
                (
                    notice_write::apply_guild_notice_write,
                    notice_write::count_notice,
                    notice_write::keep_enter_in_the_notice.before(confirm_focused_dialog_on_enter),
                )
                    .run_if(
                        in_state(SceneState::GameWorld).or_else(in_state(SceneState::UiTesting)),
                    ),
            )
            .add_systems(
                Update,
                (
                    letter_sub::apply_letter_sub_window,
                    letter_sub::lock_send.after(letter_sub::apply_letter_sub_window),
                    // The dialogs in turn come before the chat.
                    letter_sub::handle_letter_enter.before(confirm_focused_dialog_on_enter),
                )
                    .run_if(
                        in_state(SceneState::GameWorld).or_else(in_state(SceneState::UiTesting)),
                    ),
            )
            .add_systems(
                Update,
                (
                    letter_guild::lock_guild_letter,
                    letter_guild::close_guild_letter,
                    letter_guild::build_guild_letter,
                    letter_guild::update_guild_letter,
                )
                    .chain()
                    .run_if(
                        in_state(SceneState::GameWorld).or_else(in_state(SceneState::UiTesting)),
                    ),
            )
            .add_systems(
                Update,
                (
                    blocking::update_blocking_page,
                    combat::count_time_left,
                    combat::update_combat_page,
                    friend::update_friend_list,
                    guild::update_guild_info,
                    guild::update_guild_notice,
                    hostile::update_hostile_guilds,
                    letter::cover_letters,
                    letter::update_letter_list,
                    members::update_guild_members,
                    rights::update_guild_rights,
                    union::update_union_page,
                )
                    .run_if(
                        in_state(SceneState::GameWorld).or_else(in_state(SceneState::UiTesting)),
                    ),
            )
            .add_systems(
                Update,
                ui::apply_community_visibility.run_if(
                    in_state(SceneState::GameWorld).or_else(in_state(SceneState::UiTesting)),
                ),
            );
    }
}
