//! What the client has for the parts of the Forgotten World alone [F OpenVSRO, e404152d5].
//!
//! Idea: the talk with an NPC of such a part asks the server, and what the server answers is
//! read here.

use bevy::prelude::*;
use packets::agent::world_exit::WorldExitResponse;

use crate::plugins::error_text::Refusal;
use crate::scenes::SceneState;

/// Who gets out hears nothing: the teleport follows.
fn tell_who_stays(
    mut answers: MessageReader<WorldExitResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        if let WorldExitResponse::Refused { code } = answer {
            refusals.write(Refusal::ItemOperation(*code));
        }
    }
}

#[derive(Default)]
pub struct ForgottenWorldPlugin;

impl Plugin for ForgottenWorldPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            tell_who_stays.run_if(in_state(SceneState::GameWorld)),
        );
    }
}
