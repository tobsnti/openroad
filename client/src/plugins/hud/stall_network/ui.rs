//! The window of the stall network, the original's `CNIFStallNetwork` `[F OpenVSRO, e404152d5:
//! CNIFStallNetwork::OnBindControls, ::RefreshPage, ::ShowSellerInfo,
//! CNIFStallNetworkSlot::SetEntry]`.
//!
//! It is built once, when it opens. After that only words, pictures and what shows are written.

use bevy::input_focus::InputFocus;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use packets::agent::character_data::ItemTypeData;
use packets::agent::stall_network::NetworkGood;
use sro_layout::tree::LayoutDoc;

use super::model::StallNetwork;
use super::purchase::Asked;
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::chat::input::prefill_whisper_input;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::chat::ui::ChatInputBox;
use crate::plugins::hud::combo_box::ComboBox;
use crate::plugins::hud::consignment::ui::{
    add_lit_plates, button, enable, gold, icon, name, shown_if, small_font, Rest, LIT_PLATE,
};
use crate::plugins::hud::game_window::spawn_game_window;
use crate::plugins::hud::gold_amount::{format_thousands, gold_color};
use crate::plugins::hud::layout::spawn_node;
use crate::plugins::hud::market_search::{spawn_field, Field, Picked, SEARCH_REST};
use crate::plugins::hud::page_strip::{PageStrip, TurnTo};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::stall::model::StallState;
use crate::plugins::hud::storage::model::HoverTeller;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::inventory::{is_repairable, Inventory};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

const LAYOUT: &str = "media://res_ui/stallnetwork.2dt";
/// What the frame of the window leaves of the 662 x 561 in the file.
const CONTENT_SIZE: (f32, f32) = (638.0, 509.0);
const NOT_REPAIRABLE: Color = Color::srgb_u8(0xFF, 0x4A, 0x4A);

// The numbers of the controls in the file.
const SEARCH: i32 = 4;
/// The fields for the kind of item, its part and its grade.
const FIELDS: [i32; 3] = [6, 7, 8];
const SELLER_LABEL: i32 = 13;
const SELLER: i32 = 14;
const PAGES: i32 = 16;
const WHISPER: i32 = 17;
const BUY: i32 = 18;
const GOLD: i32 = 22;
const ROWS: [i32; 15] = [
    120, 129, 137, 145, 154, 162, 170, 178, 186, 194, 202, 210, 218, 226, 234,
];
const PLATE: i32 = 121;
const PICTURE: i32 = 124;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Number,
    Level,
    Name,
    Pieces,
    Price,
}

/// With the number of the head, and that of the cell in each row. The head of the pictures orders
/// nothing.
const COLUMNS: [(Column, i32, i32); 5] = [
    (Column::Number, 1397, 122),
    (Column::Level, 1398, 123),
    (Column::Name, 1393, 125),
    (Column::Pieces, 1394, 126),
    (Column::Price, 1395, 127),
];

#[derive(Component)]
pub struct StallNetworkWindow;

#[derive(Component)]
pub struct Row(usize);

#[derive(Component)]
pub struct LitPlate(usize);

#[derive(Component)]
pub struct Picture(usize);

#[derive(Component)]
pub struct Cell(usize, Column);

/// The player orders the page by it.
#[derive(Component)]
pub struct Head(Column);

#[derive(Component)]
pub struct FoundPages;

#[derive(Component)]
pub struct AboutSeller;

/// A button for the chosen good.
#[derive(Component, PartialEq)]
pub enum ForChosen {
    Whisper,
    Buy,
}

/// Words that are not in a row.
#[derive(Component)]
pub enum Note {
    Seller,
    /// The gold in the bag.
    Gold,
}

/// The goods of the page that shows, in the order of its rows, each with its place in the page.
fn rows<'a>(state: &'a StallNetwork, tables: &Tables) -> Vec<(usize, &'a NetworkGood)> {
    let mut rows: Vec<_> = state.search.shown().iter().enumerate().collect();
    if let Some((column, falls)) = state.order {
        match column {
            Column::Number => {}
            Column::Level => rows.sort_by_key(|(_, good)| good.level),
            Column::Name => rows.sort_by_cached_key(|(_, good)| name(tables, good.item.ref_id)),
            Column::Pieces => rows.sort_by_key(|(_, good)| good.pieces),
            Column::Price => rows.sort_by_key(|(_, good)| good.price),
        }
        if falls {
            rows.reverse();
        }
    }
    rows
}

#[allow(clippy::too_many_arguments)]
pub fn sync_window(
    state: Res<StallNetwork>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    files: Res<Assets<TwoDtAsset>>,
    mut file: Local<Option<Handle<TwoDtAsset>>>,
    cameras: Query<Entity, With<Camera2d>>,
    windows: Query<Entity, With<StallNetworkWindow>>,
    mut commands: Commands,
) {
    if !state.open {
        for window in &windows {
            commands.entity(window).despawn();
        }
        return;
    }
    let file = file.get_or_insert_with(|| asset_server.load(LAYOUT));
    let (true, Some(file), Some(camera)) =
        (windows.is_empty(), files.get(&*file), cameras.iter().next())
    else {
        return;
    };
    let layout = LayoutDoc::from_2dt(LAYOUT, file);
    let Ok(mut layout) = layout.inspect_err(|error| error_once!("{LAYOUT}: {error}")) else {
        return;
    };
    let (s, strings) = (hud_scale(), &tables.ui_strings);
    let window = spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        strings.get_or("UIIT_STT_WARENETWORK_TITLE", "Stall network"),
        CONTENT_SIZE,
        (0.0, 0.0),
        s,
    );
    commands.entity(window.root).insert((
        StallNetworkWindow,
        Stand::Middle,
        DespawnOnExit(SceneState::GameWorld),
    ));
    commands
        .entity(window.expect_close_button())
        .observe(|_: On<Activate>, mut state: ResMut<StallNetwork>| state.open = false);

    let mut parts = std::mem::take(&mut layout.windows[0].root[0].children);
    add_lit_plates(&mut parts, PLATE);
    let font = TextFont::from(fonts.nine.clone());
    // The file counts from the corner of the window, not from its content.
    let mut open = vec![(window.root, None, &parts)];
    while let Some((parent, row, parts)) = open.pop() {
        for part in parts {
            let (control, text) = spawn_node(
                &mut commands,
                &asset_server,
                strings,
                &font,
                part,
                parent,
                s,
            );
            match row {
                Some(row) => bind_in_row(&mut commands, row, part.id, control, text),
                None => bind(&mut commands, &asset_server, &font, part.id, control, text),
            }
            let row = row.or(ROWS.iter().position(|&id| id == part.id));
            open.push((control, row, &part.children));
        }
    }
}

/// Tell the control with this `number` what it does.
fn bind(
    commands: &mut Commands,
    asset_server: &AssetServer,
    font: &TextFont,
    number: i32,
    control: Entity,
    text: Option<Entity>,
) {
    let mut entity = commands.entity(control);
    match number {
        SEARCH => {
            entity.insert(button()).observe(on_search);
        }
        PAGES => {
            entity
                .insert((FoundPages, PageStrip::default()))
                .observe(on_turn);
        }
        WHISPER => {
            entity
                .insert((ForChosen::Whisper, button()))
                .observe(on_whisper);
        }
        BUY => {
            entity.insert((ForChosen::Buy, button())).observe(on_buy);
        }
        SELLER_LABEL | SELLER => {
            entity.insert((AboutSeller, Visibility::Hidden));
        }
        _ => {}
    }
    if let Some((column, ..)) = COLUMNS.iter().find(|(_, head, _)| *head == number) {
        entity.insert((Head(*column), button())).observe(on_head);
    }
    if let Some(row) = ROWS.iter().position(|&id| id == number) {
        entity.insert((Row(row), button())).observe(on_row);
    }
    match (number, text) {
        (SELLER, Some(text)) => {
            commands.entity(text).insert(Note::Seller);
        }
        (GOLD, Some(text)) => {
            commands.entity(text).insert(Note::Gold);
        }
        _ => {}
    }
    if let Some(place) = FIELDS.iter().position(|&id| id == number) {
        let font = small_font(font);
        spawn_field::<StallNetworkWindow>(commands, asset_server, font, control, place);
    }
}

fn bind_in_row(
    commands: &mut Commands,
    row: usize,
    number: i32,
    control: Entity,
    text: Option<Entity>,
) {
    let mut entity = commands.entity(control);
    match number {
        LIT_PLATE => {
            entity.insert((LitPlate(row), Visibility::Hidden));
        }
        PICTURE => {
            entity.insert((
                Picture(row),
                ImageNode::default(),
                Hovered::default(),
                Pickable::default(),
                Visibility::Hidden,
            ));
        }
        _ => {}
    }
    let column = COLUMNS.iter().find(|(_, _, cell)| *cell == number);
    if let (Some((column, ..)), Some(text)) = (column, text) {
        commands.entity(text).insert(Cell(row, *column));
    }
}

fn on_search(
    activate: On<Activate>,
    fields: Query<(&Field<StallNetworkWindow>, &ComboBox)>,
    tables: Res<Tables>,
    mut state: ResMut<StallNetwork>,
    mut commands: Commands,
) {
    if let Some((kind, grade)) = Picked::of(fields.iter()).wanted(&tables) {
        state.look_for(kind, grade);
        let rest = Rest::seconds(SEARCH_REST);
        commands.entity(activate.entity).insert(rest);
    }
}

fn on_turn(turn: On<TurnTo>, mut state: ResMut<StallNetwork>) {
    state.turn_to(turn.page);
}

/// The next click on the same head turns the order round.
fn on_head(activate: On<Activate>, heads: Query<&Head>, mut state: ResMut<StallNetwork>) {
    if let Ok(&Head(column)) = heads.get(activate.entity) {
        let falls = state.order == Some((column, false));
        state.order = Some((column, falls));
    }
}

/// A click on an empty row takes the choice back.
fn on_row(
    activate: On<Activate>,
    controls: Query<&Row>,
    tables: Res<Tables>,
    mut state: ResMut<StallNetwork>,
) {
    if let Ok(&Row(row)) = controls.get(activate.entity) {
        let clicked = rows(&state, &tables).get(row).map(|(_, good)| good.item_id);
        state.chosen = clicked;
    }
}

fn on_whisper(
    _: On<Activate>,
    state: Res<StallNetwork>,
    mut focus: ResMut<InputFocus>,
    mut chat: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) {
    if let Some(good) = state.chosen_good() {
        prefill_whisper_input(&good.seller, &mut focus, &mut chat, &mut input);
    }
}

fn on_buy(_: On<Activate>, state: Res<StallNetwork>, mut asked: ResMut<Asked>) {
    asked.0 = state.chosen_good().cloned();
}

pub fn write_rows(
    state: Res<StallNetwork>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    windows: Query<(), Added<StallNetworkWindow>>,
    mut cells: Query<(&Cell, &mut Text, &mut TextColor)>,
    mut plates: Query<(&LitPlate, &mut Visibility), Without<Picture>>,
    mut pictures: Query<(&Picture, &mut ImageNode, &mut Visibility)>,
) {
    if !state.is_changed() && windows.is_empty() {
        return;
    }
    let rows = rows(&state, &tables);
    let before = usize::from(state.search.page) * ROWS.len();
    for (Cell(row, column), mut text, mut color) in &mut cells {
        let Some((at, good)) = rows.get(*row) else {
            text.0.clear();
            continue;
        };
        text.0 = match column {
            Column::Number => (before + at + 1).to_string(),
            Column::Level => good.level.to_string(),
            Column::Name => name(&tables, good.item.ref_id),
            Column::Pieces => good.pieces.to_string(),
            Column::Price => format_thousands(good.price),
        };
        match column {
            Column::Name => color.0 = name_color(good, &tables),
            Column::Price => color.0 = gold_color(good.price),
            Column::Number | Column::Level | Column::Pieces => {}
        }
    }
    for (LitPlate(row), mut visibility) in &mut plates {
        let good = rows.get(*row).map(|(_, good)| good.item_id);
        visibility.set_if_neq(shown_if(good.is_some() && good == state.chosen));
    }
    for (Picture(row), mut image, mut visibility) in &mut pictures {
        let good = rows.get(*row);
        let icon = good.and_then(|(_, good)| icon(&tables, good.item.ref_id));
        visibility.set_if_neq(shown_if(icon.is_some()));
        if let Some(icon) = icon {
            image.image = asset_server.load(icon);
        }
    }
}

fn name_color(good: &NetworkGood, tables: &Tables) -> Color {
    match &good.item.data {
        ItemTypeData::Equipment(of) if !is_repairable(of, &tables.magic_options) => NOT_REPAIRABLE,
        _ => Color::WHITE,
    }
}

/// What the window shows besides its rows. Who has a stall open cannot buy.
#[allow(clippy::too_many_arguments)]
pub fn write_rest(
    state: Res<StallNetwork>,
    stall: Res<StallState>,
    tables: Res<Tables>,
    bags: Query<Ref<Inventory>, With<Player>>,
    windows: Query<(), Added<StallNetworkWindow>>,
    mut strips: Query<&mut PageStrip, With<FoundPages>>,
    buttons: Query<(Entity, &ForChosen)>,
    mut about_seller: Query<&mut Visibility, With<AboutSeller>>,
    mut notes: Query<(&Note, &mut Text)>,
    mut commands: Commands,
) {
    let bag = bags.iter().next();
    let moved = bag.as_ref().is_some_and(|bag| bag.is_changed());
    if !(moved || state.is_changed() || stall.is_changed() || !windows.is_empty()) {
        return;
    }
    let (pages, page) = (state.search.pages, state.search.page);
    for mut strip in &mut strips {
        strip.set_if_neq(PageStrip { pages, page });
    }
    let good = state.chosen_good();
    for (button, what) in &buttons {
        let allowed = *what == ForChosen::Whisper || !stall.open;
        enable(&mut commands, button, good.is_some() && allowed);
    }
    for mut visibility in &mut about_seller {
        visibility.set_if_neq(shown_if(good.is_some()));
    }
    for (note, mut text) in &mut notes {
        text.0 = match note {
            Note::Seller => good.map(|good| good.seller.clone()).unwrap_or_default(),
            Note::Gold => gold(&tables, bag.as_ref().map_or(0, |bag| bag.gold)),
        };
    }
}

/// Tell the tooltip which good is under the pointer.
pub fn point_at_good(
    state: Res<StallNetwork>,
    tables: Res<Tables>,
    pictures: Query<(&Picture, &Hovered)>,
    mut tooltip: HoverTeller,
) {
    let pointed = pictures.iter().find(|(_, hovered)| hovered.get());
    let row = pointed.and_then(|(Picture(row), _)| rows(&state, &tables).get(*row).copied());
    tooltip.tell(row.map(|(_, good)| &good.item));
}

#[cfg(test)]
mod tests {
    use super::super::model::tests::good;
    use super::*;
    use crate::plugins::hud::game_window::outer_size;

    #[test]
    fn the_window_is_as_large_as_in_the_file() {
        assert_eq!(outer_size(CONTENT_SIZE), (662.0, 561.0));
    }

    fn page(goods: Vec<NetworkGood>) -> StallNetwork {
        let mut state = StallNetwork::default();
        state.look_for(33, 7);
        state.search.next_inquiry().expect("a question");
        state.search.answered(Some(1), goods);
        state
    }

    /// `[F OpenVSRO, e404152d5: CNIFStallNetwork::SortEntries]`
    #[test]
    fn a_head_orders_the_page_and_a_second_click_turns_it_round() {
        let mut world = World::new();
        world.init_resource::<Tables>();
        world.insert_resource(page(vec![good(1, 300), good(2, 100), good(3, 200)]));
        let head = world.spawn(Head(Column::Price)).observe(on_head).id();
        let mut places = |clicked: bool| {
            if clicked {
                world.trigger(Activate { entity: head });
            }
            let (state, tables) = (world.resource::<StallNetwork>(), world.resource::<Tables>());
            let rows = rows(state, tables);
            rows.iter().map(|(at, _)| *at).collect::<Vec<_>>()
        };
        assert_eq!(places(false), [0, 1, 2]);
        assert_eq!(places(true), [1, 2, 0]);
        assert_eq!(places(true), [0, 2, 1]);
        assert_eq!(places(true), [1, 2, 0]);
    }

    /// `[F OpenVSRO, e404152d5: CNIFStallNetwork::OnRowClicked]`
    #[test]
    fn a_click_chooses_the_good_in_that_row_and_an_empty_row_takes_it_back() {
        let mut world = World::new();
        world.init_resource::<Tables>();
        let mut state = page(vec![good(1, 300), good(2, 100)]);
        state.order = Some((Column::Price, false));
        world.insert_resource(state);
        let mut chosen_by = |row| {
            let entity = world.spawn(Row(row)).observe(on_row).id();
            world.trigger(Activate { entity });
            world.resource::<StallNetwork>().chosen
        };
        assert_eq!(chosen_by(0), Some(2));
        assert_eq!(chosen_by(1), Some(1));
        assert_eq!(chosen_by(2), None);
    }
}
