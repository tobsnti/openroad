//! Battle Arena: how a player comes into a fight (0x74D3), and what the server tells of the rounds
//! (0x34D2) [F OpenVSRO, e404152d5].
//!
//! Idea: the line of the manager ([`ChooseArena`]) begins a [`Registration`]. Each window adds its
//! part, who comes along of a guild and which game, and a yes to the last question sends it. What
//! stands on the screen during a fight is in `plugins::hud::arena`, but for the bar over a player
//! at a flagpole.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::barena::{ArenaGame, ArenaKind, ArenaNotice, ArenaRequest, ArenaUpdate};

use crate::net::out::NetOut;
use crate::plugins::capes::OutfitChange;
use crate::plugins::hud::npc_dialog::arena::{ArenaRound, ChooseArena};
use crate::plugins::hud::yes_no::{Answered, Asker, UiText, YesNo};
use crate::plugins::player::Player;
use crate::scenes::SceneState;

mod members;
mod news;
mod rules;
#[cfg(test)]
mod tests;

/// What the player is registering for.
#[derive(Resource, Default)]
struct Registering(Option<Registration>);

struct Registration {
    round: ArenaRound,
    /// The ids of those of the guild that come along. `None` until its master has named them.
    members: Option<Vec<u32>>,
    game: Option<ArenaGame>,
}

impl Registration {
    fn new(round: ArenaRound) -> Self {
        Self {
            round,
            members: (round.kind != ArenaKind::Guild).then(Vec::new),
            game: None,
        }
    }

    fn request(self) -> Option<ArenaRequest> {
        Some(ArenaRequest::Register {
            kind: self.round.kind,
            game: self.game?,
            members: self.members?,
        })
    }
}

fn game_label(game: ArenaGame) -> UiText {
    match game {
        ArenaGame::Score => ("UIIT_STT_ARENA_SCORE", "Score"),
        ArenaGame::Flag => ("UIIT_STT_ARENA_FLAG", "Capture the flag"),
    }
}

fn begin(mut chosen: MessageReader<ChooseArena>, mut registering: ResMut<Registering>) {
    for ChooseArena(round) in chosen.read() {
        registering.0 = Some(Registration::new(*round));
    }
}

fn register(
    mut answers: MessageReader<Answered>,
    mut registering: ResMut<Registering>,
    out: NetOut,
) {
    let yes = Answered {
        asker: Asker::Arena,
        yes: true,
    };
    if !answers.read().any(|answer| *answer == yes) {
        return;
    }
    let registration = registering.0.take();
    if let Some(request) = registration.and_then(Registration::request) {
        out.send(request);
    }
}

fn cancel(_: On<Activate>, mut registering: ResMut<Registering>, mut question: ResMut<YesNo>) {
    registering.0 = None;
    question.withdraw(Asker::Arena);
}

/// Who takes a flag off a flagpole or puts one on it has a bar over it.
fn show_work(
    mut updates: MessageReader<ArenaUpdate>,
    player: Query<Entity, With<Player>>,
    mut commands: Commands,
) {
    /// The seconds that it takes.
    const AT_FLAGPOLE: u8 = 5;
    let begins = ArenaUpdate::Notice {
        notice: ArenaNotice::AtFlagpole,
    };
    if !updates.read().any(|update| *update == begins) {
        return;
    }
    if let Ok(player) = player.single() {
        let work = OutfitChange::new(AT_FLAGPOLE, None);
        commands.entity(player).try_insert(work);
    }
}

fn forget(mut registering: ResMut<Registering>) {
    registering.0 = None;
}

#[derive(Default)]
pub struct ArenaEntryPlugin;

impl Plugin for ArenaEntryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Registering>()
            .add_systems(OnExit(SceneState::GameWorld), forget)
            .add_systems(
                Update,
                (
                    begin,
                    register,
                    members::sync_window,
                    members::write_lists,
                    rules::sync_window,
                    rules::show,
                    news::tell,
                    show_work,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}
