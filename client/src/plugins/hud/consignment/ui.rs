//! The window of the consigned goods, the original's `CNIFOpenMarket` `[F OpenVSRO, e404152d5:
//! CNIFOpenMarket::ShowSearchPage, ::ShowRegistrationPage, ::ShowBalancePage, ::SortEntries]`.
//!
//! The file lays the three pages over each other. The window is built once, when it opens. After
//! that only words, pictures and what shows are written.

use std::time::Duration;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};
use sro_layout::tree::{Art, LayoutDoc, LayoutNode};

use super::model::{now, Consignment, Fate, Line, Page, ROWS};
use super::{details, own, search};
use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::game_window::spawn_game_window;
use crate::plugins::hud::gold_amount::{format_thousands, gold_color};
use crate::plugins::hud::layout::spawn_node;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::{item_name, Tables};
use crate::scenes::SceneState;

const LAYOUT: &str = "media://res_ui/open_market_main.2dt";
/// What the frame of the window leaves of the 662 x 476 in the file.
const CONTENT_SIZE: (f32, f32) = (638.0, 424.0);
/// A `.2dt` names no font, so its words are in the usual one.
const FONT_SIZE: f32 = font_index_px(0);
/// Where the English words are too long for that.
pub const SMALL_FONT_SIZE: f32 = 9.0;

// The numbers of the controls in the file.
const TITLE: i32 = 10;
const FIRST_TAB: i32 = 94;
const PLATE: i32 = 9;
const FATE: i32 = 15;
const PICTURE: i32 = 20;
const DETAILS: i32 = 21;
/// The plate of the chosen row. It is not in the file, and lies over the usual one.
const LIT_PLATE: i32 = -1;
const LIT_PLATE_ART: &str = "interface\\ifcommon\\com_bar01select_left.ddj";

/// Where a page stands in the file.
struct Place {
    page: Page,
    title: (&'static str, &'static str),
    number: i32,
    list: i32,
    first_row: i32,
}

/// In the order of the tabs.
const PLACES: [Place; 3] = [
    Place {
        page: Page::Search,
        title: ("UIIT_STT_OPEN_MARKET_ITEM_SEARCH", "Search Items"),
        number: 191,
        list: 120,
        first_row: 100,
    },
    Place {
        page: Page::Register,
        title: ("UIIT_STT_OPEN_MARKET_ITEM_ENTER", "Register Items"),
        number: 192,
        list: 121,
        first_row: 110,
    },
    Place {
        page: Page::Settle,
        title: ("UIIT_STT_OPEN_MARKET_ITEM_CALCULATE", "Calculate Items"),
        number: 193,
        list: 140,
        first_row: 120,
    },
];

/// A sum of gold that stands in the window.
#[derive(Component, Clone, Copy)]
pub enum Amount {
    /// The gold in the bag.
    Purse,
    Deposits,
    Prices,
    SellingFees,
    SoldDeposits,
    Left,
}

/// By the numbers of the controls, from the window inward.
const AMOUNTS: [(&[i32], Amount); 7] = [
    (&[191, 22], Amount::Purse),
    (&[192, 6, 70, 25], Amount::Deposits),
    (&[192, 6, 71, 26], Amount::Purse),
    (&[193, 7, 72, 20], Amount::Prices),
    (&[193, 7, 73, 20], Amount::SellingFees),
    (&[193, 7, 74, 20], Amount::SoldDeposits),
    (&[193, 7, 75, 20], Amount::Left),
];

#[derive(Component)]
pub struct ConsignmentWindow;

#[derive(Component)]
pub struct Title;

#[derive(Component)]
pub struct Tab(Page);

#[derive(Component)]
pub struct PageRoot(Page);

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub page: Page,
    pub row: usize,
}

#[derive(Component)]
pub struct Picture(pub Row);

#[derive(Component)]
pub struct LitPlate(Row);

#[derive(Component)]
pub struct Cell(Row, Column);

/// The head of a column. The player orders the goods by it.
#[derive(Component)]
pub struct Head(Column);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Number,
    Level,
    Name,
    Pieces,
    Price,
    Fate,
}

impl Column {
    fn of_cell(number: i32) -> Option<Self> {
        Some(match number {
            10 => Self::Number,
            11 => Self::Level,
            12 => Self::Name,
            13 => Self::Pieces,
            14 => Self::Price,
            FATE => Self::Fate,
            _ => return None,
        })
    }

    /// The heads of the picture and of what became of a good order nothing.
    fn of_head(number: i32) -> Option<Self> {
        Some(match number {
            40 => Self::Number,
            41 => Self::Level,
            43 => Self::Name,
            44 => Self::Pieces,
            45 => Self::Price,
            _ => return None,
        })
    }
}

/// The goods of the page that shows, in the order of its rows.
#[derive(Resource, Default)]
pub struct Rows {
    page: Page,
    /// In the order of the merchant.
    lines: Vec<Line>,
    /// Whether the column falls. The original forgets this too when other goods come.
    order: Option<(Column, bool)>,
    /// With the place of each among `lines`.
    pub shown: Vec<(usize, Line)>,
}

impl Rows {
    fn take(&mut self, page: Page, lines: Vec<Line>, tables: &Tables) {
        if (page, &lines) != (self.page, &self.lines) {
            (self.page, self.lines, self.order) = (page, lines, None);
        }
        self.sort(tables);
    }

    /// Order by this column, and the other way round at the next click.
    fn order_by(&mut self, column: Column, tables: &Tables) {
        let falls = self.order == Some((column, false));
        self.order = Some((column, falls));
        self.sort(tables);
    }

    fn sort(&mut self, tables: &Tables) {
        let mut rows: Vec<_> = self.lines.iter().copied().enumerate().collect();
        if let Some((column, falls)) = self.order {
            match column {
                Column::Number | Column::Fate => {}
                Column::Level => rows.sort_by_key(|(_, line)| level(tables, line.ref_id)),
                Column::Name => rows.sort_by_cached_key(|(_, line)| name(tables, line.ref_id)),
                Column::Pieces => rows.sort_by_key(|(_, line)| line.pieces),
                Column::Price => rows.sort_by_key(|(_, line)| line.price),
            }
            if falls {
                rows.reverse();
            }
        }
        self.shown = rows;
    }

    /// The good in a row, if the page of the row shows.
    pub fn good(&self, row: &Row) -> Option<&(usize, Line)> {
        let shows = row.page == self.page;
        self.shown.get(row.row).filter(|_| shows)
    }
}

fn level(tables: &Tables, ref_id: u32) -> u32 {
    let row = tables.item_data.get(&(ref_id as i32));
    row.and_then(|row| row.required_level()).unwrap_or(0)
}

/// The picture of an item.
pub fn icon(tables: &Tables, ref_id: u32) -> Option<String> {
    let row = tables.item_data.get(&(ref_id as i32));
    row.and_then(|row| row.icon_path())
}

pub fn name(tables: &Tables, ref_id: u32) -> String {
    item_name(&tables.item_data, &tables.text_names, ref_id)
}

pub fn write_amounts(
    state: Res<Consignment>,
    tables: Res<Tables>,
    bags: Query<Ref<Inventory>, With<Player>>,
    windows: Query<(), Added<ConsignmentWindow>>,
    mut texts: Query<(&Amount, &mut Text)>,
) {
    let bag = bags.iter().next();
    let moved = bag.as_ref().is_some_and(|bag| bag.is_changed());
    if !(moved || state.is_changed() || !windows.is_empty()) {
        return;
    }
    let balance = state.balance();
    for (amount, mut text) in &mut texts {
        let amount = match amount {
            Amount::Purse => bag.as_ref().map_or(0, |bag| bag.gold),
            Amount::Deposits => state.deposits(),
            Amount::Prices => balance.prices,
            Amount::SellingFees => balance.selling_fees,
            Amount::SoldDeposits => balance.deposits,
            Amount::Left => balance.left(),
        };
        text.0 = gold(&tables, amount);
    }
}

/// `amount` as the window writes every sum.
pub fn gold(tables: &Tables, amount: u64) -> String {
    let unit = tables.ui_strings.get_or("UIIT_STT_GOLD", "Gold");
    format!("{} {unit}", format_thousands(amount))
}

/// What a cell says of the good that is number `number` of its list.
fn words(tables: &Tables, number: usize, line: &Line, column: Column) -> String {
    let text = |key, english| tables.ui_strings.get_or(key, english).to_owned();
    match column {
        Column::Number => number.to_string(),
        Column::Level => level(tables, line.ref_id).to_string(),
        Column::Name => name(tables, line.ref_id),
        Column::Pieces => line.pieces.to_string(),
        Column::Price => format_thousands(line.price),
        Column::Fate => match line.fate {
            Fate::ForSale(ends) => {
                let minutes = ends.saturating_sub(now()) / 60;
                format!("{minutes} {}", text("UIIT_STT_QUEST_MINUTE", "Minutes"))
            }
            Fate::Sold => text("UIIT_STT_FORT_SMITH_COMPLETE", "Completed"),
            Fate::Expired => text("UIIT_STT_OPEN_MARKET_TIME_OVER", "Abort"),
            Fate::Waiting => text("UIIT_STT_OPEN_MARKET_WAITING", "Waiting"),
        },
    }
}

/// A button that rests takes no click.
#[derive(Component)]
#[require(InteractionDisabled)]
pub struct Rest(Timer);

impl Rest {
    pub fn seconds(seconds: u64) -> Self {
        Self(Timer::new(Duration::from_secs(seconds), TimerMode::Once))
    }
}

pub fn wake_buttons(
    time: Res<Time>,
    mut resting: Query<(Entity, &mut Rest)>,
    mut commands: Commands,
) {
    for (button, mut rest) in &mut resting {
        if rest.0.tick(time.delta()).is_finished() {
            commands
                .entity(button)
                .remove::<(Rest, InteractionDisabled)>();
        }
    }
}

/// What a control needs to be clicked.
pub fn button() -> impl Bundle {
    (Button, Hovered::default(), Pickable::default())
}

/// Whether a button can be clicked.
pub fn enable(commands: &mut Commands, button: Entity, enabled: bool) {
    let mut button = commands.entity(button);
    if enabled {
        button.remove::<InteractionDisabled>();
    } else {
        button.insert(InteractionDisabled);
    }
}

/// The window is there as long as the player deals with the merchant.
#[allow(clippy::too_many_arguments)]
pub fn sync_window(
    state: Res<Consignment>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    files: Res<Assets<TwoDtAsset>>,
    mut file: Local<Option<Handle<TwoDtAsset>>>,
    cameras: Query<Entity, With<Camera2d>>,
    windows: Query<Entity, With<ConsignmentWindow>>,
    mut commands: Commands,
) {
    if state.npc.is_none() {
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
    let s = hud_scale();
    // The file has a title of its own.
    let window = spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        "",
        CONTENT_SIZE,
        (0.0, 0.0),
        s,
    );
    commands.entity(window.root).insert((
        ConsignmentWindow,
        Stand::Middle,
        DespawnOnExit(SceneState::GameWorld),
    ));
    commands
        .entity(window.expect_close_button())
        .observe(|_: On<Activate>, mut state: ResMut<Consignment>| state.close());

    let mut layout = match LayoutDoc::from_2dt(LAYOUT, file) {
        Ok(layout) => layout,
        Err(error) => {
            error!("{LAYOUT}: {error}");
            return;
        }
    };
    let mut parts = std::mem::take(&mut layout.windows[0].root[0].children);
    add_lit_plates(&mut parts);
    let font = |size| TextFont {
        font: fonts.nine.clone().into(),
        font_size: FontSize::Px(size),
        ..default()
    };
    let (font, small) = (font(FONT_SIZE), font(SMALL_FONT_SIZE));
    let strings = &tables.ui_strings;
    // The file counts from the corner of the window, not from its content.
    let mut open = vec![(window.root, Vec::new(), &parts)];
    while let Some((parent, path, parts)) = open.pop() {
        for part in parts {
            let mut path = path.clone();
            path.push(part.id);
            if path == search::NAME_FIELD {
                continue;
            }
            let (control, text) = spawn_node(
                &mut commands,
                &asset_server,
                strings,
                if part.id == FATE { &small } else { &font },
                part,
                parent,
                s,
            );
            if let Some(text) = text {
                commands.entity(text).insert(TextLayout::no_wrap());
            }
            bind(&mut commands, &path, control, text);
            search::bind(&mut commands, &asset_server, &font, &path, control, text);
            own::bind(&mut commands, &path, control);
            open.push((control, path, &part.children));
        }
    }
}

/// A chosen row has another plate.
fn add_lit_plates(parts: &mut Vec<LayoutNode>) {
    for part in parts.iter_mut() {
        add_lit_plates(&mut part.children);
    }
    if let Some(at) = parts.iter().position(|part| part.id == PLATE) {
        let lit = LayoutNode {
            id: LIT_PLATE,
            art: Art::Image(LIT_PLATE_ART.to_owned()),
            ..parts[at].clone()
        };
        parts.insert(at + 1, lit);
    }
}

/// Tell the control at `path`, which counts from the window inward, what it does.
fn bind(commands: &mut Commands, path: &[i32], control: Entity, text: Option<Entity>) {
    if let (&[TITLE], Some(text)) = (path, text) {
        commands.entity(text).insert(Title);
    }
    let amount = AMOUNTS.iter().find(|(at, _)| *at == path);
    if let (Some((_, amount)), Some(text)) = (amount, text) {
        commands.entity(text).insert(*amount);
    }
    for (place, tab) in PLACES.iter().zip(FIRST_TAB..) {
        let page = place.page;
        if path == [tab] {
            commands
                .entity(control)
                .insert((Tab(page), button()))
                .observe(on_tab);
        }
        if path == [place.number] {
            commands
                .entity(control)
                .insert((PageRoot(page), Visibility::Hidden));
        }
        let Some(in_list) = path.strip_prefix(&[place.number, place.list]) else {
            continue;
        };
        if let Some(column) = Column::of_head(in_list.first().copied().unwrap_or_default()) {
            commands
                .entity(control)
                .insert((Head(column), button()))
                .observe(on_head);
        }
        let row = in_list.first().map(|number| number - place.first_row);
        let row = row.and_then(|row| usize::try_from(row).ok());
        let Some(row) = row.filter(|row| *row < ROWS) else {
            continue;
        };
        let row = Row { page, row };
        match in_list[1..] {
            [] => {
                commands
                    .entity(control)
                    .insert((row, button()))
                    .observe(on_row);
            }
            [LIT_PLATE] => {
                commands
                    .entity(control)
                    .insert((LitPlate(row), Visibility::Hidden));
            }
            [PICTURE] => {
                commands.entity(control).insert((
                    Picture(row),
                    ImageNode::default(),
                    Hovered::default(),
                    Pickable::default(),
                    Visibility::Hidden,
                ));
            }
            [DETAILS] => {
                commands
                    .entity(control)
                    .insert((details::Details(row), button(), Visibility::Hidden))
                    .observe(details::on_details);
            }
            [cell] => {
                if let (Some(column), Some(text)) = (Column::of_cell(cell), text) {
                    commands.entity(text).insert(Cell(row, column));
                }
            }
            _ => {}
        }
    }
}

fn on_tab(activate: On<Activate>, tabs: Query<&Tab>, mut state: ResMut<Consignment>) {
    if let Ok(&Tab(page)) = tabs.get(activate.entity) {
        state.show(page);
    }
}

fn on_head(
    activate: On<Activate>,
    heads: Query<&Head>,
    tables: Res<Tables>,
    mut rows: ResMut<Rows>,
) {
    if let Ok(&Head(column)) = heads.get(activate.entity) {
        rows.order_by(column, &tables);
    }
}

/// A click chooses the good of the row. On the page of the own goods a second one takes that back.
fn on_row(
    activate: On<Activate>,
    controls: Query<&Row>,
    rows: Res<Rows>,
    mut state: ResMut<Consignment>,
) {
    let Ok(row) = controls.get(activate.entity) else {
        return;
    };
    let clicked = rows.shown.get(row.row).map(|(_, line)| line.which);
    let again = row.page == Page::Register && clicked == state.chosen;
    state.chosen = clicked.filter(|_| !again);
}

pub fn list_goods(state: Res<Consignment>, tables: Res<Tables>, mut rows: ResMut<Rows>) {
    if state.is_changed() {
        rows.take(state.page, state.lines(), &tables);
    }
}

pub fn show_page(
    state: Res<Consignment>,
    tables: Res<Tables>,
    windows: Query<(), Added<ConsignmentWindow>>,
    mut pages: Query<(&PageRoot, &mut Visibility)>,
    mut titles: Query<&mut Text, With<Title>>,
) {
    if !state.is_changed() && windows.is_empty() {
        return;
    }
    for (root, mut visibility) in &mut pages {
        visibility.set_if_neq(shown_if(root.0 == state.page));
    }
    for place in PLACES.iter().filter(|place| place.page == state.page) {
        let (key, english) = place.title;
        for mut title in &mut titles {
            title.0 = tables.ui_strings.get_or(key, english).to_owned();
        }
    }
}

pub fn shown_if(shown: bool) -> Visibility {
    match shown {
        true => Visibility::Inherited,
        false => Visibility::Hidden,
    }
}

/// What the rows say. The minutes that a good is still for sale pass by themselves.
#[allow(clippy::too_many_arguments)]
pub fn write_rows(
    state: Res<Consignment>,
    rows: Res<Rows>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    windows: Query<(), Added<ConsignmentWindow>>,
    mut minute: Local<u32>,
    mut cells: Query<(&Cell, &mut Text, &mut TextColor)>,
    mut plates: Query<(&LitPlate, &mut Visibility), Without<Picture>>,
    mut pictures: Query<(&Picture, &mut ImageNode, &mut Visibility)>,
) {
    let this_minute = now() / 60;
    let passed = std::mem::replace(&mut *minute, this_minute) != this_minute;
    if !(passed || state.is_changed() || rows.is_changed() || !windows.is_empty()) {
        return;
    }
    let before = match state.page {
        Page::Search => usize::from(state.search.page) * ROWS,
        Page::Register | Page::Settle => 0,
    };
    for (Cell(row, column), mut text, mut color) in &mut cells {
        text.0 = match rows.good(row) {
            Some((at, line)) => words(&tables, before + at + 1, line, *column),
            None => String::new(),
        };
        if let (Column::Price, Some((_, line))) = (column, rows.good(row)) {
            color.0 = gold_color(line.price);
        }
    }
    for (LitPlate(row), mut visibility) in &mut plates {
        let which = rows.good(row).map(|(_, line)| line.which);
        visibility.set_if_neq(shown_if(which.is_some() && which == state.chosen));
    }
    for (Picture(row), mut image, mut visibility) in &mut pictures {
        let icon = rows
            .good(row)
            .and_then(|(_, line)| icon(&tables, line.ref_id));
        visibility.set_if_neq(shown_if(icon.is_some()));
        if let Some(icon) = icon {
            image.image = asset_server.load(icon);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::Which;
    use super::*;
    use crate::plugins::hud::game_window::outer_size;

    fn line(id: u32) -> Line {
        Line {
            which: Which::Good(id),
            ref_id: 4,
            pieces: 1,
            price: u64::from(id),
            fate: Fate::Sold,
        }
    }

    #[test]
    fn the_window_is_as_large_as_in_the_file() {
        assert_eq!(outer_size(CONTENT_SIZE), (662.0, 476.0));
    }

    /// `[F OpenVSRO, e404152d5: CNIFOpenMarketSearchWnd::OnSortClicked]`
    #[test]
    fn a_head_orders_the_goods_until_others_come() {
        let tables = Tables::default();
        let mut rows = Rows::default();
        let places = |rows: &Rows| {
            let places = rows.shown.iter().map(|(at, _)| *at);
            places.collect::<Vec<_>>()
        };
        rows.take(Page::Settle, vec![line(30), line(10), line(20)], &tables);
        assert_eq!(places(&rows), [0, 1, 2]);
        rows.order_by(Column::Price, &tables);
        assert_eq!(places(&rows), [1, 2, 0]);
        rows.order_by(Column::Price, &tables);
        assert_eq!(places(&rows), [0, 2, 1]);
        rows.take(Page::Settle, vec![line(30), line(10)], &tables);
        assert_eq!(places(&rows), [0, 1]);
    }

    /// `[F OpenVSRO, e404152d5: CNIFOpenMarketRegistrationWnd::OnRowClicked]`
    #[test]
    fn a_second_click_takes_the_choice_of_an_own_good_back() {
        let good = Some(Which::Good(7));
        for (path, after_two) in [([191, 120, 100], good), ([192, 121, 110], None)] {
            let mut world = World::new();
            world.init_resource::<Consignment>();
            world.init_resource::<Rows>();
            world.resource_mut::<Rows>().shown = vec![(0, line(7))];
            let entity = world.spawn_empty().id();
            bind(&mut world.commands(), &path, entity, None);
            world.flush();
            for chosen in [good, after_two] {
                world.trigger(Activate { entity });
                assert_eq!(world.resource::<Consignment>().chosen, chosen, "{path:?}");
            }
        }
    }
}
