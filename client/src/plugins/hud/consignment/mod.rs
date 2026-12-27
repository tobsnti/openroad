pub mod model;

use bevy::prelude::*;

/// The merchant who sells the goods of the players for them: what the account has there and what a
/// search finds ([`model`]).
pub struct ConsignmentPlugin;

impl Plugin for ConsignmentPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<model::Consignment>()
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
                    (
                        model::open_window,
                        model::close_with_dialog,
                        model::on_found,
                        model::ask_for_goods,
                    )
                        .chain(),
                )
                    .run_if(super::hud_scenes),
            )
            .add_systems(OnExit(crate::scenes::SceneState::GameWorld), forget);
    }
}

/// The next account has goods of its own.
fn forget(mut state: ResMut<model::Consignment>) {
    *state = default();
}
