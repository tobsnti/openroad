//! The tracked-quest strip — `res_ui/questminilist.2dt`, root `CNIFMiniQuestWnd`.
//!
//! Idea: this is the only quest surface the original keeps on screen while every
//! window is closed, so it is what makes an objective counter visible without
//! the player opening anything. It needs no new wire and no new strings: the
//! rows are the in-progress quests of the [`QuestJournal`], the list the quest
//! window reads too, so a change to the journal redraws both. The row title is
//! the window's own ([`quest_title`]); so are the sentences of the objectives
//! ([`objective_line`]).
//!
//! **The layout is the descriptor's.** Re-measured in the player's own
//! `Media/res_ui/questminilist.2dt` (9,764 B = 4 + 10 x 976):
//!
//! ```text
//! [0] CNIFWnd    id 173  (702,267,324,93)  root
//! [1] CNIFSlot   id 115  (702,267,324,30)  qst_list_background.ddj
//! [7] CNIFSlot   id  17  (702,297,324,30)  qst_list_background.ddj
//! [4] CNIFSlot   id 121  (702,327,324,30)  qst_list_background.ddj
//!       CNIFButton id 56   12x12  qst_list_close_button.ddj   row-local +48,+8
//!       CNIFStatic id 57  251x16                              row-local +66,+7
//! ```
//!
//! **A row grows with its quest.** That is the size of a row with its title alone.
//! Under it stands a line for every objective, with "[On]" or "[Done]" in front,
//! and the next row follows below. The button folds the lines away and back
//! [F OpenVSRO, e404152d5]. Record order is not row order (115, 121, 17 by file
//! against y 267/327/297), so rows are sorted by their own `y`.
//!
//! **Two deliberate deviations (ADR-0009).** The strip is docked to the right edge:
//! the authored root spans x 702..1026, two units past a 1024-wide canvas, so that
//! number cannot be used literally and the original must place it at runtime. It is
//! not alone: 3 of the 42 descriptors in the player's `res_ui` overrun 1024
//! (`worldmapguide.2dt` reaches 1146), which is why this reads as "authored against
//! a wider canvas" rather than as a typo. And the strip shows the first quests that
//! the player has. The original shows those with a check mark in the quest window,
//! which ours does not have.
//!
//! The id-121 row authors its static one unit further left than the other two
//! (+65 against +66) — hand-authoring jitter, carried as authored, named here so
//! it is not mistaken for a transcription slip.

use std::collections::HashSet;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::character_data::{ActiveQuest, QuestObjective, OBJECTIVE_OPEN};
use sro_layout::tree::{Art, LayoutDoc, LayoutNode};

use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::layer;
use crate::plugins::hud::layout::spawn_node;
use crate::plugins::hud::quest::model::{objective_line, quest_title, QuestJournal};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::scenes::SceneState;

/// `media://` + the descriptor's own path, like every other `.2dt` consumer.
const DESCRIPTOR: &str = "media://res_ui/questminilist.2dt";
/// The row static is 16 units tall; 9 is the size the other descriptor-driven
/// rows use for a one-line caption (`hud::free_pvp`).
const LABEL_FONT: f32 = 9.0;
const FOLD_BUTTON: i32 = 56;
const TITLE: i32 = 57;
/// The button of a folded row. The descriptor has the other one.
const UNFOLD_ART: &str = "interface\\quest\\qst_list_open_button.ddj";
/// Between the title and the first line, and under the last [F OpenVSRO, e404152d5].
const LINES_GAP: i32 = 6;
const BOTTOM_GAP: i32 = 10;
/// An objective on the way and one that is done, ARGB [F OpenVSRO, e404152d5].
const OPEN_COLOR: u32 = 0xFFEF_DAA4;
const DONE_COLOR: u32 = 0xFFFF_9C68;

/// The quests of which the player folded the lines away, by `ref_id`.
#[derive(Resource, Default, Debug)]
pub struct FoldedQuests(pub HashSet<u32>);

#[derive(Component)]
struct QuestStrip;

/// Holds the descriptor handle so the strip can rebuild when the asset lands.
#[derive(Resource)]
struct QuestStripDescriptor(Handle<TwoDtAsset>);

/// The lines under the title of a quest with their colours: one for each objective
/// that has one in the quest window.
fn objective_lines<'a>(
    quest: &ActiveQuest,
    speech: impl Fn(&str) -> Option<&'a str>,
    ui_strings: &ClientUiStrings,
) -> Vec<(String, u32)> {
    let line = |objective: &QuestObjective| {
        let (key, fallback, color) = match objective.state {
            OBJECTIVE_OPEN => ("UIIT_STT_QUEST_ING", "On", OPEN_COLOR),
            _ => ("UIIT_STT_QUEST_END", "Done", DONE_COLOR),
        };
        let text = objective_line(objective, &speech)?;
        let state = ui_strings.get_or(key, fallback);
        Some((format!("[{state}] {text}"), color))
    };
    quest.objectives.iter().filter_map(line).collect()
}

/// A row of the descriptor with a quest in it, `top` units down the strip. Without
/// `lines` it is folded.
fn filled(
    row: &LayoutNode,
    top: i32,
    title: String,
    lines: Option<Vec<(String, u32)>>,
) -> LayoutNode {
    let mut row = row.clone();
    row.rect.y = top;
    let mut under = Vec::new();
    for part in &mut row.children {
        match (part.id, &lines) {
            (FOLD_BUTTON, None) => part.art = Art::Image(UNFOLD_ART.to_owned()),
            (TITLE, lines) => {
                for (n, (text, color)) in (1..).zip(lines.iter().flatten()) {
                    let mut line = part.clone();
                    line.rect.y += n * part.rect.h + LINES_GAP;
                    line.font_color = *color;
                    line.text_key = Some(text.clone());
                    row.rect.h += part.rect.h;
                    under.push(line);
                }
                part.text_key = Some(title.clone());
            }
            _ => {}
        }
    }
    if lines.is_some() {
        row.rect.h += BOTTOM_GAP;
    }
    row.children.extend(under);
    row
}

fn load_descriptor(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(QuestStripDescriptor(asset_server.load(DESCRIPTOR)));
}

#[allow(clippy::too_many_arguments)]
fn rebuild_quest_strip(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    descriptors: Res<Assets<TwoDtAsset>>,
    handle: Option<Res<QuestStripDescriptor>>,
    folded: Res<FoldedQuests>,
    journal: Res<QuestJournal>,
    tables: Res<Tables>,
    strips: Query<Entity, With<QuestStrip>>,
    cameras: Query<Entity, With<Camera2d>>,
) {
    let changed = journal.is_changed() || folded.is_changed() || descriptors.is_changed();
    if !changed {
        return;
    }
    for strip in strips.iter() {
        commands.entity(strip).despawn();
    }
    let active = journal.active.as_deref().unwrap_or_default();
    if active.is_empty() {
        return;
    }
    let (Some(handle), Ok(camera)) = (handle, cameras.single()) else {
        return;
    };
    // Without the descriptor there is no strip: the layout is the data's and we
    // carry no transcribed fallback of it.
    let Some(descriptor) = descriptors.get(&handle.0) else {
        return;
    };
    let layout = match LayoutDoc::from_2dt(DESCRIPTOR, descriptor) {
        Ok(layout) => layout,
        Err(error) => {
            error!("{DESCRIPTOR}: {error}");
            return;
        }
    };
    let window = &layout.windows[0];
    let mut rows: Vec<&LayoutNode> = window.root[0].children.iter().collect();
    rows.sort_by_key(|row| row.rect.y);

    let s = hud_scale();
    let ui_strings = &tables.ui_strings;
    let speech = |key: &str| tables.speech_text.get(key);
    let font = TextFont {
        font: fonts.nine.clone().into(),
        font_size: FontSize::Px(LABEL_FONT),
        ..default()
    };
    let strip = commands
        .spawn((
            QuestStrip,
            Name::from("Quest Strip"),
            Node {
                position_type: PositionType::Absolute,
                right: Val::ZERO,
                top: Val::Px(window.rect.y as f32 * s),
                width: Val::Px(window.rect.w as f32 * s),
                ..default()
            },
            Pickable::IGNORE,
            layer::STANDING,
            UiTargetCamera(camera),
        ))
        .id();

    let spawn = |commands: &mut Commands, part: &LayoutNode, parent| {
        spawn_node(commands, &asset_server, ui_strings, &font, part, parent, s).0
    };
    let mut top = 0;
    for (row, quest) in rows.into_iter().zip(active) {
        let ref_id = quest.ref_id;
        let title = quest_title(tables.quest_table.table(), speech, ref_id);
        let unfolded = !folded.0.contains(&ref_id);
        let lines = unfolded.then(|| objective_lines(quest, speech, ui_strings));
        let row = filled(row, top, title, lines);
        top += row.rect.h;
        let slot = spawn(&mut commands, &row, strip);
        for part in &row.children {
            let entity = spawn(&mut commands, part, slot);
            if part.id == FOLD_BUTTON {
                commands
                    .entity(entity)
                    .insert((Button, Hovered::default(), Pickable::default()))
                    .observe(move |_: On<Activate>, mut folded: ResMut<FoldedQuests>| {
                        if !folded.0.remove(&ref_id) {
                            folded.0.insert(ref_id);
                        }
                    });
            }
        }
    }
}

fn cleanup_quest_strip(
    mut commands: Commands,
    strips: Query<Entity, With<QuestStrip>>,
    mut folded: ResMut<FoldedQuests>,
) {
    for strip in strips.iter() {
        commands.entity(strip).despawn();
    }
    folded.0.clear();
}

pub struct QuestStripPlugin;

impl Plugin for QuestStripPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FoldedQuests>()
            .add_systems(OnEnter(SceneState::GameWorld), load_descriptor)
            .add_systems(OnExit(SceneState::GameWorld), cleanup_quest_strip)
            .add_systems(
                Update,
                rebuild_quest_strip.run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::window_smoke::hud_app;
    use packets::agent::character_data::OBJECTIVE_DONE;
    use sro_layout::tree::{CtlKey, IRect};

    /// A record with nothing but its id: `quest_type` 0 sets none of the block bits
    /// (`character_data::QUEST_HAS_*`).
    fn quest(ref_id: u32) -> ActiveQuest {
        ActiveQuest {
            ref_id,
            achievements: 0,
            auto_share_required: 0,
            quest_type: 0,
            time_remain: None,
            state: Some(1),
            objectives: Vec::new(),
            target_npcs: Vec::new(),
        }
    }

    /// One objective of a record, `tasks` being its counters.
    fn objective(state: u8, tasks: &[u32]) -> QuestObjective {
        QuestObjective {
            id: 1,
            state,
            name: "SN_CON_QNO_CH_GENARAL_1_01".to_string(),
            counted: true,
            tasks: tasks.to_vec(),
        }
    }

    /// The objective with two counters has no line in the quest window either.
    #[test]
    fn an_objective_keeps_its_line_when_it_is_done() {
        let quest = ActiveQuest {
            objectives: vec![
                objective(OBJECTIVE_OPEN, &[3, 4]),
                objective(OBJECTIVE_OPEN, &[5]),
                objective(OBJECTIVE_DONE, &[10]),
            ],
            ..quest(57)
        };
        let speech = |_: &str| Some("Hunt 10 wolves (%d)");
        assert_eq!(
            objective_lines(&quest, speech, &ClientUiStrings::default()),
            [
                ("[On] Hunt 10 wolves (5)".to_owned(), OPEN_COLOR),
                ("[Done] Hunt 10 wolves (10)".to_owned(), DONE_COLOR),
            ]
        );
    }

    fn part(id: i32, y: i32, h: i32, children: Vec<LayoutNode>) -> LayoutNode {
        LayoutNode {
            key: CtlKey(String::new()),
            name: String::new(),
            id,
            class: String::new(),
            rect: IRect { x: 0, y, w: 0, h },
            client_rect: IRect::default(),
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

    /// The sizes are those of the descriptor.
    #[test]
    fn a_row_grows_with_its_lines_and_folds_to_its_title() {
        let button = part(FOLD_BUTTON, 8, 12, Vec::new());
        let row = part(115, 0, 30, vec![button, part(TITLE, 7, 16, Vec::new())]);
        let lines = ["[On] Wolves", "[Done] Weasels"].map(|text| (text.to_owned(), OPEN_COLOR));

        let open = filled(&row, 60, "Hunt".to_owned(), Some(lines.to_vec()));
        let parts = open.children.iter();
        let parts: Vec<_> = parts.map(|p| (p.rect.y, p.text_key.as_deref())).collect();
        let expected = [
            (8, None),
            (7, Some("Hunt")),
            (29, Some("[On] Wolves")),
            (45, Some("[Done] Weasels")),
        ];
        assert_eq!(parts, expected);
        assert_eq!((open.rect.y, open.rect.h), (60, 72));

        let folded = filled(&row, 60, "Hunt".to_owned(), None);
        assert_eq!(folded.children.len(), 2);
        assert_eq!(folded.children[0].art, Art::Image(UNFOLD_ART.to_owned()));
        assert_eq!((folded.rect.y, folded.rect.h), (60, 30));
    }

    /// The strip follows the journal, not the character record: a change to
    /// the journal redraws it with no `CharacterInfo` anywhere. The proof is a
    /// strip left over from before, which only a redraw tears down. That needs
    /// no descriptor; with none loaded, nothing new is drawn.
    #[test]
    fn a_journal_change_redraws_the_strip() {
        let mut app = hud_app();
        // The first frames draw once for everything that is new; a quiet one
        // does not draw.
        for _ in 0..2 {
            app.update();
        }
        let old = app.world_mut().spawn(QuestStrip).id();
        app.update();
        assert!(
            app.world().get_entity(old).is_ok(),
            "nothing changed, yet the strip was redrawn"
        );

        app.world_mut().resource_mut::<QuestJournal>().active = Some(vec![quest(57)]);
        app.update();
        assert!(
            app.world().get_entity(old).is_err(),
            "the journal changed, yet the strip stayed"
        );
    }
}
