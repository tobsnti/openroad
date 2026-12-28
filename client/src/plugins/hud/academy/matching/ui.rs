//! The window of the board where academies look for members.
//!
//! `ifmentormatch.txt` says where its parts are, `ifmentormatchslot.txt` what a row has, and
//! `ifpartyjoinprogress.txt` what shows while a leader has not answered yet. All are read from the
//! player's own files. The entry of the player who leads an academy stays in the first row, and the
//! others scroll below it [F OpenVSRO, e404152d5].
//!
//! **Stated deviations (ADR 0009).** The buttons to join and to whisper wait until a row is picked.
//! Those of the original can be pressed before that and do nothing. And each press on the head of
//! the names turns their order around, as on the other heads; the original's rises every time.

use bevy::ecs::system::SystemParam;
use bevy::input_focus::InputFocus;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::{InteractionDisabled, ScrollPosition};
use bevy::ui_widgets::{Activate, Button, TextInput};
use sro_ui::gauge::Gauge;
use sro_ui::tooltip::{Tooltip, TooltipSource};

use packets::agent::academy_match::{
    AcademyMatchDeleteRequest, AcademyMatchJoinRequest, AcademyMatchListRequest,
    ACADEMY_SEEKS_APPRENTICES, ACADEMY_SEEKS_GUARDIANS,
};

use super::boxes::open_entry_box;
use super::model::{has_room, Column, Entry, Matching, Search, ANSWER_TIME};
use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::error_text::Shown;
use crate::plugins::hud::academy::ROOM;
use crate::plugins::hud::chat::input::prefill_whisper_input;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::chat::ui::ChatInputBox;
use crate::plugins::hud::combo_box::{spawn_combo_box, ComboBox};
use crate::plugins::hud::community::page::{
    is_european, spawn_row, spawn_tree, text_font, ROW_PITCH,
};
use crate::plugins::hud::consignment::ui::{enable, Rest};
use crate::plugins::hud::game_window::{spawn_game_window_with, GameWindowStyle, WindowGeometry};
use crate::plugins::hud::layout::HudLayouts;
use crate::plugins::hud::modal_dialog::{plate_node, spawn_modal_frame, Area, BoxBuilder};
use crate::plugins::hud::page_spin::PageSpin;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::academy::AcademyRoster;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::textdata::{plain_text, Tables};
use crate::scenes::SceneState;

pub(super) const WINDOW_FILE: &str = "ifmentormatch.txt";
pub(super) const ROW_FILE: &str = "ifmentormatchslot.txt";
pub(super) const WAIT_FILE: &str = "ifpartyjoinprogress.txt";

/// `GDR_MENTOR_MATCH` in `ginterface.txt`.
const SIZE: (f32, f32) = (785.0, 480.0);
/// All rows, and the way of the thumb of their bar in them.
const LIST: Area = (28.0, 144.0, 715.0, 277.0);
const BAR: Area = (715.0, 15.0, 15.0, 232.0);
const ROWS: usize = 12;
/// Where the player writes whose academy it looks for, and how long that name can be.
const LEADER_FIELD: Area = (103.0, 78.0, 82.0, 14.0);
const LONGEST_NAME: usize = 12;
/// In the middle of the window, as large as `GDR_MENTORMATCH_JOIN_PROGRESS`.
const WAIT: Area = (210.0, 165.0, 365.0, 149.0);

/// The page between its arrows.
const PAGE: i32 = 25;
/// The other controls that a press does something on.
const BUTTONS: [(i32, BoardButton); 14] = [
    (15, BoardButton::Join),
    (16, BoardButton::Whisper),
    (18, BoardButton::Write),
    (19, BoardButton::Change),
    (20, BoardButton::Delete),
    (55, BoardButton::Search),
    (56, BoardButton::Refresh),
    (60, BoardButton::SortBy(Column::Number)),
    (61, BoardButton::SortBy(Column::Level)),
    (62, BoardButton::SortBy(Column::Race)),
    (63, BoardButton::SortBy(Column::Leader)),
    (65, BoardButton::SortBy(Column::Graduates)),
    (66, BoardButton::SortBy(Column::Members)),
    (67, BoardButton::SortBy(Column::HonorRank)),
];
/// The fields to choose in, and their sizes.
const CHOICES: [(i32, Choice, (f32, f32)); 2] = [
    (45, Choice::HonorRank, (74.0, 20.0)),
    (46, Choice::Seeks, (106.0, 20.0)),
];

/// The cells of a row, by `ID`. The plate has one too, which `spawn_row` draws.
const ROW_PLATE: i32 = 5;
const NUMBER: i32 = 10;
const LEVEL: i32 = 11;
const RACE: i32 = 12;
const LEADER: i32 = 13;
const TITLE: i32 = 14;
const GRADUATES: i32 = 15;
const MEMBERS: i32 = 16;
const HONOR_MARK: i32 = 17;
const HONOR_RANK: i32 = 18;

/// And of the box that shows while the player waits.
const WAIT_TEXT: i32 = 5;
const WAIT_BAR: i32 = 11;

const OWN_ROW: Color = Color::srgb(135.0 / 255.0, 233.0 / 255.0, 1.0);

/// From this level on a character can lead an academy, and can no longer join one.
const LEADS_FROM: u8 = 60;
const HONOR_RANKS: u8 = 5;
/// How long the button rests that reads the board again.
const REFRESH_REST: u64 = 2;

const NOT_FOUND: Row = Row(
    Shown::Line,
    "UIIT_STT_TC_MACHING_REFERENCE_ERROR",
    "No Academy has been found that matches the search condition.",
);

const WAITS: (&str, &str) = (
    "UIIT_MSG_TC_JOIN_ERROR_DUPLE",
    "Registration is in process.",
);

/// On the root of the window, with the scale it was built with.
#[derive(Component)]
pub struct MatchingWindow {
    content: Entity,
    scale: f32,
}

/// What a press on the window does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardButton {
    Join,
    Whisper,
    Write,
    Change,
    Delete,
    Search,
    Refresh,
    SortBy(Column),
    Pick(Option<u32>),
}

/// On the page that [`BoardButton::Refresh`] reads.
#[derive(Component)]
pub struct BoardPage;

#[derive(Component)]
pub struct LeaderField;

#[derive(Component, Clone, Copy)]
pub enum Choice {
    HonorRank,
    Seeks,
}

/// Around all rows.
#[derive(Component)]
pub struct Rows;

/// The rows that scroll, by the numbers of their entries.
#[derive(Component)]
pub struct Scrolled(Vec<u32>);

/// Shows while the leader has not answered yet.
#[derive(Component)]
pub struct WaitBox {
    ends: Timer,
    bar: Option<Entity>,
}

pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [WINDOW_FILE, ROW_FILE, WAIT_FILE] {
        layouts.request(&asset_server, file);
    }
}

/// The controls that are made elsewhere: the bar of the list, the field for a name, the rows, and
/// two boxes.
fn is_left_out(control: &Element) -> bool {
    let id = control.entries.get("ID");
    matches!(id, Some(Value::Integer(26 | 47 | 70..=81 | 105 | 200)))
}

/// Opens and closes the window. It reads the first page as it opens.
pub fn show_window(
    matching: Res<Matching>,
    windows: Query<Entity, With<MatchingWindow>>,
    cameras: Query<Entity, With<Camera2d>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    out: NetOut,
    mut commands: Commands,
) {
    if !matching.open {
        for window in &windows {
            commands.entity(window).despawn();
        }
        return;
    }
    let tree = layouts.get(WINDOW_FILE, &files);
    let (true, Some(tree), Ok(camera)) = (windows.is_empty(), tree, cameras.single()) else {
        return;
    };
    out.send(AcademyMatchListRequest { page: 0 });

    let s = hud_scale();
    let text = |key: &str, english: &'static str| tables.ui_strings.get_or(key, english).to_owned();
    let window = spawn_game_window_with(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        &text("UIIT_STT_TC_MACHING_TITLE", "Guardian Matching"),
        WindowGeometry {
            outer: SIZE,
            content_at: (0.0, 0.0),
        },
        None,
        (0.0, 0.0),
        s,
        GameWindowStyle::default(),
    );
    let content = window.content;
    commands.entity(window.root).insert((
        MatchingWindow { content, scale: s },
        DespawnOnExit(SceneState::GameWorld),
        Stand::Middle,
    ));
    commands.entity(window.expect_close_button()).observe(
        |_: On<Activate>, mut matching: ResMut<Matching>| {
            if !matching.asks {
                matching.open = false;
            }
        },
    );

    let controls = tree.0.iter().flat_map(|section| &section.structs);
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &TextFont::from(fonts.two.clone()),
        controls.filter(|control| !is_left_out(control)),
        content,
        s,
    );
    for (id, button) in BUTTONS {
        if let Some(control) = parts.by_id.get(&id) {
            commands.entity(*control).insert(button).observe(on_button);
        }
    }
    if let Some(page) = parts.by_id.get(&PAGE) {
        let first = PageSpin { pages: 0, page: 0 };
        commands.entity(*page).insert((BoardPage, first));
    }
    let font = text_font(&fonts, s);
    for (id, choice, size) in CHOICES {
        let Some(&control) = parts.by_id.get(&id) else {
            continue;
        };
        let mut entries: Vec<_> = match choice {
            Choice::HonorRank => (1..=HONOR_RANKS).map(|rank| rank.to_string()).collect(),
            Choice::Seeks => vec![
                text("UIIT_STT_TC_STUDENT", "Novice apprentice"),
                text("UIIT_STT_TC_ASSISTANT_GUARDIAN", "Asst. guardian"),
            ],
        };
        let chosen = entries.len();
        entries.push(text("UIIT_CTL_PARTYMATCH_PSEARCH_OBJECTALL", "All"));
        spawn_combo_box(&mut commands, &asset_server, font.clone(), control, size);
        let choices = ComboBox { entries, chosen };
        commands.entity(control).insert((choice, choices));
    }
    commands.spawn((
        LeaderField,
        TextInput,
        EditableText {
            visible_lines: Some(1.0),
            allow_newlines: false,
            max_characters: Some(LONGEST_NAME),
            ..default()
        },
        plate_node(LEADER_FIELD),
        font,
        TextColor(Color::WHITE),
        TextCursorStyle {
            color: Color::WHITE,
            ..default()
        },
        ChildOf(content),
    ));
    commands.spawn((Rows, plate_node(LIST), ChildOf(content)));
}

/// Draws the rows anew when the board has changed, and first when the window has opened.
pub fn show_rows(
    matching: Res<Matching>,
    windows: Query<&MatchingWindow>,
    rows: Query<(Entity, Has<Children>), With<Rows>>,
    lists: Query<(&Scrolled, &ScrollPosition)>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let (Ok(window), Ok((rows, drawn))) = (windows.single(), rows.single()) else {
        return;
    };
    let Some(tree) = layouts.get(ROW_FILE, &files) else {
        return;
    };
    if drawn && !matching.is_changed() {
        return;
    }
    let s = window.scale;
    let font = TextFont::from(fonts.two.clone());
    let controls = tree.0.iter().flat_map(|section| &section.structs);
    let controls = controls
        .filter(|control| control.entries.get("ID") != Some(&Value::Integer(ROW_PLATE)))
        .collect::<Vec<_>>();
    let text = |key: &str, english: &'static str| tables.ui_strings.get_or(key, english).to_owned();
    let found = matching.found(|model| is_european(&tables, model));
    let numbers: Vec<_> = found.iter().map(|entry| entry.number).collect();
    let same = lists.iter().find(|(list, _)| list.0 == numbers);
    let position = same.map(|(_, position)| position.clone());
    let fixed = usize::from(matching.own.is_some());
    let top = fixed as f32 * ROW_PITCH;
    let place = (0.0, top, LIST.2, LIST.3 - top);
    let mut list = Entity::PLACEHOLDER;
    commands
        .entity(rows)
        .despawn_related::<Children>()
        .with_children(|rows| {
            list = spawn_scroll_list(rows, &asset_server, place, BAR, ROW_PITCH, s)
                .insert((Scrolled(numbers), position.unwrap_or_default()))
                .id();
        });

    let mut draw = |list: Entity, row: usize, entry: Option<&Entry>, color: Color| {
        let number = entry.map(|entry| entry.number);
        let picked = number.is_some() && number == matching.picked;
        let list = (list, LIST.2);
        let mut plate = spawn_row(&mut commands, &asset_server, list, row, picked, s);
        plate
            .insert((BoardButton::Pick(number), Button, Hovered::default()))
            .observe(on_button);
        let Some(entry) = entry else {
            return;
        };
        if let Some((key, english)) = sought(entry.seeks) {
            plate.insert(TooltipSource(Tooltip::plain(text(key, english))));
        }
        let plate = plate.id();
        let cells = spawn_tree(
            &mut commands,
            &asset_server,
            &tables.ui_strings,
            &font,
            controls.iter().copied(),
            plate,
            s,
        );
        let race = match is_european(&tables, entry.model) {
            true => text("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_EU", "EUR"),
            false => text("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_CH", "CHN"),
        };
        let level = match entry.level == entry.highest_level {
            true => entry.level.to_string(),
            false => format!("{}({})", entry.level, entry.highest_level),
        };
        let room: usize = ROOM.iter().map(|(_, room)| room).sum();
        for (id, value) in [
            (NUMBER, entry.number.to_string()),
            (LEVEL, level),
            (RACE, race),
            (LEADER, entry.leader.clone()),
            (TITLE, entry.title.clone()),
            (GRADUATES, entry.graduates.to_string()),
            (MEMBERS, format!("{}/{room}", entry.members)),
            (HONOR_RANK, format!("({})", entry.honor_rank)),
        ] {
            if let Some(cell) = cells.text_by_id.get(&id) {
                let value = (Text::new(value), TextColor(color));
                commands.entity(*cell).insert(value);
            }
        }
        if let Some(title) = cells.by_id.get(&TITLE) {
            let mut title = commands.entity(*title);
            title
                .entry::<Node>()
                .and_modify(|mut node| node.overflow = Overflow::clip_x());
        }
        if let (Some(mark), 1..) = (cells.by_id.get(&HONOR_MARK), entry.honor_rank) {
            let rank = entry.honor_rank;
            let art = format!("media://interface/ifcommon/com_honor_level_{rank}.ddj");
            let art = ImageNode::new(asset_server.load(art));
            commands.entity(*mark).insert(art);
        }
    };

    if let Some(own) = &matching.own {
        draw(rows, 0, Some(own), OWN_ROW);
    }
    for row in 0..found.len().max(ROWS - fixed) {
        draw(list, row, found.get(row).copied(), Color::WHITE);
    }
}

/// Whom an entry looks for, for the tooltip of its row.
fn sought(seeks: u8) -> Option<(&'static str, &'static str)> {
    match seeks {
        ACADEMY_SEEKS_APPRENTICES => {
            Some(("UIIT_STT_TC_STUDENT_INVITATION", "Apprentice Recruitment"))
        }
        ACADEMY_SEEKS_GUARDIANS => Some((
            "UIIT_STT_TC_SECOND_GUARDIAN_INVITATION",
            "Asst. Guardian Recruitment",
        )),
        _ => None,
    }
}

/// The arrows turn as far as the board has pages.
pub fn show_pages(matching: Res<Matching>, mut spins: Query<&mut PageSpin, With<BoardPage>>) {
    let pages = matching.pages;
    for mut spin in &mut spins {
        let page = spin.page.min(pages.saturating_sub(1));
        spin.set_if_neq(PageSpin { pages, page });
    }
}

/// Shows that the player waits, for as long as the leader has to answer.
pub fn show_wait(
    time: Res<Time>,
    mut matching: ResMut<Matching>,
    windows: Query<&MatchingWindow>,
    mut boxes: Query<(Entity, &mut WaitBox)>,
    mut bars: Query<&mut Gauge>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let Ok(&MatchingWindow { content, scale: s }) = windows.single() else {
        return;
    };
    match (matching.asks, boxes.single_mut().ok()) {
        (true, Some((_, mut wait))) => {
            let is_over = wait.ends.tick(time.delta()).is_finished();
            if let Some(mut bar) = wait.bar.and_then(|bar| bars.get_mut(bar).ok()) {
                bar.0 = wait.ends.fraction();
            }
            if is_over {
                matching.asks = false;
            }
        }
        (false, Some((wait, _))) => commands.entity(wait).despawn(),
        (false, None) => {}
        (true, None) => {
            let mut plate = commands.spawn((plate_node(WAIT), ChildOf(content)));
            plate.with_children(|plate| {
                spawn_modal_frame(plate, &asset_server, WAIT.2, WAIT.3, s);
            });
            let plate = plate.id();
            let mut bar = None;
            if let Some(tree) = layouts.get(WAIT_FILE, &files) {
                let parts = spawn_tree(
                    &mut commands,
                    &asset_server,
                    &tables.ui_strings,
                    &TextFont::from(fonts.two.clone()),
                    tree.0.iter().flat_map(|section| &section.structs),
                    plate,
                    s,
                );
                bar = parts.by_id.get(&WAIT_BAR).copied();
                if let Some(text) = parts.text_by_id.get(&WAIT_TEXT) {
                    let (key, english) = WAITS;
                    let words = plain_text(tables.ui_strings.get_or(key, english));
                    commands.entity(*text).insert(Text::new(words));
                }
            }
            let ends = Timer::new(ANSWER_TIME, TimerMode::Once);
            commands.entity(plate).insert(WaitBox { ends, bar });
        }
    }
}

/// Whether a press on the button does something now.
fn is_free(
    button: BoardButton,
    matching: &Matching,
    roster: &AcademyRoster,
    own: &PlayerVitals,
) -> bool {
    let has_entry = matching.own.is_some();
    let is_picked = matching.picked_entry().is_some();
    match button {
        BoardButton::Join => is_picked && !has_entry && !matching.asks && own.level < LEADS_FROM,
        BoardButton::Whisper => is_picked,
        BoardButton::Write => {
            let anybody = ACADEMY_SEEKS_APPRENTICES | ACADEMY_SEEKS_GUARDIANS;
            let leads = own.level >= LEADS_FROM && roster.is_led_by(&own.name);
            leads && has_room(roster, anybody) && !has_entry && !matching.asks
        }
        BoardButton::Change | BoardButton::Delete => has_entry,
        BoardButton::Search | BoardButton::Refresh => !matching.asks,
        BoardButton::SortBy(_) | BoardButton::Pick(_) => true,
    }
}

pub fn lock_buttons(
    matching: Res<Matching>,
    (roster, vitals): (Res<AcademyRoster>, Res<PlayerVitals>),
    buttons: Query<(Entity, &BoardButton, Has<InteractionDisabled>), Without<Rest>>,
    mut commands: Commands,
) {
    for (entity, button, is_locked) in &buttons {
        let is_free = is_free(*button, &matching, &roster, &vitals);
        if is_free == is_locked {
            enable(&mut commands, entity, is_free);
        }
    }
}

/// What the player looks for, in the fields above the rows.
#[derive(SystemParam)]
struct SearchFields<'w, 's> {
    leaders: Query<'w, 's, &'static EditableText, (With<LeaderField>, Without<ChatInputBox>)>,
    choices: Query<'w, 's, (&'static Choice, &'static ComboBox)>,
}

impl SearchFields<'_, '_> {
    fn read(&self) -> Search {
        let mut search = Search::default();
        for leader in &self.leaders {
            search.leader = leader.value().to_string();
        }
        for (choice, ComboBox { entries, chosen }) in &self.choices {
            // the last one takes all
            let number = (chosen + 1 < entries.len()).then_some(*chosen as u8 + 1);
            match choice {
                Choice::HonorRank => search.honor_rank = number,
                Choice::Seeks => search.seeks = number,
            }
        }
        search
    }
}

#[allow(clippy::too_many_arguments)]
fn on_button(
    press: On<Activate>,
    buttons: Query<&BoardButton>,
    pages: Query<&PageSpin, With<BoardPage>>,
    fields: SearchFields,
    mut matching: ResMut<Matching>,
    boxes: BoxBuilder,
    (mut focus, mut chat): (ResMut<InputFocus>, ResMut<ChatState>),
    mut chat_input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
    out: NetOut,
    mut news: NewsTeller,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(press.entity) else {
        return;
    };
    match *button {
        BoardButton::Join => {
            if let Some(number) = matching.picked {
                out.send(AcademyMatchJoinRequest { number });
                matching.asks = true;
            }
        }
        BoardButton::Whisper => {
            if let Some(Entry { leader, .. }) = matching.picked_entry() {
                prefill_whisper_input(leader, &mut focus, &mut chat, &mut chat_input);
            }
        }
        BoardButton::Write => open_entry_box(None, &boxes, &mut commands),
        BoardButton::Change => open_entry_box(matching.own.as_ref(), &boxes, &mut commands),
        BoardButton::Delete => {
            if let Some(&Entry { number, .. }) = matching.own.as_ref() {
                out.send(AcademyMatchDeleteRequest { number });
            }
        }
        BoardButton::Search => {
            if !matching.look_for(fields.read()) {
                news.tell(News(NOT_FOUND, Vec::new()));
            }
        }
        BoardButton::Refresh => {
            let page = pages.single().map_or(0, |spin| spin.page);
            out.send(AcademyMatchListRequest { page });
            let mut button = commands.entity(press.entity);
            button.insert(Rest::seconds(REFRESH_REST));
        }
        BoardButton::SortBy(column) => matching.sort_by(column),
        BoardButton::Pick(number) => matching.picked = number,
    }
}
