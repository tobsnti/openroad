//! What the fight was worth, `res_ui/arena_game_result.2dt`: who has won, the points of both teams
//! and the reward [F OpenVSRO, e404152d5]. It stands until the player closes it or everybody
//! leaves.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::barena::ArenaOutcome;
use sro_layout::tree::{Art, LayoutNode};

use super::digits::Digits;
use super::{ArenaState, Reward};
use crate::plugins::hud::file_window::FileWindows;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::hud::yes_no::UiText;
use crate::scenes::SceneState;

const LAYOUT: &str = "media://res_ui/arena_game_result.2dt";
/// What the frame of the window leaves of the 520 x 267 in the file.
const CONTENT_SIZE: (f32, f32) = (496.0, 215.0);
const TITLE: UiText = ("UIIT_STT_ARENA_RESULT_WINDOW", "Battle Arena Result");

// The controls.
const CREST_B: i32 = 10;
const CREST_A: i32 = 15;
const OUTCOME: i32 = 20;
const COINS: i32 = 21;
const SKILL_EXP: i32 = 22;
const POINTS_B: i32 = 40;
const POINTS_A: i32 = 50;
const COLON: i32 = 60;

const COINS_WORDS: UiText = ("UIIT_MSG_ARENA_RESULT_WINDOW_HONORMEDAL", "Arena Coin : %d");
const SKILL_EXP_WORDS: UiText = ("UIIT_MSG_ARENA_RESULT_WINDOW_SKILLPOINT", "Skill exp : %d");

const LARGE: Digits = Digits {
    art: r"interface\guild\gil_count",
    size: (21, 31),
};

#[derive(Component)]
struct ResultWindow;

fn picture(name: &str) -> Art {
    Art::Image(format!(r"interface\guild\gil_{name}.ddj"))
}

/// Puts into the controls what belongs there. `words` are the text with the number in it.
fn fill(
    controls: &mut Vec<LayoutNode>,
    reward: &Reward,
    (a, b): (u32, u32),
    words: impl Fn(UiText, u32) -> String,
) {
    let mut numbers = Vec::new();
    for control in controls.iter_mut() {
        let line = match control.id {
            COINS => Some((COINS_WORDS, reward.coins.into())),
            SKILL_EXP => Some((SKILL_EXP_WORDS, reward.skill_exp)),
            _ => None,
        };
        if let Some((text, number)) = line {
            control.text_key = Some(words(text, number));
            control.halign = 0;
        }
        match control.id {
            CREST_B => control.art = picture("arena_dragon_team"),
            CREST_A => control.art = picture("arena_tiger_team"),
            OUTCOME => {
                control.art = picture(match reward.outcome {
                    ArenaOutcome::Won => "win",
                    ArenaOutcome::Lost => "lose",
                    ArenaOutcome::Drawn => "draw",
                });
            }
            COLON => control.art = LARGE.colon(),
            POINTS_B => numbers.extend(LARGE.write(control, b, true)),
            POINTS_A => numbers.extend(LARGE.write(control, a, false)),
            _ => {}
        }
    }
    controls.extend(numbers);
}

fn sync_window(
    state: Res<ArenaState>,
    windows: Query<Entity, With<ResultWindow>>,
    mut files: FileWindows,
) {
    let fight = state.fight.as_ref();
    let Some((fight, reward)) = fight.and_then(|fight| Some((fight, fight.reward.as_ref()?)))
    else {
        for window in &windows {
            files.commands.entity(window).despawn();
        }
        return;
    };
    if !windows.is_empty() {
        return;
    }
    let opened = files.open(ResultWindow, LAYOUT, CONTENT_SIZE, TITLE, close);
    let Some((window, mut controls)) = opened else {
        return;
    };
    let strings = &files.tables.ui_strings;
    let words = |(key, english): UiText, number: u32| {
        format_template(strings.get_or(key, english), &[&number.to_string()])
    };
    fill(&mut controls, reward, fight.points, words);
    for control in &controls {
        files.spawn(control, window);
    }
}

fn close(_: On<Activate>, mut state: ResMut<ArenaState>) {
    if let Some(fight) = &mut state.fight {
        fight.reward = None;
    }
}

pub struct ArenaResultPlugin;

impl Plugin for ArenaResultPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sync_window.run_if(in_state(SceneState::GameWorld)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::arena::scoreboard::tests::{control, drawn};

    /// The team A has 7 points and stands on the right, the team B on the left has 12.
    #[test]
    fn the_window_says_who_won_and_what_it_was_worth() {
        let places = [
            (CREST_B, 98),
            (CREST_A, 388),
            (OUTCOME, 173),
            (COINS, 27),
            (SKILL_EXP, 27),
            (POINTS_B, 241),
            (POINTS_A, 274),
            (COLON, 253),
        ];
        let mut controls = places.map(|(id, x)| control(id, x, Vec::new())).into();
        let reward = Reward {
            outcome: ArenaOutcome::Lost,
            coins: 1,
            skill_exp: 4500,
        };
        let words = |(_, english): UiText, number: u32| format!("{number} in {english}");
        fill(&mut controls, &reward, (7, 12), words);
        let window = control(181, 0, controls);
        let expected = [
            (98, "arena_dragon_team.ddj"),
            (388, "arena_tiger_team.ddj"),
            (173, "lose.ddj"),
            (27, ""),
            (27, ""),
            (241, ""),
            (274, ""),
            (253, "count.ddj"),
            (199, "count_1.ddj"),
            (220, "count_2.ddj"),
            (274, "count_7.ddj"),
        ];
        assert_eq!(drawn(&window), expected);
        let text = |place: usize| window.children[place].text_key.as_deref();
        assert_eq!(text(3), Some("1 in Arena Coin : %d"));
        assert_eq!(text(4), Some("4500 in Skill exp : %d"));
    }
}
