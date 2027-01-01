//! The window of the item mall: the tabs on the left, the goods of a page as tiles, and what the
//! account has.
//!
//! The frames, the buttons and what stands in a tile are in the user's own `resinfo`. How large the
//! tiles and the tabs are and where they go is not: that is the original's code
//! [F OpenVSRO, e404152d5].
//!
//! **Stated deviations (ADR 0009).** The goods with a name show as soon as it is typed. The buttons
//! that lead to a website are not here, for nobody can buy silk.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::{InteractionDisabled, ScrollPosition};
use bevy::ui_widgets::{Activate, Button, TextInput};
use sro_ui::tooltip::{TipLine, TipText, Tooltip, TooltipSource};

use super::basket::Basket;
use super::draw::{is_one_of, Drawing};
use super::history::Inquiry;
use super::model::{main_tabs, offers, on_page, ItemMallState, Offer, Page};
use crate::assets::resinfo::interface_text::Element;
use crate::plugins::hud::game_window::{spawn_game_window_with, GameWindowStyle, WindowGeometry};
use crate::plugins::hud::layout::HudLayouts;
use crate::plugins::hud::modal_dialog::{plate_node, Area};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::server_clock::ServerClock;
use crate::plugins::net::silk::SilkBalance;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

pub(super) const WINDOW_FILE: &str = "ifnewitemmall.txt";
const TAB_FILE: &str = "ifnewitemmallshopmainslot.txt";
const TILE_FILE: &str = "ifnewitemmallshopitemslot.txt";
const INFO_FILE: &str = "ifnewitemmallmyinfo.txt";

/// `GDR_RENEWAL_ITEM_MALL` in `ginterface.txt`, and the pieces of its frame.
pub(super) const SIZE: (f32, f32) = (800.0, 600.0);
const FRAME: &str = "media://interface/frame/mall_wnd_";

/// The column of the tabs. A main tab stands at its right edge, the lists below one at its left.
const TABS: Area = (18.0, 75.0, 124.0, 507.0);
const MAIN_TAB: (f32, f32) = (116.0, 32.0);
const LIST: (f32, f32) = (116.0, 23.0);
const LIST_NAME: Area = (43.0, 5.0, 93.0, 15.0);
/// What stands there below the tab of what is reserved.
const OF_THE_RESERVED: [(&str, MallButton); 2] = [
    ("UIIT_STT_SILKMALL_ZZIM_LUMP_BUY", MallButton::BuyAll),
    ("UIIT_CTL_SILKMALL_DELETE_BASKET_ALL", MallButton::Empty),
];
/// The tiles, two in a row, and the way of the thumb of their bar.
pub(super) const TILES: Area = (142.0, 75.0, 418.0, 507.0);
const TILE: (f32, f32) = (199.0, 81.0);
const IN_A_ROW: usize = 2;
const BAR: Area = (402.0, 16.0, 16.0, 450.0);
/// The strip over a list of the main page.
const HEADING: (f32, f32) = (400.0, 20.0);

// The controls of the window that the code works with, by `ID`.
const MAIN_PAGE: i32 = 104;
const SEARCH_FIELD: i32 = 106;
const SEARCH: i32 = 107;
const INFO: i32 = 120;
const HISTORY: i32 = 131;
/// Those of a preview, and the list of gifts, which the original has switched off.
const NOT_YET: [i32; 3] = [109, 110, 132];
/// The menu of a tile (`menu.rs`), and the notice about an event, which the user's data have none
/// of.
const LEFT_OUT: [i32; 3] = [100, 101, 103];

// Those of a main tab.
const TAB_NAME: i32 = 600;
const TAB_ICON: i32 = 601;

// Those of a tile. It has more for a good with a price that was lowered, which the user's data have
// none of.
const NAME: i32 = 801;
const PRICE: i32 = 805;
const SILK_ICON: i32 = 806;
const PIECES: i32 = 807;
const ICON: i32 = 900;
const OF_A_TILE: [i32; 5] = [NAME, PRICE, SILK_ICON, PIECES, ICON];

/// The points, whose number the file has far outside the window, and the ways to a website.
const NOT_IN_INFO: [i32; 5] = [200, 203, 206, 211, 212];

/// The marks of a tile by the bits of its tags, in the order they stand in, and the first of them.
const MARKS: [(u32, &str); 5] = [
    (1, "new"),
    (16, "limited"),
    (4, "sale"),
    (2, "popular"),
    (8, "recommendation "),
];
const FIRST_MARK: Area = (9.0, 60.0, 12.0, 12.0);
const MARK_PITCH: f32 = 13.0;

pub(super) const TILE_ART: &str = "media://interface/mall/mall_item_wnd.ddj";
const TAB_ART: &str = "media://interface/mall/mall_item_tab.ddj";
const TAB_ON_ART: &str = "media://interface/mall/mall_item_tab_on.ddj";
const HEADING_ART: &str = "media://interface/mall/mall_menu_bar.ddj";

/// Where the text begins in the field.
const IN_THE_FIELD: Area = (8.0, 6.0, 316.0, 14.0);
const PICKED: Color = Color::srgb_u8(255, 255, 0);
const LONGEST_NAME: usize = 40;

#[derive(Component)]
pub struct MallWindow;

/// What the files fill, until they have loaded without children.
#[derive(Component)]
pub struct MallBoard;

#[derive(Component)]
pub struct Tabs;

#[derive(Component)]
pub struct Tiles;

/// The tiles that scroll, by their page.
#[derive(Component)]
pub struct Shown(Page);

/// A tile of the good, and where it lies among the others.
#[derive(Component)]
pub struct Tile {
    pub offer: Offer,
    pub at: (f32, f32),
}

/// Where the player writes a name, and the words that stand there before.
#[derive(Component)]
pub struct SearchField {
    hint: Option<Entity>,
}

#[derive(Component, Clone, Debug, PartialEq)]
pub enum MallButton {
    /// Unfolds a main tab, which may open a page, or folds it again.
    Unfold(String, Option<Page>),
    Open(Page),
    /// These two are about all that is reserved.
    BuyAll,
    Empty,
    Search,
    History,
}

/// A number or a word about the account, by its `ID`.
#[derive(Component, Clone, Copy)]
pub enum InfoText {
    GiftSilk = 207,
    Silk = 208,
    Level = 209,
    Name = 210,
}

pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [WINDOW_FILE, TAB_FILE, TILE_FILE, INFO_FILE] {
        layouts.request(&asset_server, file);
    }
}

/// Opens and closes the window. It opens on its main page.
pub fn show_window(
    mut state: ResMut<ItemMallState>,
    windows: Query<Entity, With<MallWindow>>,
    cameras: Query<Entity, With<Camera2d>>,
    with: Drawing,
    mut commands: Commands,
) {
    if state.open != windows.is_empty() {
        return;
    }
    if !state.open {
        for window in &windows {
            commands.entity(window).despawn();
        }
        return;
    }
    let Ok(camera) = cameras.single() else {
        return;
    };
    (state.unfolded, state.page) = default();
    let window = spawn_game_window_with(
        &mut commands,
        &with.asset_server,
        &with.fonts,
        camera,
        &with.word("UIIT_STT_SILKMALL"),
        WindowGeometry {
            outer: SIZE,
            content_at: (0.0, 0.0),
        },
        None,
        (0.0, 0.0),
        with.scale(),
        GameWindowStyle {
            chrome: FRAME,
            ..default()
        },
    );
    commands.entity(window.root).insert((
        MallWindow,
        DespawnOnExit(SceneState::GameWorld),
        Stand::Middle,
    ));
    commands
        .entity(window.expect_close_button())
        .observe(|_: On<Activate>, mut state: ResMut<ItemMallState>| state.open = false);
    commands
        .entity(window.content)
        .insert(MallBoard)
        .despawn_related::<Children>();
}

/// Draws what does not change, once its files have loaded.
pub fn fill_window(
    boards: Query<Entity, (With<MallBoard>, Without<Children>)>,
    with: Drawing,
    mut commands: Commands,
) {
    let Ok(board) = boards.single() else {
        return;
    };
    let files = [WINDOW_FILE, INFO_FILE].map(|file| with.controls(file));
    let [Some(mut window), Some(mut info)] = files else {
        return;
    };
    window.retain(|control| !is_one_of(control, &LEFT_OUT));
    let parts = with.draw(&mut commands, window, board);
    for (id, button) in [
        (MAIN_PAGE, MallButton::Open(Page::Main)),
        (SEARCH, MallButton::Search),
        (HISTORY, MallButton::History),
    ] {
        if let Some(control) = parts.by_id.get(&id) {
            let mut control = commands.entity(*control);
            control.insert(button).observe(on_button);
        }
    }
    for control in NOT_YET.iter().filter_map(|id| parts.by_id.get(id)) {
        commands.entity(*control).insert(InteractionDisabled);
    }
    if let Some(control) = parts.by_id.get(&SEARCH_FIELD) {
        let hint = parts.text_by_id.get(&SEARCH_FIELD).copied();
        if let Some(hint) = hint {
            // The file makes an edit of it, and one writes in ours: it stands where the line will.
            let at = plate_node(IN_THE_FIELD);
            commands.entity(hint).insert((Pickable::IGNORE, at));
        }
        commands.spawn((
            SearchField { hint },
            TextInput,
            EditableText {
                visible_lines: Some(1.0),
                allow_newlines: false,
                max_characters: Some(LONGEST_NAME),
                ..default()
            },
            plate_node(IN_THE_FIELD),
            with.font(),
            TextColor(Color::WHITE),
            TextCursorStyle {
                color: Color::WHITE,
                ..default()
            },
            ChildOf(*control),
        ));
    }
    if let Some(place) = parts.by_id.get(&INFO) {
        // The file has it below the ground it stands on.
        commands.entity(*place).insert(ZIndex(1));
        info.retain(|control| !is_one_of(control, &NOT_IN_INFO));
        let info = with.draw(&mut commands, info, *place);
        for text in [
            InfoText::GiftSilk,
            InfoText::Silk,
            InfoText::Level,
            InfoText::Name,
        ] {
            if let Some(control) = info.text_by_id.get(&(text as i32)) {
                commands.entity(*control).insert(text);
            }
        }
    }
    commands.spawn((Tabs, plate_node(TABS), ChildOf(board)));
    commands.spawn((Tiles, plate_node(TILES), ChildOf(board)));
}

/// Draws the tabs and the tiles anew when another page or another tab is open, and first when the
/// window has opened.
pub fn show_page(
    state: Res<ItemMallState>,
    tabs: Query<Entity, With<Tabs>>,
    tiles: Query<(Entity, Has<Children>), With<Tiles>>,
    lists: Query<(&Shown, &ScrollPosition)>,
    clock: Res<ServerClock>,
    with: Drawing,
    mut commands: Commands,
) {
    let (Ok(tabs), Ok((tiles, drawn))) = (tabs.single(), tiles.single()) else {
        return;
    };
    if drawn && !state.is_changed() {
        return;
    }
    let files = [TAB_FILE, TILE_FILE].map(|file| with.controls(file));
    let [Some(tab_parts), Some(mut tile_parts)] = files else {
        return;
    };
    tile_parts.retain(|control| is_one_of(control, &OF_A_TILE));
    let offers = offers(&with.tables, clock.now());

    commands.entity(tabs).despawn_related::<Children>();
    let mut top = 0.0;
    for tab in main_tabs(&with.tables, &offers) {
        let unfolded = state.unfolded.as_ref() == Some(&tab.text_key);
        let art = if unfolded { TAB_ON_ART } else { TAB_ART };
        let (width, height) = MAIN_TAB;
        let plate = commands
            .spawn((
                MallButton::Unfold(tab.text_key.clone(), tab.page.clone()),
                (Button, Hovered::default(), Pickable::default()),
                plate_node((TABS.2 - width, top, width, height)),
                with.picture(art),
                ChildOf(tabs),
            ))
            .observe(on_button)
            .id();
        let parts = with.draw(&mut commands, tab_parts.iter().copied(), plate);
        if let Some(name) = parts.text_by_id.get(&TAB_NAME) {
            let word = with.word(&tab.text_key);
            commands.entity(*name).insert(Text(word));
        }
        if let Some(icon) = parts.by_id.get(&TAB_ICON) {
            commands.entity(*icon).insert(with.picture(tab.icon));
        }
        top += height;
        let lists = tab.lists.into_iter();
        let lists = lists.map(|(name, page)| (name, MallButton::Open(page)));
        let own = tab.page.iter().flat_map(|_| OF_THE_RESERVED);
        let own = own.map(|(name, button)| (name.to_owned(), button));
        for (name, button) in lists.chain(own).filter(|_| unfolded) {
            let (width, height) = LIST;
            let (color, weight) = match button == MallButton::Open(state.page.clone()) {
                true => (PICKED, FontWeight::BOLD),
                false => (Color::WHITE, FontWeight::NORMAL),
            };
            let font = TextFont {
                weight,
                ..with.font()
            };
            commands
                .spawn((
                    button,
                    (Button, Hovered::default(), Pickable::default()),
                    plate_node((0.0, top, width, height)),
                    ChildOf(tabs),
                ))
                .observe(on_button)
                .with_child((
                    (Text(with.word(&name)), font, TextColor(color)),
                    TextLayout::no_wrap(),
                    plate_node(LIST_NAME),
                    Pickable::IGNORE,
                ));
            top += height;
        }
    }

    let same = lists.iter().find(|(shown, _)| shown.0 == state.page);
    let position = same.map(|(_, position)| position.clone());
    let place = (0.0, 0.0, HEADING.0, TILES.3);
    let mut list = Entity::PLACEHOLDER;
    commands
        .entity(tiles)
        .despawn_related::<Children>()
        .with_children(|tiles| {
            let server = &with.asset_server;
            list = spawn_scroll_list(tiles, server, place, BAR, TILE.1, with.scale())
                .insert((Shown(state.page.clone()), position.unwrap_or_default()))
                .id();
        });
    let mut top = 0.0;
    for (heading, goods) in on_page(&state, &with.tables, &offers) {
        if let Some(heading) = heading {
            let (width, height) = HEADING;
            commands
                .spawn((
                    plate_node((0.0, top, width, height)),
                    with.picture(HEADING_ART),
                    Pickable::IGNORE,
                    ChildOf(list),
                ))
                .with_child((
                    (Text(with.word(heading)), with.font()),
                    TextColor(Color::WHITE),
                    plate_node((10.0, 4.0, width - 20.0, 12.0)),
                    Pickable::IGNORE,
                ));
            top += height;
        }
        for (number, offer) in goods.iter().enumerate() {
            let (row, column) = (number / IN_A_ROW, number % IN_A_ROW);
            let at = (column as f32 * TILE.0, top + row as f32 * TILE.1);
            draw_tile(&with, &mut commands, &tile_parts, offer, (list, at));
        }
        top += goods.len().div_ceil(IN_A_ROW) as f32 * TILE.1;
    }
}

fn draw_tile(
    with: &Drawing,
    commands: &mut Commands,
    parts: &[&Element],
    offer: &Offer,
    (list, at): (Entity, (f32, f32)),
) {
    let tile = Tile {
        offer: offer.clone(),
        at,
    };
    let plate = commands
        .spawn((
            tile,
            (Hovered::default(), Pickable::default()),
            plate_node((at.0, at.1, TILE.0, TILE.1)),
            with.picture(TILE_ART),
            ChildOf(list),
        ))
        .id();
    let parts = with.draw(commands, parts.iter().copied(), plate);
    let pieces = format!("{} {}", offer.pieces, with.word("UIIT_STT_UNIT"));
    for (id, text) in [
        (NAME, offer.name.clone()),
        (PRICE, offer.price.to_string()),
        (PIECES, pieces),
    ] {
        if let Some(control) = parts.text_by_id.get(&id) {
            commands.entity(*control).insert(Text(text));
        }
    }
    if let Some(icon) = parts.by_id.get(&ICON) {
        let about = (Pickable::default(), TooltipSource(about(offer)));
        let art = with.picture(offer.icon.clone());
        commands.entity(*icon).insert((art, about));
    }
    let marks = MARKS.iter().filter(|(bit, _)| offer.tags & bit != 0);
    for (number, (_, mark)) in marks.enumerate() {
        let (x, y, width, height) = FIRST_MARK;
        let x = x + number as f32 * MARK_PITCH;
        commands.spawn((
            plate_node((x, y, width, height)),
            with.picture(format!("media://interface/mall/mall_icon_{mark}.ddj")),
            Pickable::IGNORE,
            ChildOf(plate),
        ));
    }
}

/// The name of a good and what it is for.
fn about(offer: &Offer) -> Tooltip {
    let line = |text: &str, color| TipLine {
        text: TipText::Plain(text.to_owned()),
        color,
    };
    let lines = offer.about.lines().map(|text| line(text, None));
    let name = line(&offer.name, Some(0xFF_D9_51));
    Tooltip {
        lines: std::iter::once(name).chain(lines).collect(),
    }
}

/// What the account has, and who plays.
pub fn show_info(
    balance: Res<SilkBalance>,
    vitals: Res<PlayerVitals>,
    tables: Res<Tables>,
    mut texts: Query<(&InfoText, &mut Text)>,
) {
    let silk = balance.0.as_ref();
    for (info, mut text) in &mut texts {
        let now = match info {
            InfoText::GiftSilk => silk.map(|silk| silk.gift.to_string()),
            InfoText::Silk => silk.map(|silk| silk.own.to_string()),
            InfoText::Level => {
                let template = tables.ui_strings.get_or("UIIT_STT_LV_LEVEL", "Lv %d");
                Some(template.replacen("%d", &vitals.level.to_string(), 1))
            }
            InfoText::Name => Some(vitals.name.clone()),
        };
        let now = now.unwrap_or_default();
        if text.0 != now {
            text.0 = now;
        }
    }
}

/// The page follows what is typed. The words of the empty field go while somebody types there.
pub fn search(
    fields: Query<(&SearchField, &EditableText), Changed<EditableText>>,
    mut hints: Query<&mut Visibility>,
    mut state: ResMut<ItemMallState>,
) {
    let Ok((field, text)) = fields.single() else {
        return;
    };
    let name = text.value().to_string();
    if let Some(mut hint) = field.hint.and_then(|hint| hints.get_mut(hint).ok()) {
        *hint = match name.is_empty() {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        };
    }
    let searches = matches!(state.page, Page::Found(_));
    let page = match (name.trim(), searches) {
        ("", false) => return,
        ("", true) => Page::Main,
        (name, _) => Page::Found(name.to_owned()),
    };
    if state.page != page {
        state.page = page;
    }
}

fn on_button(
    press: On<Activate>,
    buttons: Query<&MallButton>,
    fields: Query<&EditableText, With<SearchField>>,
    mut state: ResMut<ItemMallState>,
    mut inquiry: ResMut<Inquiry>,
    mut basket: ResMut<Basket>,
) {
    match buttons.get(press.entity) {
        Ok(MallButton::Unfold(tab, page)) => {
            let folds = state.unfolded.as_ref() == Some(tab);
            state.unfolded = (!folds).then(|| tab.clone());
            if let (Some(page), false) = (page, folds) {
                state.page = page.clone();
            }
        }
        Ok(MallButton::Open(page)) => state.page = page.clone(),
        Ok(MallButton::BuyAll) => basket.ask(&state),
        Ok(MallButton::Empty) => basket.empty(&mut state),
        Ok(MallButton::Search) => {
            let name = fields.single().map(|text| text.value().to_string());
            let name = name.unwrap_or_default().trim().to_owned();
            if !name.is_empty() {
                state.page = Page::Found(name);
            }
        }
        Ok(MallButton::History) => inquiry.open = true,
        Err(_) => {}
    }
}
