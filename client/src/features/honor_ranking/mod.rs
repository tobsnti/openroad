//! The list of the academies with the most honor, which a keeper of a warehouse has. The server
//! sends all of it at once (0xB478), and the window shows it in pages
//! [F OpenVSRO, e404152d5: CIFApprenticeShipHonorRanking].

mod ui;

use bevy::prelude::*;

use packets::agent::academy::{AcademyRankingResponse, RankedAcademy};

use crate::plugins::error_text::Refusal;
use crate::plugins::net::academy::refuse;
use crate::scenes::SceneState;

/// The best academies, as long as their window is open.
#[derive(Resource, Default)]
pub struct HonorRanking(Option<Vec<RankedAcademy>>);

#[derive(Default)]
pub struct HonorRankingPlugin;

impl Plugin for HonorRankingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HonorRanking>()
            .add_systems(OnEnter(SceneState::GameWorld), ui::request_layouts)
            .add_systems(OnExit(SceneState::GameWorld), close)
            .add_systems(
                Update,
                (on_list, ui::show_window, ui::show_rows)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

fn close(mut ranking: ResMut<HonorRanking>) {
    ranking.0 = None;
}

/// 0xB478: the list opens its window.
fn on_list(
    mut reader: MessageReader<AcademyRankingResponse>,
    mut ranking: ResMut<HonorRanking>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in reader.read() {
        if let Some(list) = &answer.ranking {
            ranking.0 = Some(list.academies.clone());
        }
        if let Some(code) = answer.error_code {
            refuse("read the honor list", code, &mut refusals);
        }
    }
}
