pub mod model;
pub mod purchase;
pub mod ui;

use bevy::prelude::*;

use crate::core::hands::HandsAppExt;
use crate::plugins::hud::market_search;
use crate::scenes::SceneState;

/// From anywhere in a town the player searches the stalls that are in the network, and buys what
/// they sell: what was found ([`model`]), the window ([`ui`]), and the box that asks before it buys
/// ([`purchase`]). The menu opens it.
pub struct StallNetworkPlugin;

impl Plugin for StallNetworkPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<model::StallNetwork>()
            .init_resource::<purchase::Asked>()
            .add_message::<model::ToggleStallNetwork>()
            .hold_hands_while(|state: Res<model::StallNetwork>| state.open)
            .add_systems(
                Update,
                (
                    model::toggle,
                    (model::on_found, model::on_bought),
                    model::leave,
                    model::ask_for_goods,
                    ui::sync_window,
                    (
                        market_search::offer_choices::<ui::StallNetworkWindow>,
                        ui::write_rows,
                        ui::write_rest,
                        ui::point_at_good,
                        purchase::ask,
                    ),
                )
                    .chain()
                    .run_if(super::hud_scenes),
            )
            .add_systems(OnExit(SceneState::GameWorld), forget);
    }
}

fn forget(mut state: ResMut<model::StallNetwork>) {
    *state = default();
}
