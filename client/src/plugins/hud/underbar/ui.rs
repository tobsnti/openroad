//! Underbar layout, interactions and refresh.
//!
//! Idea: like the other HUDs, every rect below is hand-transcribed from the
//! vanilla resinfo definitions (`ifunderbar.txt`, placed by ginterface.txt's
//! `GDR_UNDERBAR` — an 800x52 bar, bottom-centered) and uniformly scaled. The
//! bar art (`ub_window_01.ddj`) bakes in the slot sockets and gauge grooves;
//! slot cells are transparent hit areas over the sockets with an icon child,
//! the EXP/SP gauges are the clip-wrapper + percentage-fill recipe from the
//! player mini-info. Spawned programmatically (not bsn) because the slot
//! cells need Press/Release observers for the inventory drag interplay, like
//! the inventory grid. Quickslot content and progression numbers live in
//! `model.rs`; slot activation goes through `cast.rs`.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button};
use sro_ui::bind::WindowSpec;
use sro_ui::windows::Windows;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::textdata::skilldata::SkillDataRow;
use crate::assets::FontAssets;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::community::model::CommunityState;
use crate::plugins::hud::cooldown::{clock, Countdown};
use crate::plugins::hud::cos_command::companion_art;
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::gauge::{gauge_art_node, gauge_crop_node, gauge_fill_width, Glide};
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::{DragGhost, Wearer};
use crate::plugins::hud::inventory::use_on_item::PendingItemUse;
use crate::plugins::hud::layer;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::slot::{over_slot, SlotMark, StackCount, SLOT_SIZE};
use crate::plugins::hud::underbar::carry::{Carry, SlotDrag};
use crate::plugins::hud::underbar::cast::SlotUse;
use crate::plugins::hud::underbar::menu_popup;
use crate::plugins::hud::underbar::model::{
    PlayerProgress, QuickSlots, SlotAction, PAGES, SKILL_EXP_PER_SP,
};
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::player::Player;
use crate::plugins::skills::EquippedWeapon;
use crate::plugins::system_window::SystemMenu;
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;

// --- Layout constants (resinfo/ifunderbar.txt, window space) ----------------

/// ginterface.txt GDR_UNDERBAR Rect "112,684,800,52": an 800x52 bar,
/// horizontally centered, flush with the bottom screen edge.
pub const BAR_W: f32 = 800.0;
pub const BAR_H: f32 = 52.0;
const BAR_BG: &str = "media://interface/underbar/ub_window_01.ddj";
const UB_DIR: &str = "media://interface/underbar/";

// GDR_DECORATE_1/2 — flourishes outside the bar proper.
const DECO_LEFT_RECT: (f32, f32, f32, f32) = (-64.0, 0.0, 64.0, 52.0);
const DECO_RIGHT_RECT: (f32, f32, f32, f32) = (800.0, 0.0, 64.0, 52.0);
// GDR_DECORATE_3 — the backdrop of the raised menu-button cluster.
const MENU_BACKDROP_RECT: (f32, f32, f32, f32) = (677.0, -40.0, 112.0, 92.0);

// GDR_GAUGE_SP (fill art ub_sp_bar.ddj, 144x8) and GDR_STATIC_SP
// (FontColor 255,220,86, HAlign right).
const SP_BAR_RECT: (f32, f32, f32, f32) = (17.0, 11.0, 144.0, 8.0);
const SP_TEXT_RECT: (f32, f32, f32, f32) = (167.0, 9.0, 48.0, 12.0);
// GDR_STATIC_EXP (FontColor 241,255,220, HAlign center) — the percentage
// text overlay only.
const EXP_TEXT_RECT: (f32, f32, f32, f32) = (18.0, 31.0, 198.0, 12.0);
// The EXP gauge itself has no resinfo control — vanilla draws it in code as
// 10 segments, one 20x20 tile per socket: ub_exp_bar (earned, green),
// ub_exp_bar_50 (half-earned, orange); empty sockets stay bare (their look
// is baked into the bar art — the gray ub_exp_bar_0 tile is NOT drawn).
// Socket geometry measured from ub_window_01.ddj: interiors x 16..216 at a
// 20px pitch, groove rows y 25..44 (each tile's right edge column is
// transparent, letting the baked divider show through).
const EXP_SEGMENTS: u8 = 10;
const EXP_SEG_X: f32 = 16.0;
const EXP_SEG_Y: f32 = 25.0;
const EXP_SEG_SIZE: f32 = 20.0;

// GDR_TMPQS_0 — the special slot (badge "M", semantics unknown).
const SPECIAL_SLOT_RECT: (f32, f32, f32, f32) = (238.0, 11.0, 32.0, 32.0);
// GDR_TMPQS_1..10 — the visible page slots (pages 2-4 repeat these rects).
const SLOT_XS: [f32; 10] = [
    289.0, 325.0, 361.0, 397.0, 433.0, 469.0, 505.0, 541.0, 577.0, 613.0,
];
const SLOT_Y: f32 = 11.0;
// GDR_QS_NUMBER_1..9,0,M — the key badges at the slots' bottom-right.
const BADGE_XS: [f32; 10] = [
    311.0, 347.0, 383.0, 418.0, 455.0, 490.0, 527.0, 563.0, 599.0, 635.0,
];
const BADGE_M_X: f32 = 259.0;
const BADGE_Y: f32 = 32.0;
const BADGE_W: f32 = 8.0;
const BADGE_H: f32 = 12.0;
// GDR_QS_INIDCTION — the arrow ring around the armed slot (slot rect - 4px).
const ARROW_SIZE: f32 = 40.0;
const ARROW_INSET: f32 = 4.0;
const ARROW_Y: f32 = 8.0;

// GDR_BTN_QUICKSLOTUP/-DOWN and GDR_STATIC_QUICKSLOT (the page digit).
const UP_ARROW_RECT: (f32, f32, f32, f32) = (652.0, 9.0, 20.0, 12.0);
const DOWN_ARROW_RECT: (f32, f32, f32, f32) = (652.0, 33.0, 20.0, 12.0);
const PAGE_DIGIT_RECT: (f32, f32, f32, f32) = (653.0, 22.0, 17.0, 11.0);

// The raised button cluster (negative y = above the bar) + the mall button.
const MENU_BTN_RECT: (f32, f32, f32, f32) = (688.0, -17.0, 60.0, 56.0);
const COMMUNITY_BTN_RECT: (f32, f32, f32, f32) = (738.0, -34.0, 24.0, 24.0);
const OPTION_BTN_RECT: (f32, f32, f32, f32) = (757.0, -15.0, 24.0, 24.0);
const MALL_BTN_RECT: (f32, f32, f32, f32) = (749.0, 12.0, 36.0, 36.0);

const EXP_TEXT_COLOR: Color = Color::srgb_u8(241, 255, 220);
const SP_TEXT_COLOR: Color = Color::srgb_u8(255, 220, 86);
/// All 76 blocks of `ifunderbar.txt` carry `FontIndex=0` = 9 pt = 12 px
/// ([`font_index_px`]), and the two gauge readouts corroborate it exactly:
/// `GDR_STATIC_EXP` (`:886`, index on `:892`) is `198x12` and `GDR_STATIC_SP`
/// (`:924`, `:930`) is `48x12` — one 12 px line each. The 9 px here was that
/// legend's *point* value used as pixels. The page digit's `17x11` box and the
/// cooldown overlay (no authored text block at all) ride along on the same
/// size, which is what the tree's one answer implies.
const TEXT_FONT_SIZE: f32 = font_index_px(0);

// --- Markers ----------------------------------------------------------------

#[derive(Component)]
pub struct UnderbarRoot;
/// The 800x52 bar node itself. Bar-local absolute children hang off this, so
/// the menu popup (which is placed at a negative y, above the bar) needs it.
#[derive(Component)]
pub struct UnderbarBody;
#[derive(Component)]
pub struct UbExpText;
/// One EXP gauge segment with its index (0-9).
#[derive(Component)]
pub struct UbExpSegment(pub u8);
#[derive(Component)]
pub struct UbSpText;
#[derive(Component)]
pub struct UbSpFill;
/// A visible page slot cell with its column index (0-9).
#[derive(Component)]
pub struct UbSlotCell(pub u8);
/// The special "M" slot cell.
#[derive(Component)]
pub struct UbSpecialSlotCell;
/// The icon image inside a slot cell (hidden when the slot is empty).
#[derive(Component)]
pub struct UbSlotIcon;
#[derive(Component)]
pub struct UbArrowIndicator;
#[derive(Component)]
pub struct UbPageDigit;
#[derive(Component)]
pub struct UbPageUpButton;
#[derive(Component)]
pub struct UbPageDownButton;

// --- Spawn / cleanup --------------------------------------------------------

pub fn spawn_underbar(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut quickslots: ResMut<QuickSlots>,
    mut progress: ResMut<PlayerProgress>,
) {
    let Ok(camera) = cam_query.single() else {
        warn!("underbar: no 2d camera to attach to");
        return;
    };
    // fresh session state (mirrors spawn_mini_info's vitals reset)
    *quickslots = QuickSlots::default();
    *progress = PlayerProgress::default();

    let s = hud_scale();

    // full-width bottom anchor centering the fixed-size bar
    commands
        .spawn((
            UnderbarRoot,
            Name::from("Underbar"),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                bottom: Val::Px(0.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            layer::STANDING,
            Pickable::IGNORE,
            UiTargetCamera(camera),
        ))
        .with_children(|wrap| {
            wrap.spawn((
                UnderbarBody,
                Node {
                    width: Val::Px(BAR_W * s),
                    height: Val::Px(BAR_H * s),
                    ..default()
                },
                ImageNode {
                    image: asset_server.load(BAR_BG),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
            ))
            .with_children(|bar| spawn_bar_content(bar, &asset_server, &fonts));
        });
}

pub fn cleanup_underbar(
    mut commands: Commands,
    roots: Query<Entity, With<UnderbarRoot>>,
    mut drag: ResMut<SlotDrag>,
) {
    *drag = SlotDrag::default();
    for entity in roots.iter() {
        commands.entity(entity).despawn();
    }
}

fn spawn_bar_content(
    bar: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
) {
    let s = hud_scale();

    // decorations first so everything else draws on top
    for (rect, stem) in [
        (DECO_LEFT_RECT, "ub_deco_left"),
        (DECO_RIGHT_RECT, "ub_deco_right"),
        (MENU_BACKDROP_RECT, "ub_window_02"),
    ] {
        bar.spawn((
            abs_node(rect, s),
            ImageNode {
                image: asset_server.load(format!("{UB_DIR}{stem}.ddj")),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
        ));
    }

    // SP gauge: the shared three-node crop recipe (`hud::gauge`) — track,
    // crop (the fill), art pinned at its native 144x8 so `ub_sp_bar`'s border
    // columns 0-1 / 142-143 stay put instead of travelling inward.
    let (_, _, sp_w, sp_h) = SP_BAR_RECT;
    bar.spawn((clip_node(SP_BAR_RECT, s), Pickable::IGNORE))
        .with_children(|clip| {
            clip.spawn((
                UbSpFill,
                Glide::at(1.0),
                gauge_crop_node(gauge_fill_width(1.0, sp_w * s), sp_h * s),
                Pickable::IGNORE,
            ))
            .with_children(|crop| {
                crop.spawn((
                    gauge_art_node(sp_w * s, sp_h * s),
                    ImageNode {
                        image: asset_server.load(format!("{UB_DIR}ub_sp_bar.ddj")),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    Pickable::IGNORE,
                ));
            });
        });

    // EXP gauge: one tile node per socket, art picked by refresh_underbar
    for segment in 0..EXP_SEGMENTS {
        bar.spawn((
            UbExpSegment(segment),
            abs_node(
                (
                    EXP_SEG_X + segment as f32 * EXP_SEG_SIZE,
                    EXP_SEG_Y,
                    EXP_SEG_SIZE,
                    EXP_SEG_SIZE,
                ),
                s,
            ),
            ImageNode {
                image: asset_server.load(format!("{UB_DIR}ub_exp_bar.ddj")),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Visibility::Hidden,
            Pickable::IGNORE,
        ));
    }

    // gauge text overlays
    spawn_text(
        bar,
        UbSpText,
        SP_TEXT_RECT,
        SP_TEXT_COLOR,
        Justify::Right,
        fonts,
    );
    spawn_text(
        bar,
        UbExpText,
        EXP_TEXT_RECT,
        EXP_TEXT_COLOR,
        Justify::Center,
        fonts,
    )
    // for its tooltip (`exp_tip`)
    .insert(Pickable::default());

    // the special "M" slot + the 10 page slots, each a transparent hit area
    // over the socket baked into the bar art (Hovered feeds the skill
    // tooltip, see `update_skill_tooltip`)
    bar.spawn((
        UbSpecialSlotCell,
        Hovered::default(),
        abs_node(SPECIAL_SLOT_RECT, s),
    ))
    .observe(on_slot_press)
    .observe(on_slot_right_press)
    .observe(on_slot_release)
    .with_children(|cell| spawn_slot_icon(cell, asset_server));
    for (column, x) in SLOT_XS.iter().enumerate() {
        bar.spawn((
            UbSlotCell(column as u8),
            Hovered::default(),
            abs_node((*x, SLOT_Y, SLOT_SIZE, SLOT_SIZE), s),
        ))
        .observe(on_slot_press)
        .observe(on_slot_right_press)
        .observe(on_slot_click)
        .observe(on_slot_drag)
        .observe(on_slot_release)
        .with_children(|cell| spawn_slot_icon(cell, asset_server));
    }

    // key badges over the slots' bottom-right corners
    let badge = |stem: &str| format!("{UB_DIR}ub_number_{stem}.ddj");
    bar.spawn((
        abs_node((BADGE_M_X, BADGE_Y, BADGE_W, BADGE_H), s),
        ImageNode {
            image: asset_server.load(badge("m")),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        Pickable::IGNORE,
    ));
    for (column, x) in BADGE_XS.iter().enumerate() {
        // key 1..9,0 for columns 0..9
        let stem = ((column + 1) % 10).to_string();
        bar.spawn((
            abs_node((*x, BADGE_Y, BADGE_W, BADGE_H), s),
            ImageNode {
                image: asset_server.load(badge(&stem)),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
    }

    // the armed-slot arrow ring, positioned by refresh_underbar
    bar.spawn((
        UbArrowIndicator,
        abs_node(
            (SLOT_XS[0] - ARROW_INSET, ARROW_Y, ARROW_SIZE, ARROW_SIZE),
            s,
        ),
        ImageNode {
            image: asset_server.load(format!("{UB_DIR}ub_slot_arrow.ddj")),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        Visibility::Hidden,
        Pickable::IGNORE,
    ));

    // page up/down arrows + the page digit between them
    spawn_image_button(bar, asset_server, UP_ARROW_RECT, "ub_up_arrow")
        .insert(UbPageUpButton)
        .observe(|_: On<Activate>, mut qs: ResMut<QuickSlots>| {
            if qs.page + 1 < PAGES {
                qs.page += 1;
            }
        });
    spawn_image_button(bar, asset_server, DOWN_ARROW_RECT, "ub_down_arrow")
        .insert(UbPageDownButton)
        .observe(|_: On<Activate>, mut qs: ResMut<QuickSlots>| {
            if qs.page > 0 {
                qs.page -= 1;
            }
        });
    spawn_text(
        bar,
        UbPageDigit,
        PAGE_DIGIT_RECT,
        Color::WHITE,
        Justify::Center,
        fonts,
    );

    // the raised button cluster + the item mall button. Menu, Community,
    // Option and Mall all open their windows; nothing here logs a stub any
    // more.
    spawn_image_button(bar, asset_server, MENU_BTN_RECT, "ub_menu_button").observe(on_menu_button);
    spawn_image_button(bar, asset_server, COMMUNITY_BTN_RECT, "ub_community_button")
        .observe(|_: On<Activate>, mut community: ResMut<CommunityState>| community.toggle_guild());
    spawn_image_button(bar, asset_server, OPTION_BTN_RECT, "ub_option_button")
        .observe(on_option_button);
    spawn_image_button(bar, asset_server, MALL_BTN_RECT, "ub_mall_button").observe(
        |_: On<Activate>, mut mall: ResMut<crate::plugins::hud::item_mall::ItemMallState>| {
            mall.open = !mall.open;
        },
    );
}

fn clip_node(rect: (f32, f32, f32, f32), s: f32) -> Node {
    Node {
        overflow: Overflow::clip(),
        ..abs_node(rect, s)
    }
}

fn spawn_slot_icon(cell: &mut ChildSpawnerCommands, asset_server: &AssetServer) {
    cell.spawn((
        UbSlotIcon,
        over_slot(),
        ImageNode {
            image: Handle::default(),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        Visibility::Hidden,
        Pickable::IGNORE,
    ));
    cell.spawn(clock(asset_server))
        .with_child(Countdown::default());
    cell.spawn(SlotMark::default());
    cell.spawn(StackCount::default());
}

fn spawn_text<'a>(
    bar: &'a mut ChildSpawnerCommands,
    marker: impl Component,
    rect: (f32, f32, f32, f32),
    color: Color,
    justify: Justify,
    fonts: &FontAssets,
) -> EntityCommands<'a> {
    let s = hud_scale();
    let justify_content = match justify {
        Justify::Right => JustifyContent::FlexEnd,
        Justify::Center => JustifyContent::Center,
        _ => JustifyContent::FlexStart,
    };
    // Rounded once and used twice: the size and its line box are the same whole
    // pixel (`scale::text_px`, and `font_index_px`'s "One-line boxes").
    let size = text_px(TEXT_FONT_SIZE, hud_scale());
    bar.spawn((
        marker,
        Text::new(""),
        TextFont {
            font: fonts.nine.clone().into(),
            font_size: FontSize::Px(size),
            ..default()
        },
        // Every rect this helper is called with is one line in the tree —
        // `GDR_STATIC_EXP` `198x12`, `GDR_STATIC_SP` `48x12`, the page digit
        // `17x11` — so the line box is the font size rather than Bevy's 1.2
        // (see `font_index_px`'s "One-line boxes"). The digit's box stays a
        // pixel under its line, which is the tree's own tightness.
        LineHeight::Px(size),
        TextColor(color),
        TextLayout::justify(justify),
        Node {
            justify_content,
            ..abs_node(rect, s)
        },
        Pickable::IGNORE,
    ))
}

/// A game-styled button in the inventory's programmatic idiom: `Button` +
/// `ImageButtonStyle` (art swap by `sro_ui::skin::update_image_button_visuals`).
fn spawn_image_button<'a>(
    bar: &'a mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    rect: (f32, f32, f32, f32),
    stem: &str,
) -> EntityCommands<'a> {
    let style = ImageButtonStyle {
        normal: asset_server.load(format!("{UB_DIR}{stem}.ddj")),
        hover: asset_server.load(format!("{UB_DIR}{stem}_focus.ddj")),
        press: asset_server.load(format!("{UB_DIR}{stem}_press.ddj")),
        ..Default::default()
    };
    bar.spawn((
        Button,
        Hovered::default(),
        abs_node(rect, hud_scale()),
        ImageNode {
            image: style.normal.clone(),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        style,
    ))
}

// --- Interactions -----------------------------------------------------------

/// Left press on a slot cell: puts down what is carried. Otherwise it uses the slot, one of
/// the ten once the button is up again ([`on_slot_click`]), as a drag lifts what is on it.
///
/// The original's left button only drags; it is the right one that uses
/// ([`on_slot_right_press`]) [F OpenVSRO, e404152d5]. **Ours**, `input.left_click_uses_slot`:
/// the left one uses too, as everywhere else on the screen. While an item waits for its target
/// it only ends the wait, as the right one does.
#[allow(clippy::too_many_arguments)]
pub fn on_slot_press(
    mut press: On<PointerPress>,
    cells: Query<&UbSlotCell>,
    special: Query<(), With<UbSpecialSlotCell>>,
    mut quickslots: ResMut<QuickSlots>,
    mut inv_state: ResMut<InventoryState>,
    mut slot_drag: ResMut<SlotDrag>,
    inventories: Query<&Inventory, With<Player>>,
    ghosts: Query<Entity, With<DragGhost>>,
    mut pending_use: ResMut<PendingItemUse>,
    config: Res<ClientConfig>,
    mut slot_use: SlotUse,
    mut commands: Commands,
) {
    press.propagate(false);
    if press.button != PointerButton::Primary {
        return;
    }
    if quickslots.pending_activate.is_some() {
        quickslots.pending_activate = None;
    }
    if inv_state.drag.is_some() || slot_drag.action.is_some() {
        // the second click of the inventory's click-carry lands here
        drop_assign(
            press.entity,
            &cells,
            &special,
            &mut quickslots,
            &mut inv_state,
            &mut slot_drag,
            &inventories,
            &ghosts,
            &mut commands,
        );
        return;
    }
    if !config.input.left_click_uses_slot {
        return;
    }
    if pending_use.is_armed() {
        pending_use.0 = None;
        return;
    }
    if let Ok(cell) = cells.get(press.entity) {
        quickslots.pending_activate = Some(quickslots.slot_at(cell.0));
    } else if special.contains(press.entity) {
        if let Some(action) = quickslots.special {
            slot_use.activate(action);
        }
    }
}

/// The left button went up on the slot it went down on: use it. The click that puts something
/// down ends here too and uses nothing.
pub fn on_slot_click(
    mut click: On<PointerClick>,
    cells: Query<&UbSlotCell>,
    mut quickslots: ResMut<QuickSlots>,
    time: Res<Time>,
    mut slot_use: SlotUse,
) {
    click.propagate(false);
    if click.button != PointerButton::Primary {
        return;
    }
    let Ok(cell) = cells.get(click.entity) else {
        return;
    };
    let index = quickslots.slot_at(cell.0);
    if quickslots.pending_activate.take() != Some(index) {
        return;
    }
    if let Some(action) = quickslots.visible(cell.0) {
        quickslots.arm(index, time.elapsed_secs_f64());
        slot_use.activate(action);
    }
}

/// Right press on a slot cell: use the slot at once and arm it, as its number key does
/// [F OpenVSRO, e404152d5]. While an item waits for its target the press only ends the wait, as
/// in the bag. While something is carried it does nothing: the carry has its own way out.
///
/// That the ring lights on every page is **ours**. The original lights it for a right click on
/// the first page only, as the slots of its pages 2 to 4 are numbered 11 to 40, past the ten
/// that light it; one rule for key and button is plainer.
#[allow(clippy::too_many_arguments)]
pub fn on_slot_right_press(
    press: On<PointerPress>,
    cells: Query<&UbSlotCell>,
    special: Query<(), With<UbSpecialSlotCell>>,
    mut quickslots: ResMut<QuickSlots>,
    inv_state: Res<InventoryState>,
    slot_drag: Res<SlotDrag>,
    mut pending_use: ResMut<PendingItemUse>,
    time: Res<Time>,
    mut slot_use: SlotUse,
) {
    if press.button != PointerButton::Secondary
        || inv_state.drag.is_some()
        || slot_drag.action.is_some()
    {
        return;
    }
    if pending_use.is_armed() {
        pending_use.0 = None;
    } else if let Ok(cell) = cells.get(press.entity) {
        let index = quickslots.slot_at(cell.0);
        if let Some(action) = quickslots.visible(cell.0) {
            quickslots.arm(index, time.elapsed_secs_f64());
            slot_use.activate(action);
        }
    } else if special.contains(press.entity) {
        if let Some(action) = quickslots.special {
            slot_use.activate(action);
        }
    }
}

/// Dragging a skill or an item off its slot lifts it into the shared carry: drop
/// it on another slot and the two change places, release it anywhere else to
/// discard it (vanilla drag-out removal). It stays while the pointer is on the
/// slot, so that a click may move a little.
pub fn on_slot_drag(
    mut drag: On<PointerDrag>,
    cells: Query<(&UbSlotCell, &Hovered)>,
    mut quickslots: ResMut<QuickSlots>,
    mut carry: Carry,
) {
    drag.propagate(false);
    let Ok((cell, hovered)) = cells.get(drag.entity) else {
        return;
    };
    if drag.button != PointerButton::Primary || hovered.get() || carry.holds_something() {
        return;
    }
    let Some(action) = quickslots.visible(cell.0) else {
        return;
    };
    let index = quickslots.slot_at(cell.0);
    quickslots.slots[usize::from(index)] = None;
    quickslots.pending_activate = None;
    carry.lift(action, Some(index), drag.pointer.position);
}

/// Release on a slot cell: completes a classic hold-drag from the inventory
/// or the skill window.
#[allow(clippy::too_many_arguments)]
pub fn on_slot_release(
    mut release: On<PointerRelease>,
    cells: Query<&UbSlotCell>,
    special: Query<(), With<UbSpecialSlotCell>>,
    mut quickslots: ResMut<QuickSlots>,
    mut inv_state: ResMut<InventoryState>,
    mut slot_drag: ResMut<SlotDrag>,
    inventories: Query<&Inventory, With<Player>>,
    ghosts: Query<Entity, With<DragGhost>>,
    mut commands: Commands,
) {
    release.propagate(false);
    if release.button != PointerButton::Primary
        || (inv_state.drag.is_none() && slot_drag.action.is_none())
    {
        return;
    }
    drop_assign(
        release.entity,
        &cells,
        &special,
        &mut quickslots,
        &mut inv_state,
        &mut slot_drag,
        &inventories,
        &ghosts,
        &mut commands,
    );
}

/// Assign the carried item/skill to the slot cell under the pointer and end
/// the carry locally — deliberately WITHOUT a server move request, the item
/// stays in the bag (quickslot assignments are client-side references).
#[allow(clippy::too_many_arguments)]
fn drop_assign(
    target: Entity,
    cells: &Query<&UbSlotCell>,
    special: &Query<(), With<UbSpecialSlotCell>>,
    quickslots: &mut QuickSlots,
    inv_state: &mut InventoryState,
    slot_drag: &mut SlotDrag,
    inventories: &Query<&Inventory, With<Player>>,
    ghosts: &Query<Entity, With<DragGhost>>,
    commands: &mut Commands,
) {
    // what comes from the skill window or was lifted off another slot wins
    // over an item carry
    if let Some(action) = slot_drag.action.take() {
        let from = slot_drag.from.take();
        if let Ok(cell) = cells.get(target) {
            let index = quickslots.slot_at(cell.0);
            quickslots.put(Some(index), action, from);
            debug!("underbar: assigned {action:?} to quickslot {index}");
        } else if special.contains(target) {
            quickslots.put(None, action, from);
            debug!("underbar: assigned {action:?} to the special slot");
        }
        for ghost in ghosts.iter() {
            commands.entity(ghost).despawn();
        }
        return;
    }
    let Some(source) = inv_state.drag else {
        return;
    };
    // equipment sources keep carrying (only bag items are assignable)
    if source < BAG_FIRST_SLOT {
        return;
    }
    if let Some(item) = inventories.single().ok().and_then(|inv| inv.get(source)) {
        let action = Some(SlotAction::Item {
            ref_id: item.ref_id,
        });
        if let Ok(cell) = cells.get(target) {
            let index = quickslots.slot_at(cell.0);
            quickslots.slots[index as usize] = action;
            debug!(
                "underbar: assigned item {} to quickslot {}",
                item.ref_id, index
            );
        } else if special.contains(target) {
            quickslots.special = action;
            debug!(
                "underbar: assigned item {} to the special slot",
                item.ref_id
            );
        }
    }
    inv_state.drag = None;
    for ghost in ghosts.iter() {
        commands.entity(ghost).despawn();
    }
}

/// Expire the ring around the slot used last: hold it lit, fade it out, then disarm.
///
/// It cannot live in [`refresh_underbar`], which only runs when
/// [`underbar_needs_refresh`] sees a changed resource — a fade is exactly the
/// case where nothing changed. So this runs every frame like
/// `cooldown::update_cooldown_overlays` does over the same cells, and touches
/// [`QuickSlots`] only on the single frame it disarms, which is what wakes
/// `refresh_underbar` up to hide the ring.
pub fn fade_armed_slot(
    time: Res<Time>,
    config: Res<ClientConfig>,
    mut quickslots: ResMut<QuickSlots>,
    mut arrows: Query<&mut ImageNode, With<UbArrowIndicator>>,
) {
    let hold = config.hud.quickslot_arm_hold_seconds;
    let fade = config.hud.quickslot_arm_fade_seconds;
    // A negative hold would expire the ring before it was ever drawn; treat it
    // as the "never expires" escape hatch rather than a broken bar.
    if hold < 0.0 || fade < 0.0 {
        return;
    }
    let Some(progress) = quickslots.arm_fade(time.elapsed_secs_f64(), hold, fade) else {
        return;
    };
    // `arm_fade` reads through `Deref`, so the resource is only marked changed
    // by the `disarm()` above — one frame, not every frame the ring is up.
    // Writing it each frame would re-run the whole underbar refresh.
    if progress >= 1.0 {
        quickslots.disarm();
        return;
    }
    for mut image in arrows.iter_mut() {
        let alpha = 1.0 - progress;
        if image.color.alpha() != alpha {
            image.color.set_alpha(alpha);
        }
    }
}

/// The Option button toggles the Esc/system window (same behavior as Esc
/// without a target selected).
/// The MENU button toggles the 4th-gen menu popup (`menu_popup.rs`), which
/// replaces the "not implemented yet" stub this button used to carry.
fn on_menu_button(
    _: On<Activate>,
    bars: Query<Entity, With<UnderbarBody>>,
    popups: Query<Entity, With<menu_popup::MenuPopupRoot>>,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(bar) = bars.single() else {
        warn!("underbar: no bar body for the menu popup");
        return;
    };
    menu_popup::toggle_menu_popup(
        bar,
        popups.iter().next(),
        &asset_server,
        &fonts,
        &ui_strings,
        hud_scale(),
        &mut commands,
    );
}

fn on_option_button(_: On<Activate>, mut windows: Windows) {
    windows.toggle(SystemMenu::ID);
}

// --- Refresh ----------------------------------------------------------------

/// Run condition: state or a consulted table changed, or the bar was just
/// (re)spawned.
pub fn underbar_needs_refresh(
    quickslots: Res<QuickSlots>,
    progress: Res<PlayerProgress>,
    tables: Res<Tables>,
    fresh: Query<(), Added<UnderbarRoot>>,
) -> bool {
    quickslots.is_changed() || progress.is_changed() || tables.is_changed() || !fresh.is_empty()
}

pub(super) fn icon_path(action: SlotAction, tables: &Tables) -> Option<String> {
    match action {
        SlotAction::Skill { ref_id } => tables.skill_data.get(&(ref_id as i32))?.icon_path(),
        SlotAction::Item { ref_id } => tables.item_data.get(&(ref_id as i32))?.icon_path(),
        SlotAction::Action { command } => {
            let command = tables.action_commands.get(command)?;
            Some(sro_textdata::media_path(&command.icon))
        }
        SlotAction::Companion { command } => companion_art(command),
    }
}

/// Writes on a slot with an item how many pieces the stack has that it takes from.
/// What is worn has no number there [F OpenVSRO, e404152d5:
/// CIFSlotWithHelp::CanRenderOverlapCount].
pub fn count_stacks(
    quickslots: Res<QuickSlots>,
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    cells: Query<(&UbSlotCell, &Children)>,
    special_cells: Query<&Children, With<UbSpecialSlotCell>>,
    mut counts: Query<&mut StackCount>,
) {
    let inventory = inventories.single().ok();
    let stack = |action: Option<SlotAction>| {
        let (Some(SlotAction::Item { ref_id }), Some(inventory)) = (action, inventory) else {
            return None;
        };
        let slot = inventory.slot_of(ref_id)?;
        inventory.get(slot).filter(|_| slot >= BAG_FIRST_SLOT)
    };
    let mut write = |children: &Children, action: Option<SlotAction>| {
        let count = StackCount::of(stack(action), &tables.item_data);
        for child in children {
            if let Ok(mut shown) = counts.get_mut(*child) {
                shown.set_if_neq(count);
            }
        }
    };
    for (cell, children) in &cells {
        write(children, quickslots.visible(cell.0));
    }
    for children in &special_cells {
        write(children, quickslots.special);
    }
}

/// Marks a piece of equipment as it is marked in the bag.
pub fn mark_slots(
    quickslots: Res<QuickSlots>,
    inventories: Query<&Inventory, With<Player>>,
    wearer: Wearer,
    cells: Query<(&UbSlotCell, &Children)>,
    special_cells: Query<&Children, With<UbSpecialSlotCell>>,
    mut marks: Query<&mut SlotMark>,
) {
    let Ok(inventory) = inventories.single() else {
        return;
    };
    let cells = cells
        .iter()
        .map(|(cell, children)| (quickslots.visible(cell.0), children));
    let special = special_cells
        .iter()
        .map(|children| (quickslots.special, children));
    for (action, children) in cells.chain(special) {
        let slot = match action {
            Some(SlotAction::Item { ref_id }) => inventory.slot_of(ref_id),
            _ => None,
        };
        let item = slot.and_then(|slot| inventory.get(slot));
        wearer.mark(item, inventory).put(children, &mut marks);
    }
}

/// The least of its MP, in percent, that a skill costs in a whole set of garments
/// [V original server]. Under it a skill is out of reach. Above it the client cannot tell: it does
/// not know all that saves MP, and a wrong "no" is worse than none.
const LEAST_MP_PERCENT: u32 = 80;
/// The picture of a skill that the MP do not reach for, and of one for another weapon.
const NO_MP: Color = Color::srgb(0.35, 0.45, 1.0);
const OTHER_WEAPON: Color = Color::srgb(0.35, 0.35, 0.35);

/// How a skill looks on its slot. The weapon comes first: a potion does not help there.
fn skill_tint(row: &SkillDataRow, weapon: Option<u8>, mp: u32) -> Color {
    // who names gear (`reqi`) wants that, whatever the weapon
    let named = row.required_weapons().filter(|_| !row.carries("reqi"));
    if let (Some((one, other)), Some(weapon)) = (named, weapon) {
        if weapon != one && weapon != other {
            return OTHER_WEAPON;
        }
    }
    match mp < row.mp_cost() * LEAST_MP_PERCENT / 100 {
        true => NO_MP,
        false => Color::WHITE,
    }
}

/// Colours the skills that cannot be used now, before the player presses in vain
/// (`hud.slot_shows_lack`). The press still goes out: the server alone decides.
pub fn show_what_lacks(
    config: Res<ClientConfig>,
    quickslots: Res<QuickSlots>,
    (vitals, weapon, tables): (Res<PlayerVitals>, Res<EquippedWeapon>, Res<Tables>),
    cells: Query<(&UbSlotCell, &Children)>,
    special_cells: Query<&Children, With<UbSpecialSlotCell>>,
    mut icons: Query<&mut ImageNode, With<UbSlotIcon>>,
) {
    let cells = cells
        .iter()
        .map(|(cell, children)| (quickslots.visible(cell.0), children));
    let special = special_cells
        .iter()
        .map(|children| (quickslots.special, children));
    for (action, children) in cells.chain(special) {
        let row = match action {
            Some(SlotAction::Skill { ref_id }) if config.hud.slot_shows_lack => {
                tables.skill_data.get(&(ref_id as i32))
            }
            _ => None,
        };
        let tint = row.map_or(Color::WHITE, |row| skill_tint(row, weapon.class, vitals.mp));
        for child in children {
            if let Ok(mut icon) = icons.get_mut(*child) {
                if icon.color != tint {
                    icon.color = tint;
                }
            }
        }
    }
}

/// Push [`QuickSlots`] + [`PlayerProgress`] into the bar: slot icons, the
/// arrow ring, page digit and arrow art, EXP/SP texts and fills.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn refresh_underbar(
    quickslots: Res<QuickSlots>,
    progress: Res<PlayerProgress>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    cells: Query<(&UbSlotCell, &Children)>,
    special_cells: Query<&Children, With<UbSpecialSlotCell>>,
    (exp_text_q, sp_text_q, page_digit_q, mut sp_fills, up_button_q, down_button_q): (
        Query<Entity, With<UbExpText>>,
        Query<Entity, With<UbSpText>>,
        Query<Entity, With<UbPageDigit>>,
        Query<&mut Glide, With<UbSpFill>>,
        Query<Entity, With<UbPageUpButton>>,
        Query<Entity, With<UbPageDownButton>>,
    ),
    mut arrows: Query<(&mut Node, &mut Visibility, &mut ImageNode), With<UbArrowIndicator>>,
    mut icons: Query<
        (&mut ImageNode, &mut Visibility),
        (With<UbSlotIcon>, Without<UbArrowIndicator>),
    >,
    mut segments: Query<
        (&UbExpSegment, &mut ImageNode, &mut Visibility),
        (Without<UbSlotIcon>, Without<UbArrowIndicator>),
    >,
    mut texts: Query<&mut Text>,
    mut buttons: Query<
        (&mut ImageButtonStyle, &mut ImageNode),
        (
            Without<UbSlotIcon>,
            Without<UbArrowIndicator>,
            Without<UbExpSegment>,
        ),
    >,
) {
    let level_data = &tables.level_data;
    let mut paint = |children: &Children, action: Option<SlotAction>| {
        let icon = action.and_then(|action| icon_path(action, &tables));
        for child in children.iter() {
            if let Ok((mut image, mut visibility)) = icons.get_mut(child) {
                match &icon {
                    Some(path) => {
                        image.image = asset_server.load(path.clone());
                        *visibility = Visibility::Inherited;
                    }
                    None => *visibility = Visibility::Hidden,
                }
            }
        }
    };
    for (cell, children) in cells.iter() {
        paint(children, quickslots.visible(cell.0));
    }
    for children in special_cells.iter() {
        paint(children, quickslots.special);
    }

    // arrow ring: visible only when the armed slot shows
    let armed_column = quickslots
        .armed
        .and_then(|index| quickslots.column_of(index));
    for (mut node, mut visibility, mut image) in arrows.iter_mut() {
        match armed_column {
            Some(column) => {
                node.left = Val::Px((SLOT_XS[column as usize] - ARROW_INSET) * hud_scale());
                *visibility = Visibility::Inherited;
                // Re-show at full opacity: `fade_armed_slot` leaves the alpha
                // wherever the last fade ended, and this runs on every arming.
                if image.color.alpha() != 1.0 {
                    image.color.set_alpha(1.0);
                }
            }
            None => *visibility = Visibility::Hidden,
        }
    }

    let mut set_text = |entity: Entity, value: String| {
        if let Ok(mut text) = texts.get_mut(entity) {
            if text.0 != value {
                text.0 = value;
            }
        }
    };
    for entity in page_digit_q.iter() {
        set_text(entity, (quickslots.page + 1).to_string());
    }

    // EXP: percentage of the current level's requirement (leveldata is
    // byte-identical to the server's Media.pk2, so this matches the server).
    let (exp_label, exp_fill) = match level_data.max_exp(progress.level) {
        Some(max) if max > 0 => {
            let fraction = (progress.exp_offset as f64 / max as f64).clamp(0.0, 1.0);
            (format!("{:.2}%", fraction * 100.0), fraction as f32)
        }
        _ => (String::from("-"), 0.0),
    };
    for entity in exp_text_q.iter() {
        set_text(entity, exp_label.clone());
    }
    // per-segment art: earned tiles are green (`ub_exp_bar`), empty sockets are
    // hidden (the bare socket is baked into the bar art), quantized like
    // vanilla; the text carries the precise value. A fully-earned socket uses
    // the green tile and a 50-99% one the orange `_50` tile — that half-earned
    // art ships on disk and this used to light the full green tile from 0.5,
    // so a half-earned segment read as complete (#281).
    for (segment, mut image, mut visibility) in segments.iter_mut() {
        let earned = exp_fill * EXP_SEGMENTS as f32 - segment.0 as f32;
        let stem = if earned >= 1.0 {
            Some("ub_exp_bar")
        } else if earned >= 0.5 {
            Some("ub_exp_bar_50")
        } else {
            None
        };
        match stem {
            Some(stem) => {
                image.image = asset_server.load(format!("{UB_DIR}{stem}.ddj"));
                *visibility = Visibility::Inherited;
            }
            None => *visibility = Visibility::Hidden,
        }
    }
    // SP: point count + progress toward the next point (skill_exp arrives as
    // the within-point offset; 400 skill exp = 1 SP, dump-verified)
    let sp_fill = (progress.skill_exp % SKILL_EXP_PER_SP) as f32 / SKILL_EXP_PER_SP as f32;
    for entity in sp_text_q.iter() {
        set_text(entity, progress.skill_points.to_string());
    }

    for mut fill in &mut sp_fills {
        fill.set_if_neq(fill.to(sp_fill));
    }

    // page arrows: disabled art at the bounds
    let mut set_arrow_art = |entity: Entity, stem: &str, disabled: bool| {
        let Ok((mut style, mut image)) = buttons.get_mut(entity) else {
            return;
        };
        let art = |suffix: &str| asset_server.load(format!("{UB_DIR}{stem}{suffix}.ddj"));
        if disabled {
            style.normal = art("_disable");
            style.hover = art("_disable");
            style.press = art("_disable");
        } else {
            style.normal = art("");
            style.hover = art("_focus");
            style.press = art("_press");
        }
        image.image = style.normal.clone();
    };
    for entity in up_button_q.iter() {
        set_arrow_art(entity, "ub_up_arrow", quickslots.page + 1 >= PAGES);
    }
    for entity in down_button_q.iter() {
        set_arrow_art(entity, "ub_down_arrow", quickslots.page == 0);
    }
}

#[cfg(test)]
mod tests {
    /// Which EXP tile a socket shows, extracted so the three-way choice is
    /// testable without a running app.
    fn tile_for(earned: f32) -> Option<&'static str> {
        if earned >= 1.0 {
            Some("ub_exp_bar")
        } else if earned >= 0.5 {
            Some("ub_exp_bar_50")
        } else {
            None
        }
    }

    /// A 50-99% socket used to light the full green tile, so a half-earned
    /// segment read as complete. The orange `_50` art ships on disk and the
    /// module comment already named it (#281).
    #[test]
    fn a_half_earned_socket_uses_the_50_tile() {
        assert_eq!(tile_for(0.5), Some("ub_exp_bar_50"));
        assert_eq!(tile_for(0.99), Some("ub_exp_bar_50"));
        assert_eq!(tile_for(1.0), Some("ub_exp_bar"), "full stays green");
        assert_eq!(tile_for(0.49), None, "under half stays bare");
        assert_eq!(tile_for(0.0), None);
    }

    /// Sockets past the fill are bare, not gray: `ub_exp_bar_0` is deliberately
    /// never drawn — the empty look is baked into the bar art.
    #[test]
    fn unearned_sockets_draw_nothing() {
        for earned in [-2.0f32, -1.0, -0.1] {
            assert_eq!(tile_for(earned), None);
        }
    }

    #[test]
    fn an_item_leaves_its_slot_with_the_pointer() {
        use super::*;
        use bevy::camera::{ImageRenderTarget, NormalizedRenderTarget};
        use bevy::picking::pointer::{Location, PointerId};

        let herb = SlotAction::Item { ref_id: 5 };
        let mut bar = QuickSlots {
            page: 1,
            ..default()
        };
        bar.slots[12] = Some(herb);
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_resource::<Tables>()
        .init_resource::<SlotDrag>()
        .insert_resource(bar);
        app.world_mut().spawn(Camera2d);
        let cell = app
            .world_mut()
            .spawn(UbSlotCell(2))
            .observe(on_slot_drag)
            .id();
        let mut drag = |hovered| {
            let target = ImageRenderTarget {
                handle: Handle::default(),
                scale_factor: 1.0,
            };
            let location = Location {
                target: NormalizedRenderTarget::Image(target),
                position: Vec2::ZERO,
            };
            app.world_mut().entity_mut(cell).insert(Hovered(hovered));
            app.world_mut().trigger(PointerDrag {
                entity: cell,
                pointer: Pointer::new(PointerId::Mouse, location),
                button: PointerButton::Primary,
                distance: Vec2::X,
                delta: Vec2::X,
            });
            app.world_mut().flush();
            let mut ghosts = app.world_mut().query::<&DragGhost>();
            let ghosts = ghosts.iter(app.world()).count();
            let carried = app.world().resource::<SlotDrag>();
            let slot = app.world().resource::<QuickSlots>().slots[12];
            (slot, carried.action, carried.from, ghosts)
        };
        assert_eq!(drag(true), (Some(herb), None, None, 0), "still a click");
        assert_eq!(drag(false), (None, Some(herb), Some(12), 1));
    }

    /// The left button uses a slot when it goes up, and puts down what is carried without using
    /// it. In the original style it uses nothing.
    #[test]
    fn a_left_click_uses_the_slot() {
        use super::*;
        use crate::plugins::hud::underbar::cast::UseItemRequest;
        use crate::plugins::hud::window_smoke::{click, hud_app};

        #[derive(Resource, Default)]
        struct Uses(usize);

        let mut app = hud_app();
        let herb = SlotAction::Item { ref_id: 2 };
        app.world_mut().resource_mut::<QuickSlots>().slots[1] = Some(herb);
        app.add_systems(
            Last,
            |mut uses: MessageReader<UseItemRequest>, mut count: ResMut<Uses>| {
                count.0 += uses.read().count();
            },
        )
        .init_resource::<Uses>();
        let mut cells = app.world_mut().query::<(Entity, &UbSlotCell)>();
        let mut cells = cells.iter(app.world());
        let (cell, _) = cells.find(|(_, column)| column.0 == 1).unwrap();
        let used = |app: &mut App| {
            click(app, cell);
            std::mem::take(&mut app.world_mut().resource_mut::<Uses>().0)
        };
        assert_eq!(used(&mut app), 1);
        assert_eq!(app.world().resource::<QuickSlots>().armed, Some(1));

        let pill = SlotAction::Item { ref_id: 3 };
        app.world_mut().resource_mut::<SlotDrag>().action = Some(pill);
        assert_eq!(used(&mut app), 0);
        assert_eq!(app.world().resource::<QuickSlots>().slots[1], Some(pill));

        let mut config = app.world_mut().resource_mut::<ClientConfig>();
        config.input.left_click_uses_slot = false;
        assert_eq!(used(&mut app), 0);
    }

    /// The right button uses a slot at once and arms it; while an item waits for its target, it
    /// only ends the wait.
    #[test]
    fn a_right_press_uses_the_slot_at_once() {
        use bevy::camera::NormalizedRenderTarget;
        use bevy::picking::backend::HitData;
        use bevy::picking::pointer::{Location, PointerId};

        use super::*;
        use crate::plugins::hud::inventory::use_on_item::ArmedItem;
        use crate::plugins::hud::underbar::cast::UseItemRequest;
        use crate::plugins::hud::window_smoke::hud_app;

        let mut app = hud_app();
        let mut slots = app.world_mut().resource_mut::<QuickSlots>();
        slots.slots[1] = Some(SlotAction::Item { ref_id: 2 });
        let mut cells = app.world_mut().query::<(Entity, &UbSlotCell)>();
        let (cell, _) = cells
            .iter(app.world())
            .find(|(_, column)| column.0 == 1)
            .expect("the second cell");
        let right_press = |app: &mut App| {
            let nowhere = Location {
                target: NormalizedRenderTarget::None {
                    width: 1,
                    height: 1,
                },
                position: Vec2::ZERO,
            };
            app.world_mut().trigger(PointerPress {
                entity: cell,
                pointer: Pointer::new(PointerId::Mouse, nowhere),
                button: PointerButton::Secondary,
                hit: HitData::new(cell, 0.0, None, None),
                count: 1,
            });
            // read before a frame runs: two frames with a fixed step drop a message
            let mut uses = app.world_mut().resource_mut::<Messages<UseItemRequest>>();
            uses.drain().map(|used| used.ref_id).collect::<Vec<_>>()
        };
        assert_eq!(right_press(&mut app), [2]);
        assert_eq!(app.world().resource::<QuickSlots>().armed, Some(1));

        let waiting = ArmedItem {
            source_slot: 13,
            ref_id: 7,
        };
        app.world_mut().resource_mut::<PendingItemUse>().0 = Some(waiting);
        assert!(right_press(&mut app).is_empty());
        assert!(!app.world().resource::<PendingItemUse>().is_armed());
    }

    /// `ifunderbar.txt` — the base bar's slot geometry, which the
    /// three-mechanism confusion around the extended bar (#358) must not
    /// disturb: the off-grid "M" slot `GDR_TMPQS_0` (ID 19) at
    /// `238,11,32,32`, then `TMPQS_1..40` on exactly 10 rects at x 289..613,
    /// pitch 36, y 11, 32x32 — four IDs deep per position, which is where
    /// `PAGES = 4` comes from.
    #[test]
    fn base_quickslot_rects_match_ifunderbar() {
        use super::*;
        assert_eq!(SPECIAL_SLOT_RECT, (238.0, 11.0, 32.0, 32.0));
        assert_eq!(
            SLOT_XS.len(),
            crate::plugins::hud::underbar::model::SLOTS_PER_PAGE as usize
        );
        assert_eq!((SLOT_XS[0], SLOT_XS[9]), (289.0, 613.0));
        for pair in SLOT_XS.windows(2) {
            assert_eq!(pair[1] - pair[0], 36.0);
        }
        assert_eq!((SLOT_Y, SLOT_SIZE), (11.0, 32.0));
        // the M slot is off the banked grid, not one of its positions
        assert!(!SLOT_XS.contains(&SPECIAL_SLOT_RECT.0));
        assert_eq!(
            SLOT_XS.len() * crate::plugins::hud::underbar::model::PAGES as usize,
            40
        );
    }

    /// A skill of a row with these columns, of sword (2) and blade (3), for 100 MP.
    fn sword_skill(more: &[(usize, String)]) -> super::SkillDataRow {
        let mut columns = vec!["0".to_string(); 119];
        for (column, value) in [(1, "7"), (50, "2"), (51, "3"), (53, "100")] {
            columns[column] = value.to_string();
        }
        for (column, value) in more {
            columns[*column] = value.clone();
        }
        crate::assets::textdata::test_row(columns)
    }

    #[test]
    fn a_skill_out_of_reach_has_another_colour() {
        use super::*;
        let row = sword_skill(&[]);
        assert_eq!(skill_tint(&row, Some(3), 100), Color::WHITE);
        // a set of garments could still pay it
        assert_eq!(skill_tint(&row, Some(3), 80), Color::WHITE);
        assert_eq!(skill_tint(&row, Some(3), 79), NO_MP);
        assert_eq!(skill_tint(&row, Some(6), 0), OTHER_WEAPON);
        assert_eq!(skill_tint(&row, None, 100), Color::WHITE);
        // gear named by the skill counts instead of the weapon
        let reqi = b"reqi".iter().fold(0, |name, b| name << 8 | i64::from(*b));
        let row = sword_skill(&[(69, reqi.to_string())]);
        assert_eq!(skill_tint(&row, Some(6), 100), Color::WHITE);
    }

    /// The colour follows the MP, and goes with the skill and with the key.
    #[test]
    fn a_slot_shows_what_its_skill_lacks() {
        use super::*;
        use crate::assets::textdata::skilldata::SkillData;
        use crate::plugins::hud::window_smoke::hud_app;
        use crate::plugins::textdata::ClientSkillData;

        let mut app = hud_app();
        let skills = SkillData([(7, sword_skill(&[]))].into());
        app.world_mut().resource_mut::<Tables>().skill_data = ClientSkillData::from_data(skills);
        let mut colour = |action: SlotAction, mp: u32, on: bool| {
            let world = app.world_mut();
            world.resource_mut::<QuickSlots>().slots[0] = Some(action);
            world.resource_mut::<PlayerVitals>().mp = mp;
            world.resource_mut::<ClientConfig>().hud.slot_shows_lack = on;
            app.update();
            let world = app.world_mut();
            let mut icons = world.query_filtered::<(&ImageNode, &ChildOf), With<UbSlotIcon>>();
            let (icon, _) = icons
                .iter(world)
                .find(|(_, cell)| {
                    let cell = world.get::<UbSlotCell>(cell.parent());
                    cell.is_some_and(|cell| cell.0 == 0)
                })
                .expect("the first slot has an icon");
            icon.color
        };
        let skill = SlotAction::Skill { ref_id: 7 };
        assert_eq!(colour(skill, 10, true), NO_MP);
        assert_eq!(colour(skill, 10, false), Color::WHITE);
        assert_eq!(colour(skill, 500, true), Color::WHITE);
        assert_eq!(colour(skill, 10, true), NO_MP);
        let item = SlotAction::Item { ref_id: 7 };
        assert_eq!(colour(item, 10, true), Color::WHITE);
    }
}
