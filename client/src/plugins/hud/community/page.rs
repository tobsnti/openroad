//! What the Friend page and the Letter page share.
//!
//! `resinfo/iffriend.txt` and `resinfo/ifletter.txt` build their pages alike: the
//! frame, the list plate, the list's scroll manager, the header strip's end, the
//! count and the command column carry the same rects, the same art, the same
//! `FontIndex` and the same colours. They are transcribed once, here. The line
//! numbers are those of `iffriend.txt`, and every `GDR_FRIEND_*` named below has a
//! `GDR_LETTER_*` twin.
//!
//! Rects are page-local: the six community pages share `ifcommunity.txt`'s
//! `13,61,451,320`, which `community/ui.rs` spawns.

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{LineBreak, LineHeight};
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Button;

use sro_ui::tooltip::{Tooltip, TooltipSource};

use crate::assets::resinfo::interface_text::{font_index_px, Element, InterfaceText};
use crate::assets::FontAssets;
use crate::plugins::cos::RiderOf;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::hud::game_window::{abs_node, spawn_blacksquare, tiles};
use crate::plugins::hud::layout::{
    art_of, control, control_rect, section_with, spawn_controls, Art, LayoutEntities,
};
use crate::plugins::hud::modal_dialog::Area;
use crate::plugins::hud::scale::text_px;
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::net::entities::{DisplayName, NetworkId, RemoteEntity};
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::plugins::ui_v2::style::ImageButtonStyle;

/// `GDR_FRIEND_FRAME:CIFFrame` (`:83`, Rect `6,6,440,308`) — the `frameg01_wnd_`
/// skeleton, 16 px pieces.
const FRAME_RECT: (f32, f32, f32, f32) = (6.0, 6.0, 440.0, 308.0);
const FRAME_PIECE: f32 = 16.0;
const FRAME_DIR: &str = "media://interface/frame/frameg01_wnd_";

/// `GDR_FRIEND_BLACKSQUARE:CIFStretchWnd` (`:44`, Rect `14,18,333,282`) — the
/// list plate: flat black with a 4 px `com_blacksquare_` trim.
const LIST_PLATE_RECT: (f32, f32, f32, f32) = (14.0, 18.0, 333.0, 282.0);
/// The art of such a plate in the trees.
const PLATE_ART: &str = "com_blacksquare_";

/// `GDR_FRIEND_BG_01:CIFNormalTile` (`:64`, Rect `328,22,102,276`) — the
/// command column's tiled fill, `com_bg_tile_b.ddj`.
const COMMAND_BG_RECT: (f32, f32, f32, f32) = (328.0, 22.0, 102.0, 276.0);
const BG_TILE_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";

/// `GDR_FRIEND_NUMBER_STA:CIFStatic` (`:25`, Rect `353,27,33,15`) and
/// `GDR_FRIEND_NUMBER:CIFStatic` (`:6`, Rect `380,27,40,15`) — the count and the
/// word before it. "Friend" is 34 units long, 7 more than the tree leaves it, so
/// the two are one line here, up to the right edge of the buttons.
pub(super) const COUNT_RECT: (f32, f32, f32, f32) = (353.0, 27.0, 87.0, 15.0);

/// `GDR_FRIEND_LIST_SCROLLMGR:CIFScrollManager` (`:106`, Rect `17,43,328,256`).
pub(super) const LIST_RECT: Area = (17.0, 43.0, 328.0, 256.0);
/// How wide its rows are.
pub(super) const ROW_WIDTH: f32 = LIST_RECT.2 - SCROLL_BAR_WIDTH;
/// The bar takes this much of the right edge of a scroll manager, and an arrow of it is as high.
const SCROLL_BAR_WIDTH: f32 = 16.0;

/// `GDR_FRIEND_LIST_BTN_SHAPE_END:CIFStatic` (`:125`, Rect `329,21,0,0`) on
/// `gil_shape.ddj`, **16x24**.
pub(super) const HEADER_CAP_RIGHT: (f32, f32, f32, f32) = (329.0, 21.0, 16.0, 24.0);
pub(super) const HEADER_CAP_RIGHT_DDJ: &str = "media://interface/guild/gil_shape.ddj";

/// Row pitch and height. The manager's `256` of height over the slot
/// prototypes' 24-tall row gives **eleven** rows at a 23-unit pitch
/// (`11*23 + 1 = 254`), which is the same packing `guild.rs` reads out of its own
/// manager.
pub(in crate::plugins::hud) const ROW_PITCH: f32 = 23.0;
pub(super) const ROW_HEIGHT: f32 = 24.0;

/// The race mark both slot prototypes name, **16x16**.
const RACE_MARK_DDJ: &str = "media://interface/ifcommon/com_kindred_china16.ddj";
const EUROPE_MARK_DDJ: &str = "media://interface/ifcommon/com_kindred_europe16.ddj";

/// Whether a character is of the European race, by its row in the reference data
/// [F OpenVSRO, e404152d5].
pub(in crate::plugins::hud) fn is_european(tables: &Tables, model: u32) -> bool {
    let row = tables.character_data.get(&(model as i32));
    row.is_some_and(|row| row.code_name().starts_with("CHAR_EU"))
}

/// The mark of a character's race.
pub(super) fn race_mark(tables: &Tables, model: u32) -> &'static str {
    match is_european(tables, model) {
        true => EUROPE_MARK_DDJ,
        false => RACE_MARK_DDJ,
    }
}

/// A row's plate: three `com_bar01_` pieces, 4 px caps. The selected row swaps
/// to `com_bar01select_`, which is how the original marks the selection.
const ROW_BAR_DIR: &str = "media://interface/ifcommon/com_bar01_";
const ROW_BAR_SELECTED_DIR: &str = "media://interface/ifcommon/com_bar01select_";
const ROW_BAR_CAP: f32 = 4.0;

/// `GDR_FRIEND_COMMAND_BUTTON_1..3:CIFButton` (`:224`, `:205`, `:186`) and the
/// letter page's five, on `com_mid_button.ddj`, **88x24**, which has art for all
/// four states.
const COMMAND_X: f32 = 352.0;
const COMMAND_BTN_SIZE: (f32, f32) = (88.0, 24.0);
const COMMAND_BTN_DDJ: &str = "media://interface/ifcommon/com_mid_button.ddj";
/// The button of a window with a caption, measured.
pub(super) const WINDOW_BTN_SIZE: (f32, f32) = (76.0, 24.0);
const WINDOW_BTN_DDJ: &str = "media://interface/ifcommon/com_button.ddj";
/// `FontColor=255,255,245,218` on all of them.
const COMMAND_TEXT_COLOR: Color = Color::srgb(1.0, 245.0 / 255.0, 218.0 / 255.0);

/// Every control of both trees carries `FontIndex=0` = 12 px.
pub(super) const TEXT_FONT_INDEX: usize = 0;
/// `FontColor=255,239,218,164` on `GDR_FRIEND_NUMBER_STA` — the count's label.
pub(super) const LABEL_COLOR: Color = Color::srgb(239.0 / 255.0, 218.0 / 255.0, 164.0 / 255.0);
/// `FontColor=255,255,255,255` on the count, the header captions and the rows.
pub(super) const VALUE_COLOR: Color = Color::srgb(1.0, 1.0, 1.0);

/// The font of both pages, at the one size their trees ask for, rounded to a
/// whole pixel by the one rounding rule (`scale::text_px`).
pub(in crate::plugins::hud) fn text_font(fonts: &FontAssets, s: f32) -> TextFont {
    TextFont {
        font: fonts.two.clone().into(),
        font_size: FontSize::Px(text_px(font_index_px(TEXT_FONT_INDEX), s)),
        ..default()
    }
}

/// The player whom a press in the world picked, for a button that asks somebody.
#[derive(SystemParam)]
pub(in crate::plugins::hud) struct SelectedPlayer<'w, 's> {
    selected: Res<'w, SelectedEntity>,
    others: Query<'w, 's, (&'static NetworkId, &'static RemoteEntity)>,
    names: Query<'w, 's, &'static DisplayName>,
    riders: Query<'w, 's, (&'static RiderOf, &'static DisplayName)>,
}

impl SelectedPlayer<'_, '_> {
    pub(in crate::plugins::hud) fn id(&self) -> Option<u32> {
        match self.others.get(self.selected.0?) {
            Ok((id, RemoteEntity::Player)) => Some(id.0),
            _ => None,
        }
    }

    /// The name of the player, or of the one who rides on what was picked.
    pub(super) fn name(&self) -> Option<&str> {
        let picked = self.selected.0?;
        let name = match self.id() {
            Some(_) => self.names.get(picked).ok()?,
            None => self.riders.iter().find(|(mount, _)| mount.0 == picked)?.1,
        };
        Some(&name.0)
    }
}

/// Art stretched over `rect`, deaf to the pointer.
pub(super) fn image(
    asset_server: &AssetServer,
    rect: (f32, f32, f32, f32),
    s: f32,
    path: String,
) -> impl Bundle {
    (
        abs_node(rect, s),
        ImageNode {
            image: asset_server.load(path),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        Pickable::IGNORE,
    )
}

/// The caption of a header plate or a button: all of them are 24 tall and the
/// line 12, centred by hand because the caption is a child of an image node.
/// The buttons' own `ClientRect` says the same 6. One that is longer than its
/// plate stands over on both sides.
pub(in crate::plugins::hud) fn caption(
    text: &str,
    font: &TextFont,
    color: Color,
    s: f32,
) -> impl Bundle {
    (
        Text::new(text.to_string()),
        font.clone(),
        LineHeight::Px(text_px(font_index_px(TEXT_FONT_INDEX), s)),
        TextColor(color),
        TextLayout::justify(Justify::Center),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(-100.0),
            top: Val::Px(text_px(6.0, s)),
            width: Val::Percent(300.0),
            ..default()
        },
        Pickable::IGNORE,
    )
}

/// A plain `CIFStatic` label.
pub(super) fn label_static(
    rect: (f32, f32, f32, f32),
    text: String,
    color: Color,
    justify: Justify,
    font: &TextFont,
    s: f32,
) -> impl Bundle {
    (
        Text::new(text),
        font.clone(),
        TextColor(color),
        TextLayout::justify(justify),
        abs_node(rect, s),
        Pickable::IGNORE,
    )
}

/// A name or a number that keeps to its one line.
pub(super) fn value(
    rect: (f32, f32, f32, f32),
    text: String,
    font: &TextFont,
    s: f32,
) -> impl Bundle {
    (
        Text::new(text),
        font.clone(),
        TextColor(VALUE_COLOR),
        TextLayout::new(Justify::Left, LineBreak::NoWrap),
        abs_node(rect, s),
        Pickable::IGNORE,
    )
}

/// The frame, the command column's tiles and the list plate.
pub(super) fn spawn_base(page: &mut ChildSpawnerCommands, asset_server: &AssetServer, s: f32) {
    let (fx, fy, fw, fh) = FRAME_RECT;
    for ((x, y, w, h), piece) in ring(fw, fh, FRAME_PIECE) {
        let path = format!("{FRAME_DIR}{piece}.ddj");
        page.spawn(image(asset_server, (fx + x, fy + y, w, h), s, path));
    }
    page.spawn(tiles(asset_server, COMMAND_BG_RECT, s, BG_TILE_DDJ));
    spawn_list_plate(page, asset_server, s);
}

/// The black plate of a list with its trim.
pub(super) fn spawn_list_plate<'a>(
    page: &'a mut ChildSpawnerCommands<'_>,
    asset_server: &AssetServer,
    s: f32,
) -> EntityCommands<'a> {
    let mut plate = page.spawn((
        abs_node(LIST_PLATE_RECT, s),
        BackgroundColor(Color::BLACK),
        Pickable::IGNORE,
    ));
    plate.with_children(|plate| {
        let rect = (0.0, 0.0, LIST_PLATE_RECT.2, LIST_PLATE_RECT.3);
        spawn_blacksquare(plate, asset_server, rect, s);
    });
    plate
}

/// `: 12 / 20`: how many there are and may be `[F OpenVSRO, e404152d5]`.
pub(super) fn count_text(count: usize, most: usize) -> String {
    format!(": {count} / {most}")
}

/// The count over the command column, behind its label. `marker` is what the page
/// finds the [`TextSpan`] of the count by.
pub(super) fn spawn_count(
    page: &mut ChildSpawnerCommands,
    marker: impl Component,
    label: &str,
    count: String,
    font: &TextFont,
    s: f32,
) {
    let count = (TextSpan::new(count), font.clone(), TextColor(VALUE_COLOR));
    let label = format!("{label} ");
    page.spawn(label_static(
        COUNT_RECT,
        label,
        LABEL_COLOR,
        Justify::Left,
        font,
        s,
    ))
    .with_child((marker, count));
}

/// A button with a caption on the art of `path`, which has a file for each state.
pub(super) fn spawn_button<'a>(
    page: &'a mut ChildSpawnerCommands<'_>,
    asset_server: &AssetServer,
    rect: Area,
    path: &'static str,
    caption: impl Bundle,
    s: f32,
) -> EntityCommands<'a> {
    let style = ImageButtonStyle::from_base(asset_server, path, asset_server.load(path));
    let mut button = page.spawn(image(asset_server, rect, s, path.to_string()));
    button
        .insert((Button, Hovered::default(), Pickable::default()))
        .with_child(caption);
    if let Some(style) = style {
        button.insert(style);
    }
    button
}

/// One button of the command column with its caption. The page says what a press
/// does.
pub(super) fn spawn_command<'a>(
    page: &'a mut ChildSpawnerCommands<'_>,
    asset_server: &AssetServer,
    y: f32,
    text: &str,
    font: &TextFont,
    s: f32,
) -> EntityCommands<'a> {
    let (w, h) = COMMAND_BTN_SIZE;
    let caption = caption(text, font, COMMAND_TEXT_COLOR, s);
    let place = (COMMAND_X, y, w, h);
    spawn_button(page, asset_server, place, COMMAND_BTN_DDJ, caption, s)
}

/// A button of a window with its caption, at `x` and `y`. The window says what a press does.
pub(in crate::plugins::hud) fn spawn_window_button<'a>(
    window: &'a mut ChildSpawnerCommands<'_>,
    asset_server: &AssetServer,
    (x, y): (f32, f32),
    text: &str,
    font: &TextFont,
    s: f32,
) -> EntityCommands<'a> {
    let (w, h) = WINDOW_BTN_SIZE;
    let caption = caption(text, font, COMMAND_TEXT_COLOR, s);
    spawn_button(
        window,
        asset_server,
        (x, y, w, h),
        WINDOW_BTN_DDJ,
        caption,
        s,
    )
}

/// The 3 pieces of a row's plate over a rect: two caps and the middle.
pub(super) fn bar(rect: (f32, f32, f32, f32)) -> [((f32, f32, f32, f32), &'static str); 3] {
    let (x, y, w, h) = rect;
    let cap = ROW_BAR_CAP;
    [
        ((x, y, cap, h), "left"),
        ((x + cap, y, w - 2.0 * cap, h), "mid"),
        ((x + w - cap, y, cap, h), "right"),
    ]
}

/// [`spawn_controls`], with every plate of the tree black: its art is the trim alone.
pub(in crate::plugins::hud) fn spawn_tree<'a>(
    commands: &mut Commands,
    asset_server: &AssetServer,
    ui_strings: &ClientUiStrings,
    font: &TextFont,
    controls: impl IntoIterator<Item = &'a Element>,
    parent: Entity,
    s: f32,
) -> LayoutEntities {
    let controls: Vec<_> = controls.into_iter().collect();
    let all = controls.iter().copied();
    let parts = spawn_controls(commands, asset_server, ui_strings, font, all, parent, s);
    for control in controls {
        if matches!(art_of(control), Art::Frame { prefix } if prefix.ends_with(PLATE_ART)) {
            let plate = parts.by_name[&control.name];
            commands.entity(plate).insert(BackgroundColor(Color::BLACK));
        }
    }
    parts
}

/// A text, which scrolls where it is longer than its place, and its bar.
pub(in crate::plugins::hud) fn spawn_long_text(
    window: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    (place, bar): (Area, Area),
    text: impl Bundle,
    s: f32,
) {
    let mut list = spawn_scroll_list(window, asset_server, place, bar, ROW_PITCH, s);
    list.with_children(|list| {
        list.spawn((
            text,
            TextLayout::new(Justify::Left, LineBreak::WordOrCharacter),
            // As wide as its place and as high as its lines.
            Node {
                width: Val::Percent(100.0),
                flex_shrink: 0.0,
                align_self: AlignSelf::FlexStart,
                ..default()
            },
            Pickable::IGNORE,
        ));
    });
}

/// A list in the place of a scroll manager of the trees, with the bar on its right edge. A notch
/// of the wheel moves it by one row.
pub(in crate::plugins::hud) fn spawn_list<'a>(
    page: &'a mut ChildSpawnerCommands<'_>,
    asset_server: &AssetServer,
    (x, y, w, h): Area,
    s: f32,
) -> EntityCommands<'a> {
    let side = SCROLL_BAR_WIDTH;
    let place = (x, y, w - side, h);
    let bar = (x + w - side, y + side, side, h - 3.0 * side);
    spawn_scroll_list(page, asset_server, place, bar, ROW_PITCH, s)
}

/// The tooltip of a control, from its key in the text table.
pub(super) fn tip(ui_strings: &ClientUiStrings, (key, english): (&str, &str)) -> TooltipSource {
    TooltipSource(Tooltip::plain(ui_strings.get_or(key, english)))
}

/// Make `button` one that cannot be pressed, or one that can.
pub(super) fn set_locked(commands: &mut Commands, button: Entity, locks: bool) {
    let mut button = commands.entity(button);
    match locks {
        true => button.insert(InteractionDisabled),
        false => button.remove::<InteractionDisabled>(),
    };
}

/// [`spawn_list`] on a node that stands already. The answer says also how wide the rows are.
pub(super) fn spawn_list_on(
    commands: &mut Commands,
    asset_server: &AssetServer,
    place: Area,
    parent: Entity,
    s: f32,
) -> (Entity, f32) {
    let mut list = Entity::PLACEHOLDER;
    commands.entity(parent).with_children(|parent| {
        list = spawn_list(parent, asset_server, place, s).id();
    });
    (list, place.2 - SCROLL_BAR_WIDTH)
}

/// [`spawn_list_on`] in the place that the scroll manager `name` has in a tree, whose controls are
/// on `parent`.
pub(in crate::plugins::hud) fn spawn_tree_list(
    commands: &mut Commands,
    asset_server: &AssetServer,
    (tree, name): (&InterfaceText, &str),
    parent: Entity,
    s: f32,
) -> Option<(Entity, f32)> {
    let manager = section_with(tree, name).and_then(|section| control(section, name))?;
    let place = control_rect(manager);
    Some(spawn_list_on(commands, asset_server, place, parent, s))
}

/// Row number `row` of a list that is `width` wide; `picked` lights its plate.
pub(in crate::plugins::hud) fn spawn_row<'a>(
    commands: &'a mut Commands,
    asset_server: &AssetServer,
    (list, width): (Entity, f32),
    row: usize,
    picked: bool,
    s: f32,
) -> EntityCommands<'a> {
    let place = (0.0, row as f32 * ROW_PITCH, width, ROW_HEIGHT);
    let mut plate = commands.spawn((abs_node(place, s), Pickable::default(), ChildOf(list)));
    plate.with_children(|plate| {
        for (rect, piece) in bar((0.0, 0.0, width, ROW_HEIGHT)) {
            plate.spawn(image(asset_server, rect, s, bar_art(piece, picked)));
        }
    });
    plate
}

/// The row that the left button went down on; the other buttons pick none
/// [F OpenVSRO, e404152d5].
pub(super) fn pressed_row<'a, Row: Component>(
    press: &mut On<PointerPress>,
    rows: &'a Query<&Row>,
) -> Option<&'a Row> {
    press.propagate(false);
    let left = press.button == PointerButton::Primary;
    rows.get(press.entity).ok().filter(|_| left)
}

/// The art of one piece of a row's plate.
pub(super) fn bar_art(piece: &str, selected: bool) -> String {
    let dir = if selected {
        ROW_BAR_SELECTED_DIR
    } else {
        ROW_BAR_DIR
    };
    format!("{dir}{piece}.ddj")
}

/// The 8 pieces of a `*_wnd_` frame ring over a `w x h` box, at `p` px pieces.
pub(super) fn ring(w: f32, h: f32, p: f32) -> [((f32, f32, f32, f32), &'static str); 8] {
    [
        ((0.0, 0.0, p, p), "left_up"),
        ((p - 1.0, 0.0, w - 2.0 * p + 2.0, p), "mid_up"),
        ((w - p, 0.0, p, p), "right_up"),
        ((0.0, p - 1.0, p, h - 2.0 * p + 2.0), "left_side"),
        ((w - p, p - 1.0, p, h - 2.0 * p + 2.0), "right_side"),
        ((0.0, h - p, p, p), "left_down"),
        ((p - 1.0, h - p, w - 2.0 * p + 2.0, p), "mid_down"),
        ((w - p, h - p, p, p), "right_down"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every rect must stay inside the shared community page rect
    /// (`ifcommunity.txt` `13,61,451,320`): the pages are drawn *into* it, so a
    /// rect past it would mean a bad transcription.
    #[test]
    fn the_shared_parts_fit_the_page_rect() {
        let (pw, ph) = (451.0, 320.0);
        let (bw, bh) = COMMAND_BTN_SIZE;
        for (x, y, w, h) in [
            FRAME_RECT,
            LIST_PLATE_RECT,
            LIST_RECT,
            HEADER_CAP_RIGHT,
            COMMAND_BG_RECT,
            COUNT_RECT,
            (COMMAND_X, 171.0, bw, bh),
        ] {
            assert!(x + w <= pw, "rect {x},{y},{w},{h} overflows width");
            assert!(y + h <= ph, "rect {x},{y},{w},{h} overflows height");
        }
    }
}
