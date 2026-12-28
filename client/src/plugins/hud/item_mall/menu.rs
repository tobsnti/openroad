//! What the player can do with a good: a menu that opens beside the tile under the pointer
//! [F OpenVSRO, e404152d5].
//!
//! **Stated deviation (ADR 0009).** What the player marks is reserved at once. The original asks
//! before that.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, ScrollPosition};
use bevy::ui_widgets::Activate;

use super::buy::Purchase;
use super::model::{ItemMallState, Offer};
use super::window::{is_one_of, MallBoard, Shown, Tile, SIZE, TILES, TILE_ART, WINDOW_FILE};
use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::community::page::spawn_tree;
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::layout::HudLayouts;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::textdata::Tables;

const FILE: &str = "ifnewitemslotpopupwnd.txt";
/// The frame of the menu, by its `ID` in the file of the window.
const FRAME: i32 = 100;
const MENU: (f32, f32) = (126.0, 143.0);
/// Where the menu opens from the corner of its tile [F OpenVSRO, e404152d5].
const FROM_TILE: (f32, f32) = (132.0, 56.0);

const TILE_FOCUS_ART: &str = "media://interface/mall/mall_item_wnd_focus.ddj";

/// The menu, and the good it is about while it shows.
#[derive(Component, Default)]
pub struct Menu {
    offer: Option<Offer>,
    /// The words of the button that reserves the good, or takes it back.
    reserve: Option<Entity>,
}

/// The buttons, by their `ID`.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuButton {
    TryOn = 10,
    Buy = 11,
    About = 12,
    Reserve = 13,
}

pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    layouts.request(&asset_server, FILE);
}

/// Draws the menu over the tiles once the window has them.
pub fn spawn_menu(
    boards: Query<Entity, (With<MallBoard>, With<Children>)>,
    menus: Query<(), With<Menu>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let (true, Ok(board)) = (menus.is_empty(), boards.single()) else {
        return;
    };
    let trees = [WINDOW_FILE, FILE].map(|file| layouts.get(file, &files));
    let [Some(window), Some(buttons)] = trees else {
        return;
    };
    let s = hud_scale();
    let place = abs_node((0.0, 0.0, MENU.0, MENU.1), s);
    let plate = (Hovered::default(), Pickable::default(), Visibility::Hidden);
    let plate = commands.spawn((plate, place, ChildOf(board))).id();
    let font = TextFont::from(fonts.two.clone());
    let frame = window.0.iter().flat_map(|section| &section.structs);
    let frame = frame.filter(|control| is_one_of(control, &[FRAME]));
    let buttons = buttons.0.iter().flat_map(|section| &section.structs);
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &font,
        buttons.chain(frame),
        plate,
        s,
    );
    for button in [
        MenuButton::TryOn,
        MenuButton::Buy,
        MenuButton::About,
        MenuButton::Reserve,
    ] {
        let Some(control) = parts.by_id.get(&(button as i32)) else {
            continue;
        };
        let mut control = commands.entity(*control);
        control.insert(button).observe(on_button);
        if matches!(button, MenuButton::TryOn | MenuButton::About) {
            control.insert(InteractionDisabled);
        }
    }
    let reserve = parts.text_by_id.get(&(MenuButton::Reserve as i32));
    commands.entity(plate).insert(Menu {
        offer: None,
        reserve: reserve.copied(),
    });
}

/// The menu goes when the pointer is neither on it nor on its tile.
pub fn place_menu(
    state: Res<ItemMallState>,
    mut menus: Query<(&mut Menu, &Hovered, &mut Node, &mut Visibility)>,
    mut tiles: Query<(&Tile, &Hovered, &mut ImageNode)>,
    lists: Query<&ScrollPosition, With<Shown>>,
    mut texts: Query<&mut Text>,
    (asset_server, tables): (Res<AssetServer>, Res<Tables>),
) {
    let Ok((mut menu, on_menu, mut node, mut visibility)) = menus.single_mut() else {
        return;
    };
    let under = tiles.iter().find(|(_, on_tile, _)| on_tile.get());
    let now = match under {
        Some((tile, ..)) => Some(tile.offer.clone()),
        None => menu.offer.clone().filter(|_| on_menu.get()),
    };
    if menu.offer == now && !state.is_changed() {
        return;
    }
    if let Some((tile, ..)) = under {
        let s = hud_scale();
        let scrolled = lists.single().map_or(0.0, |position| position.y / s);
        let left = TILES.0 + tile.at.0 + FROM_TILE.0;
        let top = TILES.1 + tile.at.1 + FROM_TILE.1 - scrolled;
        // beside a tile of the last row it would hang out of the window
        let top = top.min(SIZE.1 - MENU.1);
        *node = abs_node((left, top, MENU.0, MENU.1), s);
    }
    *visibility = match now {
        Some(_) => Visibility::Inherited,
        None => Visibility::Hidden,
    };
    let picked = now.as_ref().map(|offer| offer.place);
    for (tile, _, mut image) in &mut tiles {
        let art = match picked == Some(tile.offer.place) {
            true => TILE_FOCUS_ART,
            false => TILE_ART,
        };
        image.image = asset_server.load(art);
    }
    let reserve = menu.reserve.and_then(|words| texts.get_mut(words).ok());
    if let (Some(place), Some(mut words)) = (picked, reserve) {
        let (key, english) = match state.reserved.contains(&place) {
            true => ("UIIT_STT_SILKMALL_DEL", "Delete"),
            false => ("UIIT_STT_SILKMALL_DO_ZZIM", "Pre-select"),
        };
        words.0 = tables.ui_strings.get_or(key, english).to_owned();
    }
    menu.offer = now;
}

fn on_button(
    press: On<Activate>,
    buttons: Query<&MenuButton>,
    menus: Query<&Menu>,
    mut state: ResMut<ItemMallState>,
    mut purchase: ResMut<Purchase>,
) {
    let (Ok(button), Ok(menu)) = (buttons.get(press.entity), menus.single()) else {
        return;
    };
    let Some(offer) = &menu.offer else {
        return;
    };
    match button {
        MenuButton::Buy => purchase.0 = Some(offer.clone()),
        MenuButton::Reserve => {
            let reserved = &mut state.reserved;
            match reserved.iter().position(|place| *place == offer.place) {
                Some(at) => {
                    reserved.remove(at);
                }
                None => reserved.push(offer.place),
            }
        }
        MenuButton::TryOn | MenuButton::About => {}
    }
}
