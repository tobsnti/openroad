//! The window with the games of a round, `res_ui/arena_rule_select.2dt`: a player picks one and
//! reads how it is won [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::barena::ArenaGame;
use sro_layout::tree::LayoutNode;

use super::{cancel, game_label, Registering};
use crate::plugins::hud::consignment::ui::{add_lit_plates, button, shown_if, LIT_PLATE};
use crate::plugins::hud::file_window::FileWindows;
use crate::plugins::hud::npc_dialog::arena::{kind_label, ArenaRound};
use crate::plugins::hud::yes_no::{Asker, UiText, YesNo};
use crate::plugins::textdata::Tables;

pub(super) const LAYOUT: &str = "media://res_ui/arena_rule_select.2dt";
/// What the frame of the window leaves of the 492 x 298 in the file.
const CONTENT_SIZE: (f32, f32) = (468.0, 246.0);
const TITLE: UiText = ("UIIT_STT_ARENA_JOIN_WINDOW", "Arena Registration");
const CONFIRMATION: UiText = (
    "UIIT_MSG_ARENA_JOIN_WINDOW_CONFIRMATION",
    "Do you want to enter [%s-%s]?",
);

/// Those of the two lists. The games and what is said of them always fit.
const SCROLL_BARS: [i32; 2] = [6, 7];
pub(super) const REGISTER: i32 = 8;
pub(super) const CANCEL: i32 = 9;
pub(super) const FIRST_ROW: i32 = 10;
pub(super) const DESCRIPTION: i32 = 30;
// The controls of a row.
pub(super) const PLATE: i32 = 27;
pub(super) const NAME: i32 = 29;

/// It shows the games of this round.
#[derive(Component)]
pub(super) struct RulesWindow(ArenaRound);

/// The plate that lies over the row of its game while that is picked.
#[derive(Component)]
pub(super) struct Lit(pub(super) ArenaGame);

#[derive(Component)]
pub(super) struct Description;

/// The window is there once it is said who comes along, until the player registers or cancels.
pub(super) fn sync_window(
    registering: Res<Registering>,
    windows: Query<(Entity, &RulesWindow)>,
    mut files: FileWindows,
) {
    let registration = registering.0.as_ref();
    let named = registration.filter(|registration| registration.members.is_some());
    let round = named.map(|registration| registration.round);
    for (window, RulesWindow(shown)) in &windows {
        if Some(*shown) == round {
            return;
        }
        files.commands.entity(window).despawn();
    }
    let Some(round) = round else {
        return;
    };
    let opened = files.open(RulesWindow(round), LAYOUT, CONTENT_SIZE, TITLE, cancel);
    let Some((window, mut parts)) = opened else {
        return;
    };
    add_lit_plates(&mut parts, PLATE);
    let games = ArenaGame::ALL.into_iter();
    let mut games = games.filter(|game| round.games & game.bit() != 0);
    for part in &mut parts {
        if SCROLL_BARS.contains(&part.id) {
            continue;
        }
        if part.id == DESCRIPTION {
            // The original writes it from the top.
            part.valign = 0;
        }
        let (control, text) = files.spawn(part, window);
        if !part.children.is_empty() {
            spawn_row(&mut files, &part.children, control, games.next());
        }
        match (part.id, text) {
            (REGISTER, _) => {
                files.commands.entity(control).observe(ask);
            }
            (CANCEL, _) => {
                files.commands.entity(control).observe(cancel);
            }
            (DESCRIPTION, Some(text)) => {
                files.commands.entity(text).insert(Description);
            }
            _ => {}
        }
    }
}

/// The plate and the name of a row in it, and what a click on it picks.
fn spawn_row(files: &mut FileWindows, parts: &[LayoutNode], row: Entity, game: Option<ArenaGame>) {
    if let Some(game) = game {
        let pick = move |_: On<Activate>,
                         mut registering: ResMut<Registering>,
                         mut question: ResMut<YesNo>| {
            if let Some(registration) = &mut registering.0 {
                registration.game = Some(game);
            }
            // It asked about the game that was picked before.
            question.withdraw(Asker::Arena);
        };
        files.commands.entity(row).insert(button()).observe(pick);
    }
    for part in parts {
        if part.id == LIT_PLATE && game.is_none() {
            continue;
        }
        let (control, text) = files.spawn(part, row);
        match (part.id, game, text) {
            (LIT_PLATE, Some(game), _) => {
                let lit = (Lit(game), Visibility::Hidden);
                files.commands.entity(control).insert(lit);
            }
            (NAME, Some(game), Some(text)) => {
                let (key, english) = game_label(game);
                let name = Text::new(files.tables.ui_strings.get_or(key, english));
                files.commands.entity(text).insert(name);
            }
            _ => {}
        }
    }
}

/// As in the original, nothing is picked at first, and until then the button does nothing.
fn ask(
    _: On<Activate>,
    registering: Res<Registering>,
    tables: Res<Tables>,
    mut question: ResMut<YesNo>,
) {
    let Some(registration) = &registering.0 else {
        return;
    };
    let Some(game) = registration.game else {
        return;
    };
    let names = [kind_label(registration.round.kind), game_label(game)];
    let names = names.map(|(key, english)| tables.ui_strings.get_or(key, english).to_owned());
    question.ask_about(Asker::Arena, &[CONFIRMATION], names.into());
}

pub(super) fn show(
    registering: Res<Registering>,
    tables: Res<Tables>,
    mut plates: Query<(&Lit, &mut Visibility)>,
    mut descriptions: Query<&mut Text, With<Description>>,
) {
    let registration = registering.0.as_ref();
    let picked = registration.and_then(|registration| registration.game);
    for (Lit(game), mut visibility) in &mut plates {
        visibility.set_if_neq(shown_if(Some(*game) == picked));
    }
    let words = picked.map(description);
    let words = words.map_or("", |(key, english)| tables.ui_strings.get_or(key, english));
    for mut text in &mut descriptions {
        if text.0 != words {
            text.0 = words.to_owned();
        }
    }
}

fn description(game: ArenaGame) -> UiText {
    match game {
        ArenaGame::Score => (
            "UIIT_MSG_ARENA_JOIN_WINDOW_DESCRIPTION_SCORE",
            "Earn points in a limited time by killing players and monsters. The team with the most \
             points wins the match.",
        ),
        ArenaGame::Flag => (
            "UIIT_MSG_ARENA_JOIN_WINDOW_DESCRIPTION_FLAG",
            "Place the flag in your team's flagpole. The team with the most points wins.",
        ),
    }
}
