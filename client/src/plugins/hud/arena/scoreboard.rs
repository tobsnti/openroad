//! The points of the two teams while the player fights in an arena and, in the game for points,
//! who has most of them.
//!
//! Idea: `res_ui/arena_game_score.2dt` and `arena_game_rank.2dt` only name the places. What
//! belongs there is filled in before they are drawn: the crest of each team, and its points, which
//! grow away from the middle. Both panels hang below the minimap [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use packets::agent::barena::{ArenaGame, ArenaRank, ArenaSide};
use sro_layout::tree::{Art, IRect, LayoutDoc, LayoutNode};

use super::{ArenaState, Fight};
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::layer;
use crate::plugins::hud::layout::spawn_node;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

const SCORE: &str = "media://res_ui/arena_game_score.2dt";
const RANKING: &str = "media://res_ui/arena_game_rank.2dt";
/// From the right edge of the screen to the left side of both, and from its top to theirs.
const RIGHT: f32 = 262.0;
const SCORE_TOP: f32 = 258.0;
const RANKING_TOP: f32 = 288.0;

// The controls of the score, from left to right.
const POINTS_B: i32 = 10;
const CREST_B: i32 = 11;
const COLON: i32 = 12;
const CREST_A: i32 = 13;
const POINTS_A: i32 = 14;
// Those in a row of the ranking.
const PLACE: i32 = 100;
const CREST: i32 = 101;
const NAME: i32 = 102;
const POINTS: i32 = 103;

const DIGIT_SIZE: (i32, i32) = (12, 24);

#[derive(Component)]
struct ArenaPanel;

fn crest(side: ArenaSide) -> Art {
    let animal = match side {
        ArenaSide::A => "blue_tiger",
        ArenaSide::B => "red_dregon",
    };
    Art::Image(format!(r"interface\guild\gil_{animal}.ddj"))
}

/// The digits of `points`, from the left side of `place` on or up to it.
fn digits(place: &LayoutNode, points: u32, up_to: bool) -> Vec<LayoutNode> {
    let points = points.to_string();
    let (w, h) = DIGIT_SIZE;
    let before = if up_to { w * points.len() as i32 } else { 0 };
    let digit = |(digit, i): (char, i32)| LayoutNode {
        art: Art::Image(format!(r"interface\guild\gil_small_count_{digit}.ddj")),
        rect: IRect {
            x: place.rect.x - before + w * i,
            w,
            h,
            ..place.rect
        },
        ..place.clone()
    };
    points.chars().zip(0..).map(digit).collect()
}

fn fill_score(panel: &mut LayoutNode, (a, b): (u32, u32)) {
    for row in &mut panel.children {
        let mut numbers = Vec::new();
        for control in &mut row.children {
            match control.id {
                POINTS_B => numbers.extend(digits(control, b, true)),
                CREST_B => control.art = crest(ArenaSide::B),
                COLON => control.art = Art::Image(r"interface\guild\gil_small_count.ddj".into()),
                CREST_A => control.art = crest(ArenaSide::A),
                POINTS_A => numbers.extend(digits(control, a, false)),
                _ => {}
            }
        }
        row.children.extend(numbers);
    }
}

fn fill_ranking(panel: &mut LayoutNode, best: &[ArenaRank]) {
    for (row, (rank, place)) in panel.children.iter_mut().zip(best.iter().zip(1..)) {
        for control in &mut row.children {
            match control.id {
                PLACE => control.text_key = Some(format!("{place}.")),
                CREST => {
                    let side = ArenaSide::from_byte(rank.team);
                    control.art = side.map_or(Art::None, crest);
                }
                NAME => control.text_key = Some(rank.name.clone()),
                POINTS => control.text_key = Some(rank.points.to_string()),
                _ => {}
            }
        }
    }
}

/// Draws the panels anew when what they show or their files change.
fn draw(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    files: Res<Assets<TwoDtAsset>>,
    mut handles: Local<Option<[Handle<TwoDtAsset>; 2]>>,
    state: Res<ArenaState>,
    panels: Query<Entity, With<ArenaPanel>>,
    camera: Single<Entity, With<Camera2d>>,
) {
    if !state.is_changed() && !files.is_changed() {
        return;
    }
    for panel in &panels {
        commands.entity(panel).despawn();
    }
    let Some(fight) = &state.fight else {
        return;
    };
    let [score, ranking] =
        handles.get_or_insert_with(|| [SCORE, RANKING].map(|path| asset_server.load(path)));
    let Fight { points, best, .. } = fight;
    let mut panels = Vec::new();
    if let Some(mut panel) = files.get(&*score).and_then(|file| panel(SCORE, file)) {
        fill_score(&mut panel, *points);
        panels.push((panel, SCORE_TOP));
    }
    if let Some(mut panel) = files.get(&*ranking).and_then(|file| panel(RANKING, file)) {
        fill_ranking(&mut panel, best);
        panels.extend((fight.game == ArenaGame::Score).then_some((panel, RANKING_TOP)));
    }
    let s = hud_scale();
    let font = TextFont::from(fonts.nine.clone());
    for (panel, top) in &panels {
        let place = Node {
            position_type: PositionType::Absolute,
            right: Val::Px((RIGHT - panel.rect.w as f32) * s),
            top: Val::Px(top * s),
            width: Val::Px(panel.rect.w as f32 * s),
            height: Val::Px(panel.rect.h as f32 * s),
            ..default()
        };
        let holder = commands.spawn((
            ArenaPanel,
            Name::from("Arena Panel"),
            place,
            layer::STANDING,
            UiTargetCamera(*camera),
            Pickable::IGNORE,
            DespawnOnExit(SceneState::GameWorld),
        ));
        let mut open = vec![(holder.id(), panel)];
        while let Some((parent, control)) = open.pop() {
            let strings = &tables.ui_strings;
            let (entity, _) = spawn_node(
                &mut commands,
                &asset_server,
                strings,
                &font,
                control,
                parent,
                s,
            );
            open.extend(control.children.iter().map(|child| (entity, child)));
        }
    }
}

/// The window that `file` describes, with its controls.
fn panel(path: &str, file: &TwoDtAsset) -> Option<LayoutNode> {
    let layout =
        LayoutDoc::from_2dt(path, file).inspect_err(|error| error_once!("{path}: {error}"));
    Some(layout.ok()?.windows.swap_remove(0).root.swap_remove(0))
}

pub struct ArenaScoreboardPlugin;

impl Plugin for ArenaScoreboardPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, draw.run_if(in_state(SceneState::GameWorld)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sro_layout::tree::CtlKey;

    fn control(id: i32, x: i32, children: Vec<LayoutNode>) -> LayoutNode {
        let zero = IRect::default();
        LayoutNode {
            key: CtlKey(id.to_string()),
            name: String::new(),
            id,
            class: "CNIFStatic".into(),
            rect: IRect { x, ..zero },
            client_rect: zero,
            art: Art::None,
            uv: None,
            text_key: None,
            font_index: 0,
            font_color: 0,
            halign: 0,
            valign: 0,
            style: 0,
            command_id: None,
            extra: Vec::new(),
            children,
        }
    }

    fn drawn(row: &LayoutNode) -> Vec<(i32, &str)> {
        let art = |control: &LayoutNode| match &control.art {
            Art::Image(path) => path.trim_start_matches(r"interface\guild\gil_"),
            _ => "",
        };
        let row = row.children.iter();
        row.map(|control| (control.rect.x, art(control))).collect()
    }

    /// The team A has 7 points and stands on the right, the team B on the left has 12.
    #[test]
    fn the_points_grow_away_from_the_crests() {
        let places = [
            (POINTS_B, 78),
            (CREST_B, 90),
            (COLON, 119),
            (CREST_A, 142),
            (POINTS_A, 174),
        ];
        let row = places.map(|(id, x)| control(id, x, Vec::new())).into();
        let mut panel = control(200, 0, vec![control(9, 0, row)]);
        fill_score(&mut panel, (7, 12));
        let expected = [
            (78, ""),
            (90, "red_dregon.ddj"),
            (119, "small_count.ddj"),
            (142, "blue_tiger.ddj"),
            (174, ""),
            (54, "small_count_1.ddj"),
            (66, "small_count_2.ddj"),
            (174, "small_count_7.ddj"),
        ];
        assert_eq!(drawn(&panel.children[0]), expected);
    }

    #[test]
    fn the_best_stand_in_the_first_rows() {
        let row = |id| {
            let cells = [PLACE, CREST, NAME, POINTS];
            control(id, 0, cells.map(|id| control(id, 0, Vec::new())).into())
        };
        let mut panel = control(163, 0, vec![row(30), row(31)]);
        let best = ArenaRank {
            team: ArenaSide::byte(Some(ArenaSide::B)),
            name: "Ab".into(),
            points: 18,
        };
        fill_ranking(&mut panel, &[best]);
        let words = |row: usize| {
            let cells = panel.children[row].children.iter();
            cells
                .map(|cell| cell.text_key.as_deref())
                .collect::<Vec<_>>()
        };
        assert_eq!(words(0), [Some("1."), None, Some("Ab"), Some("18")]);
        assert_eq!(drawn(&panel.children[0])[1].1, "red_dregon.ddj");
        assert_eq!(words(1), [None; 4]);
    }
}
