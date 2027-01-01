pub mod alarm;
pub mod boxes;
pub mod details;
pub mod model;
pub mod own;
pub mod search;
pub mod ui;

use bevy::prelude::*;

use crate::core::hands::HandsAppExt;
use crate::plugins::hud::market_search;

/// The merchant who sells the goods of the players for them: what the account has there and what a
/// search finds ([`model`]), the window ([`ui`]) with its pages ([`search`], [`own`]), what it tells
/// of one good ([`details`]), and what it asks before it does something ([`boxes`]). A ticket of the
/// item mall adds a mark that tells of the goods anywhere ([`alarm`]).
pub struct ConsignmentPlugin;

impl Plugin for ConsignmentPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<model::Consignment>()
            .init_resource::<ui::Rows>()
            .init_resource::<boxes::Question>()
            .init_resource::<details::PointedGood>()
            .init_resource::<alarm::Notice>()
            .hold_hands_while(|state: Res<model::Consignment>| state.npc.is_some())
            .add_systems(
                Update,
                (
                    model::ask_for_own_goods,
                    // In the order of the wire: a good that the merchant took can be sold in the
                    // same frame.
                    (
                        model::on_own_goods,
                        model::on_registered,
                        model::on_change,
                        model::on_returned,
                        model::on_settled,
                    )
                        .chain(),
                    model::on_bought,
                    model::on_ticket,
                    model::on_search_ended,
                    details::on_item,
                    (
                        model::open_window,
                        model::close_with_dialog,
                        model::end_search,
                        model::on_found,
                        model::ask_for_goods,
                        ui::sync_window,
                        own::put_drop_on_page,
                        (
                            ui::show_page,
                            ui::list_goods,
                            ui::write_rows,
                            details::point_at_good,
                            ui::write_amounts,
                            ui::wake_buttons,
                            market_search::offer_choices::<ui::ConsignmentWindow>,
                            search::show_search,
                            own::show_pages,
                            boxes::ask,
                            boxes::watch_price,
                        )
                            .chain(),
                    )
                        .chain(),
                    (
                        alarm::notice_news,
                        alarm::show_mark,
                        alarm::sync_window,
                        alarm::list_goods,
                    )
                        .chain(),
                )
                    .run_if(super::hud_scenes),
            )
            .add_systems(OnExit(crate::scenes::SceneState::GameWorld), forget);
    }
}

/// The next account has goods of its own.
fn forget(
    mut state: ResMut<model::Consignment>,
    mut question: ResMut<boxes::Question>,
    mut notice: ResMut<alarm::Notice>,
) {
    *state = default();
    *question = default();
    *notice = default();
}
