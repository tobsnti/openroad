//! Idea: an offline preview of the skill window and of one skill's tooltip. Run
//! with `SCENE=ui_testing`. The window is spawned by the `S` key in a live
//! session, so a UI-testing run has to spawn it here. No mouse rests on a skill
//! either, so the preview hovers one: a chain, or the skill whose skilldata id
//! `PREVIEW_SKILL` has (8098 needs INT).
//!
//! **Mock:** only what the **network** layer writes — the character's level and
//! skill points (`PlayerProgress`, from `0x3013` and its updates), one mastery of
//! its `SkillBook` and its stat sheet (`PlayerStats`, from `0x303D`).
//! Everything the window actually lists — masteries, branches, skill names,
//! icons, the level ladders — is read from the player's own textdata
//! (`ClientMasteryData`, `ClientSkillGroups`, `ClientSkillData`), which the
//! UI-testing scene loads like any other scene. Nothing here invents a skill:
//! what is learnable with 7 points at level 40 is what the player's own data
//! says it is.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use super::character_info_ui::mock_sheet;
use crate::plugins::hud::character_info::model::PlayerStats;
use crate::plugins::hud::skill_window::model::{SkillPage, SkillWindowState};
use crate::plugins::hud::skill_window::ui::{spawn_skill_window, update_skill_tooltip, SkillCell};
use crate::plugins::hud::underbar::model::PlayerProgress;
use crate::plugins::skills::book::SkillBook;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// `SKILL_CH_SWORD_CHAIN_F_1S_01`, whose effects only later steps have.
const CHAIN: i32 = 7185;

pub struct SkillWindowUiPreviewPlugin;

impl Plugin for SkillWindowUiPreviewPlugin {
    fn build(&self, app: &mut App) {
        let skill = std::env::var("PREVIEW_SKILL").ok();
        let skill = skill.and_then(|id| id.parse().ok()).unwrap_or(CHAIN);
        app.insert_resource(PreviewedSkill(skill))
            .add_systems(
                OnEnter(SceneState::UiTesting),
                (
                    (seed_mock_progress, seed_mock_stats),
                    spawn_skill_window,
                    open_skill_window,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                hover_skill
                    .before(update_skill_tooltip)
                    .run_if(in_state(SceneState::UiTesting)),
            );
    }
}

/// The skill whose tooltip shows.
#[derive(Resource)]
struct PreviewedSkill(i32);

/// A character far enough in to have a tree worth looking at, with points left
/// so the window draws both the learned and the learnable state.
fn seed_mock_progress(mut progress: ResMut<PlayerProgress>) {
    progress.level = 40;
    progress.exp_offset = 1_200_000;
    progress.skill_exp = 150;
    progress.skill_points = 7;
}

/// The character has the level of Cold (273) that 8098 needs, but not the INT.
fn seed_mock_stats(mut stats: ResMut<PlayerStats>, mut book: ResMut<SkillBook>) {
    stats.sheet = Some(mock_sheet());
    book.masteries.insert(273, 40);
}

/// `spawn_skill_window` resets the state it is given, so opening has to come
/// after it rather than with the seed. It opens on the tab of the skill.
fn open_skill_window(
    mut state: ResMut<SkillWindowState>,
    mut pages: Query<&mut SkillPage>,
    previewed: Res<PreviewedSkill>,
    tables: Res<Tables>,
) {
    state.open = true;
    let skill = tables.skill_data.get(&previewed.0);
    let mastery = skill.and_then(|skill| skill.mastery_req());
    if let (Some((mastery, _)), Ok(mut page)) = (mastery, pages.single_mut()) {
        page.top_tab = tables.mastery_data.get(mastery).map_or(0, |info| info.tab);
        page.mastery = Some(mastery);
    }
}

/// Before every `Update` Bevy clears `Hovered` where the mouse is not, so the
/// preview sets it in each, unless the mouse is on another skill.
fn hover_skill(
    mut commands: Commands,
    previewed: Res<PreviewedSkill>,
    tables: Res<Tables>,
    cells: Query<(Entity, &SkillCell, &Hovered)>,
) {
    let Some(skill) = tables.skill_data.get(&previewed.0) else {
        return;
    };
    if cells.iter().any(|(.., hovered)| hovered.get()) {
        return;
    }
    let group = skill.group_id();
    if let Some((cell, ..)) = cells.iter().find(|(_, cell, _)| cell.group_id == group) {
        // which a refresh of the window may despawn first
        commands.entity(cell).try_insert(Hovered(true));
    }
}
