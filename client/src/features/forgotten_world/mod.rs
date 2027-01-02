//! What the client has for the parts of the Forgotten World alone [F OpenVSRO, e404152d5].
//!
//! Idea: the talk with an NPC of such a part asks the server, and what the server answers is
//! read here. The leader of a party calls the others in from a window ([`members`]), and who is
//! called is asked whether it comes ([`question`]). Who was in such a part waits until it may go
//! into another one ([`wait`]). Inside, doors bar the way ([`doors`]).

use bevy::prelude::*;
use packets::agent::party_call::{PartyCallAnswerAck, PartyCallFailure, PartyCallListResponse};
use packets::agent::world_exit::WorldExitResponse;

use crate::plugins::error_text::Refusal;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

mod doors;
mod members;
mod question;
pub mod wait;

/// Who can go hears nothing: the teleport follows.
fn tell_refusals(
    mut exits: MessageReader<WorldExitResponse>,
    mut lists: MessageReader<PartyCallListResponse>,
    mut calls: MessageReader<PartyCallFailure>,
    mut answers: MessageReader<PartyCallAnswerAck>,
    mut refusals: MessageWriter<Refusal>,
) {
    for exit in exits.read() {
        if let WorldExitResponse::Refused { code } = exit {
            refusals.write(Refusal::ItemOperation(*code));
        }
    }
    for list in lists.read() {
        if let PartyCallListResponse::Refused { code } = list {
            refusals.write(Refusal::Interaction(*code));
        }
    }
    for call in calls.read() {
        if let Some(code) = call.error_code {
            refusals.write(Refusal::PartyCall(code));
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
        app.init_resource::<members::Callees>()
            .init_resource::<question::Call>()
            .init_resource::<wait::WorldWaits>()
            .add_systems(
                OnExit(SceneState::GameWorld),
                (members::forget, question::forget, wait::forget),
            )
            .add_systems(Update, wait::hear.run_if(resource_exists::<Tables>))
            // Not before: a door comes into view with the commands of `Update`, and one read can
            // bring it and its change.
            .add_systems(
                PostUpdate,
                (doors::hear, doors::bar, doors::show)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(
                Update,
                (
                    members::read_list,
                    members::sync_window,
                    members::show,
                    members::enable_call,
                    question::ask,
                    question::answer,
                    tell_refusals,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}
