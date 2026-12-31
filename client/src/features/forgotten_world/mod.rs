//! What the client has for the parts of the Forgotten World alone [F OpenVSRO, e404152d5].
//!
//! Idea: the talk with an NPC of such a part asks the server, and what the server answers is
//! read here. So is the call of the leader of the party ([`question`]).

use bevy::prelude::*;
use packets::agent::party_call::PartyCallAnswerAck;
use packets::agent::world_exit::WorldExitResponse;

use crate::plugins::error_text::Refusal;
use crate::scenes::SceneState;

mod question;

/// Who can go hears nothing: the teleport follows.
fn tell_who_stays(
    mut exits: MessageReader<WorldExitResponse>,
    mut answers: MessageReader<PartyCallAnswerAck>,
    mut refusals: MessageWriter<Refusal>,
) {
    for exit in exits.read() {
        if let WorldExitResponse::Refused { code } = exit {
            refusals.write(Refusal::ItemOperation(*code));
        }
    }
    for answer in answers.read() {
        if let PartyCallAnswerAck::Refused { code } = answer {
            refusals.write(Refusal::Interaction(*code));
        }
    }
}

#[derive(Default)]
pub struct ForgottenWorldPlugin;

impl Plugin for ForgottenWorldPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<question::Call>()
            .add_systems(OnExit(SceneState::GameWorld), question::forget)
            .add_systems(
                Update,
                (question::ask, question::answer, tell_who_stays)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}
