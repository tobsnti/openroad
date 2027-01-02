//! The quest window: an "In progress" / "Completed" tab pair, a scrolling
//! quest list and a detail pane.
//!
//! Idea: the original hosts Quest as one page of the MainPopup frame
//! (`GDR_MAINPOPUP 595,262,388,408`), but its page layout (`ifquest*` resinfo)
//! is not transcribed in this tree, so the *inside* of this window is an
//! openroad layout, stated as a deliberate deviation: list over detail,
//! because a 364-wide page is too narrow for two readable columns. What is
//! sourced is the frame: the content size is chosen so the shell's outer size
//! is exactly the MainPopup rect (`388 x 408`), and the window joins the
//! MainPopup exclusivity group (`hud::main_popup`) like the other pages.
//!
//! The content is rebuilt from [`QuestWindowState`] and [`QuestJournal`] on
//! change rather than patched in place — a journal is a few dozen rows and
//! changes when the player clicks, so a rebuild costs nothing noticeable and
//! keeps one code path.

use bevy::picking::events::PointerScroll;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{Overflow, ScrollPosition};
use bevy::ui_widgets::{Activate, Button};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::hud::game_window::{abs_node, spawn_game_window};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::quest::clock::TimeLeft;
use crate::plugins::hud::quest::model::{
    quest_detail, row_title, ObjectiveLine, QuestJournal, QuestTab, QuestWindowState,
};
use crate::plugins::hud::quest_reward::pay;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::scroll_bar::{turn_wheel, Lists};
use crate::plugins::hud::window_positions::{PersistedWindow, Stand};
use crate::plugins::settings::window_positions::WndPosSlot;
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// Content size whose shell is exactly the MainPopup rect: `outer_size` adds
/// 24 across and 52 down, so `364 x 356` frames to `388 x 408`.
const CONTENT_SIZE: (f32, f32) = (364.0, 356.0);

/// openroad layout (see the module note), content-local.
const TAB_W: f32 = 120.0;
const TAB_H: f32 = 24.0;
const TAB_GAP: f32 = 4.0;
const LIST_RECT: (f32, f32, f32, f32) = (0.0, 30.0, 364.0, 150.0);
const ROW_H: f32 = 18.0;
const DETAIL_RECT: (f32, f32, f32, f32) = (0.0, 186.0, 364.0, 170.0);
const DETAIL_HEADER_H: f32 = 24.0;
const PAD: f32 = 6.0;
const FONT: f32 = font_index_px(0);

const BUTTON_DDJ: &str = "media://interface/ifcommon/com_mid_button02.ddj";
const BG_TILE_E: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
const BAR02: &str = "media://interface/ifcommon/com_bar02_left.ddj";

/// The selection cue is a border as well as a tint, so it does not rely on
/// colour alone; same convention and colour as the reward picker.
const SELECTED_BORDER: Color = Color::srgb_u8(255, 226, 123);
const SELECTED_ROW_BG: Color = Color::srgba(1.0, 0.89, 0.48, 0.18);
const MUTED_TEXT: Color = Color::srgb(0.7, 0.7, 0.7);
/// The original's colour of an objective that is done [F OpenVSRO, e404152d5].
const DONE_TEXT: Color = Color::srgb_u8(255, 156, 104);

#[derive(Component)]
pub struct QuestWindowRoot;

/// The rebuilt part of the window (everything inside the shell).
#[derive(Component)]
pub struct QuestBoard;

#[derive(Component, Clone, Copy)]
pub struct QuestTabButton(pub QuestTab);

#[derive(Component, Clone, Copy)]
pub struct QuestRow(pub u32);

pub fn spawn_quest_window(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    cameras: Query<Entity, With<Camera2d>>,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(camera) = cameras.single() else {
        warn!("quest window: no 2d camera to attach to");
        return;
    };
    let window = spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        ui_strings.get_or("UIIT_STT_QUEST", "Quest"),
        CONTENT_SIZE,
        default(),
        hud_scale(),
    );
    // Hidden by `apply_quest_visibility` on its first run, like the other
    // spawn-once windows.
    commands.entity(window.root).insert((
        QuestWindowRoot,
        // a page of the main window, at the left like the character page
        // [F OpenVSRO, e404152d5]
        PersistedWindow(WndPosSlot::MainPopup),
        Stand::Left,
    ));
    let close_button = window.expect_close_button();
    commands.entity(close_button).observe(
        |_: On<Activate>, mut state: ResMut<QuestWindowState>| {
            state.open = false;
        },
    );
    // Escape closes it through that same (X) (`hud::focus`).
    commands
        .entity(window.root)
        .insert(crate::plugins::hud::focus::HudWindow { close_button });
    commands.entity(window.content).insert(QuestBoard);
}

/// Show or hide the shell to match [`QuestWindowState::open`].
pub fn apply_quest_visibility(
    state: Res<QuestWindowState>,
    mut roots: Query<&mut Node, With<QuestWindowRoot>>,
) {
    if !state.is_changed() {
        return;
    }
    let display = if state.open {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in roots.iter_mut() {
        if node.display != display {
            node.display = display;
        }
    }
}

/// Run condition: something the board draws changed. The tables arrive
/// asynchronously, so their arrival is a change too.
pub fn quest_board_needs_refresh(
    state: Res<QuestWindowState>,
    journal: Res<QuestJournal>,
    tables: Res<Tables>,
    added: Query<(), Added<QuestBoard>>,
) -> bool {
    state.is_changed() || journal.is_changed() || tables.is_changed() || !added.is_empty()
}

#[allow(clippy::too_many_arguments)]
pub fn refresh_quest_board(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    state: Res<QuestWindowState>,
    journal: Res<QuestJournal>,
    tables: Res<Tables>,
    boards: Query<Entity, With<QuestBoard>>,
) {
    let table = &tables.quest_table;
    let rewards = &tables.quest_rewards;
    let speech = &tables.speech_text;
    let s = hud_scale();
    let table = table.table();
    let lookup = |key: &str| speech.get(key);
    let font = fonts.nine.clone();
    let text = |content: String, color: Color| {
        (
            Text::new(content),
            TextFont {
                font: font.clone().into(),
                font_size: FontSize::Px(text_px(FONT, s)),
                ..default()
            },
            TextColor(color),
            Pickable::IGNORE,
        )
    };

    let ids = journal.ids(state.tab);
    // The original page's own captions are not transcribed in this tree, so
    // these labels are openroad's own rather than guessed textuisystem keys.
    let tabs = [
        (QuestTab::InProgress, "In progress".to_string()),
        (
            QuestTab::Completed,
            format!("Completed ({})", journal.completed.len()),
        ),
    ];

    for board in boards.iter() {
        commands.entity(board).despawn_related::<Children>();
        commands.entity(board).with_children(|page| {
            // --- tabs ---------------------------------------------------------
            for (index, (tab, label)) in tabs.iter().enumerate() {
                let x = index as f32 * (TAB_W + TAB_GAP);
                let selected = state.tab == *tab;
                page.spawn((
                    QuestTabButton(*tab),
                    Button,
                    Hovered::default(),
                    Node {
                        border: UiRect::all(Val::Px(1.0)),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..abs_node((x, 0.0, TAB_W, TAB_H), s)
                    },
                    BorderColor::all(if selected {
                        SELECTED_BORDER
                    } else {
                        Color::NONE
                    }),
                    stretch(&asset_server, BUTTON_DDJ),
                ))
                .observe(
                    |activate: On<Activate>,
                     tabs: Query<&QuestTabButton>,
                     mut state: ResMut<QuestWindowState>| {
                        if let Ok(QuestTabButton(tab)) = tabs.get(activate.entity) {
                            if state.tab != *tab {
                                state.tab = *tab;
                                state.selected = None;
                            }
                        }
                    },
                )
                .with_children(|button| {
                    button.spawn(text(label.clone(), Color::WHITE));
                });
            }

            // --- list ---------------------------------------------------------
            page.spawn((abs_node(LIST_RECT, s), tile(&asset_server, BG_TILE_E, s)));
            page.spawn((
                Hovered::default(),
                Node {
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    padding: UiRect::all(Val::Px(PAD * s)),
                    ..abs_node(LIST_RECT, s)
                },
                ScrollPosition::default(),
            ))
            .observe(scroll_quest_list)
            .with_children(|list| {
                if state.tab == QuestTab::InProgress && journal.active.is_none() {
                    list.spawn(text(
                        "The server's in-progress quest records could not be read.".to_string(),
                        MUTED_TEXT,
                    ));
                    return;
                }
                if ids.is_empty() {
                    list.spawn(text("No quests.".to_string(), MUTED_TEXT));
                    return;
                }
                for id in &ids {
                    let selected = state.selected == Some(*id);
                    let gap = Val::Px(4.0 * s);
                    list.spawn((
                        QuestRow(*id),
                        Button,
                        Hovered::default(),
                        Node {
                            width: Val::Percent(100.0),
                            min_height: Val::Px(ROW_H * s),
                            flex_shrink: 0.0,
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            column_gap: gap,
                            padding: UiRect::horizontal(gap),
                            border: UiRect::all(Val::Px(1.0)),
                            ..default()
                        },
                        BackgroundColor(if selected {
                            SELECTED_ROW_BG
                        } else {
                            Color::NONE
                        }),
                        BorderColor::all(if selected {
                            SELECTED_BORDER
                        } else {
                            Color::NONE
                        }),
                    ))
                    .observe(
                        |activate: On<Activate>,
                         rows: Query<&QuestRow>,
                         mut state: ResMut<QuestWindowState>| {
                            if let Ok(QuestRow(id)) = rows.get(activate.entity) {
                                state.selected = Some(*id);
                            }
                        },
                    )
                    .with_children(|row| {
                        row.spawn(text(row_title(&journal, table, lookup, *id), Color::WHITE));
                        // a long title breaks its line, the clock never does
                        let whole = Node {
                            flex_shrink: 0.0,
                            ..default()
                        };
                        let clock = text(String::new(), Color::WHITE);
                        row.spawn((TimeLeft(*id), clock, whole));
                    });
                }
            });

            // --- detail -------------------------------------------------------
            let (dx, dy, dw, dh) = DETAIL_RECT;
            page.spawn((abs_node(DETAIL_RECT, s), tile(&asset_server, BG_TILE_E, s)));
            page.spawn((
                abs_node((dx, dy, dw, DETAIL_HEADER_H), s),
                stretch(&asset_server, BAR02),
                Pickable::IGNORE,
            ));
            let Some(id) = state.selected.filter(|id| ids.contains(id)) else {
                page.spawn((
                    text("Select a quest.".to_string(), MUTED_TEXT),
                    abs_node((dx + PAD, dy + PAD, dw - 2.0 * PAD, 16.0), s),
                ));
                return;
            };
            let detail = quest_detail(
                table,
                lookup,
                |quest| rewards.values(quest),
                journal.active_quest(id),
                id,
            );
            page.spawn((
                text(detail.title.clone(), Color::WHITE),
                abs_node((dx + PAD, dy + 5.0, dw - 2.0 * PAD, 16.0), s),
            ));
            page.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(3.0 * s),
                    overflow: Overflow::clip(),
                    ..abs_node(
                        (
                            dx + PAD,
                            dy + DETAIL_HEADER_H + PAD,
                            dw - 2.0 * PAD,
                            dh - DETAIL_HEADER_H - 2.0 * PAD,
                        ),
                        s,
                    )
                },
                Pickable::IGNORE,
            ))
            .with_children(|pane| {
                for line in detail_lines(&detail, &tables.ui_strings) {
                    pane.spawn(text(line.0, line.1));
                }
            });
            if journal.active_quest(id).is_none() {
                return;
            }
            // Right of the two short lines that the pane begins with.
            let (x, y) = (dx + dw - PAD - TAB_W, dy + DETAIL_HEADER_H + PAD);
            let for_good = detail.once;
            page.spawn((
                Button,
                Hovered::default(),
                Node {
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..abs_node((x, y, TAB_W, TAB_H), s)
                },
                stretch(&asset_server, BUTTON_DDJ),
            ))
            .observe(
                move |_: On<Activate>, mut pending: ResMut<PendingPetition>| {
                    pending.0 = Some(Question::AbandonQuest {
                        quest: id,
                        for_good,
                    });
                },
            )
            .with_children(|button| {
                let label = tables
                    .ui_strings
                    .get_or("UIIT_STT_QUEST_GIVEUP", "Abandon quest");
                button.spawn(text(label.to_string(), Color::WHITE));
            });
        });
    }
}

/// The detail pane's body as `(text, colour)` lines, in reading order.
fn detail_lines(
    detail: &super::model::QuestDetail,
    ui_strings: &ClientUiStrings,
) -> Vec<(String, Color)> {
    let mut lines = Vec::new();
    if let Some(level) = detail.required_level {
        lines.push((format!("Required level: {level}"), MUTED_TEXT));
    }
    if !detail.objectives.is_empty() {
        lines.push(("Objectives".to_string(), SELECTED_BORDER));
        let done = ui_strings.get_or("UIIT_STT_QUEST_END", "Done");
        for ObjectiveLine {
            text,
            done: is_done,
        } in &detail.objectives
        {
            lines.push(match is_done {
                true => (format!("- {text}: {done}"), DONE_TEXT),
                false => (format!("- {text}"), Color::WHITE),
            });
        }
    }
    let paid = detail.reward.map(pay).unwrap_or_default();
    if !paid.is_empty() {
        lines.push(("Reward".to_string(), SELECTED_BORDER));
        let paid = paid.into_iter().map(|(key, fallback, amount)| {
            let name = ui_strings.get_or(key, fallback);
            format!("{name} {amount}")
        });
        lines.push((paid.collect::<Vec<_>>().join("   "), Color::WHITE));
    }
    if !detail.follow_ups.is_empty() {
        lines.push((next_line(&detail.follow_ups), MUTED_TEXT));
    }
    lines
}

/// The quests that come next, of which the pane has room for three. One quest
/// leads to 42.
fn next_line(titles: &[String]) -> String {
    let shown = titles.len().min(3);
    let more = if titles.len() > shown { ", ..." } else { "" };
    format!("Next: {}{more}", titles[..shown].join(", "))
}

/// The wheel moves the list, one row for each notch.
fn scroll_quest_list(mut wheel: On<PointerScroll>, mut lists: Lists) {
    turn_wheel(&mut wheel, &mut lists, ROW_H * hud_scale());
}

pub fn cleanup_quest_window(mut commands: Commands, roots: Query<Entity, With<QuestWindowRoot>>) {
    for root in roots.iter() {
        commands.entity(root).despawn();
    }
}

fn stretch(asset_server: &AssetServer, path: &str) -> ImageNode {
    ImageNode {
        image: asset_server.load(path.to_string()),
        image_mode: NodeImageMode::Stretch,
        ..default()
    }
}

fn tile(asset_server: &AssetServer, path: &str, s: f32) -> ImageNode {
    ImageNode {
        image: asset_server.load(path.to_string()),
        image_mode: NodeImageMode::Tiled {
            tile_x: true,
            tile_y: true,
            stretch_value: s,
        },
        ..default()
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::quest::QuestTable;
    use crate::assets::textdata::questreward::QuestRewardValue;
    use crate::plugins::hud::game_window::outer_size;
    use crate::plugins::hud::quest::model::QuestDetail;
    use crate::plugins::hud::window_smoke::{click, hud_app};
    use crate::plugins::textdata::ClientQuestTable;
    use packets::agent::character_data::ActiveQuest;

    /// The shell frames to exactly the authored MainPopup rect.
    #[test]
    fn the_shell_is_the_main_popup_rect() {
        assert_eq!(outer_size(CONTENT_SIZE), (388.0, 408.0));
    }

    /// Tabs, list and detail stack inside the content box without overlap.
    #[test]
    fn the_panes_fit_the_content_box() {
        assert!(2.0 * TAB_W + TAB_GAP <= CONTENT_SIZE.0);
        assert!(TAB_H < LIST_RECT.1);
        assert!(LIST_RECT.1 + LIST_RECT.3 < DETAIL_RECT.1);
        assert_eq!(DETAIL_RECT.1 + DETAIL_RECT.3, CONTENT_SIZE.1);
    }

    #[test]
    fn detail_lines_skip_what_the_quest_does_not_have() {
        let line = |text: &str, done| ObjectiveLine {
            text: text.into(),
            done,
        };
        let bare = QuestDetail {
            title: "#220".into(),
            ..default()
        };
        let strings = ClientUiStrings::default();
        assert!(detail_lines(&bare, &strings).is_empty());

        let full = QuestDetail {
            title: "t".into(),
            required_level: Some(13),
            objectives: vec![line("a", false), line("b", true)],
            follow_ups: vec!["n".into()],
            reward: Some(QuestRewardValue {
                gold: 1,
                exp: 2,
                ..default()
            }),
            ..default()
        };
        let lines = detail_lines(&full, &strings).into_iter();
        let lines: Vec<String> = lines.map(|line| line.0).collect();
        assert_eq!(
            lines,
            [
                "Required level: 13",
                "Objectives",
                "- a",
                "- b: Done",
                "Reward",
                "EXP 2   Gold 1",
                "Next: n"
            ]
        );
    }

    /// The question knows whether the quest would be gone for good.
    #[test]
    fn a_quest_in_progress_can_be_given_up() {
        let mut app = hud_app();
        for (again, tab, expected) in [
            (1, QuestTab::InProgress, Some((57, false))),
            (0, QuestTab::InProgress, Some((57, true))),
            (1, QuestTab::Completed, None),
        ] {
            let quests = "1\t57\tQNO_A\t0\t<KOR>\txxx\tx\txxx\tx\tx\tx\t";
            let keys = "\txxx".repeat(8);
            let contents = format!("QNO_A\t<KOR>\t0\txxx\t{again}{keys}\t0\txxx\txxx\t0");
            let table = QuestTable::parse(quests, &contents).unwrap();
            let runs = ActiveQuest {
                ref_id: 57,
                ..default()
            };
            let in_progress = tab == QuestTab::InProgress;
            app.insert_resource(Tables {
                quest_table: ClientQuestTable::from_table(table),
                ..default()
            })
            .insert_resource(QuestJournal {
                completed: if in_progress { vec![] } else { vec![57] },
                active: Some(if in_progress { vec![runs] } else { vec![] }),
            })
            .insert_resource(QuestWindowState {
                open: true,
                tab,
                selected: Some(57),
            });
            app.update();

            let mut labels = app.world_mut().query::<(&Text, &ChildOf)>();
            let button = labels
                .iter(app.world())
                .find(|(text, _)| text.0 == "Abandon quest")
                .map(|(_, label)| label.parent());
            if let Some(button) = button {
                click(&mut app, button);
            }
            let mut pending = app.world_mut().resource_mut::<PendingPetition>();
            let asked = pending.0.take().map(|question| match question {
                Question::AbandonQuest { quest, for_good } => (quest, for_good),
                other => panic!("{other:?}"),
            });
            assert_eq!(asked, expected);
        }
    }

    #[test]
    fn at_most_three_of_the_next_quests_are_named() {
        let titles = ["a", "b", "c", "d"].map(String::from);
        assert_eq!(next_line(&titles[..3]), "Next: a, b, c");
        assert_eq!(next_line(&titles), "Next: a, b, c, ...");
    }
}
