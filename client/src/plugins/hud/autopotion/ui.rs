//! Auto-potion window (`GDR_AUTO_POTION`): layout, controls and refresh.
//!
//! Idea: every rect below is transcribed from the vanilla
//! `resinfo/ifautopotion.txt` (17 controls in three sections, window space
//! 394x520 per `ginterface.txt:1500`) and from `resinfo/ifautopotionslot.txt`
//! (the 13-control `CIFAutoPotionSlot` template, instantiated twice — HP and
//! MP). Window-space rects are rebased into the shared `hud::game_window`
//! shell's content space by [`content_rect`], which subtracts the shell's *own*
//! `FRAME_VIS_SIDE + CHROME_PAD` / `CONTENT_TOP` constants — never a value
//! re-derived from the interior tile's inset (#310). Every call site keeps the
//! vanilla numbers so each constant is eyeball-checkable against the data file.
//! The slot template's rects are slot-local, so each slot is spawned as a
//! container at its own `347x73` box with its children carrying the template's
//! own coordinates verbatim.
//!
//! A control only changes the [`AutoPotionDraft`], and [`refresh_autopotion`]
//! paints everything from it. OK makes the draft the settings and sends them;
//! Cancel, the shell's X and the key just close. What the data files leave to the
//! code of the original, the art and the behaviour of its lists, sliders and its
//! spin control, is [F OpenVSRO, e404152d5].
//!
//! One deliberate deviation, per ADR 0009: a list does not drop down. Its arrow
//! steps to the next entry, like the resolution row of the options window
//! (`options_video.rs`), and for the same reason.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::autopotion::model::{
    AutoPotionDraft, AutoPotionSettings, AutoPotionState, Potion, OWN_DELAY,
};
use crate::plugins::hud::game_window::{self, abs_node, spawn_blacksquare};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::underbar::model::SLOTS_PER_PAGE;
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;

// --- Shell geometry ---------------------------------------------------------

/// `ginterface.txt:1500` — `GDR_AUTO_POTION` (id 135) is `Rect="0,0,394,520"`.
const OUTER_W: f32 = 394.0;
const OUTER_H: f32 = 520.0;

/// The shared shell's content origin, `(12, 36)`.
const ORIGIN_X: f32 = game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD;
const ORIGIN_Y: f32 = game_window::CONTENT_TOP;

/// Content box that makes the shell wrap exactly the vanilla 394x520 outer rect
/// (asserted by `outer_window_matches_the_vanilla_window_rect`).
const CONTENT_W: f32 = OUTER_W - 2.0 * ORIGIN_X;
const CONTENT_H: f32 = OUTER_H - ORIGIN_Y - game_window::CHROME_PAD - game_window::FRAME_VIS_BOTTOM;

/// Right/top anchor of the (draggable) window on spawn. Ours: vanilla's
/// `wndpos.dat` slot 8 sample is a left/top pair at 800x600
/// (`docs/formats/wndpos.md:45`), which this right/top-anchored, 1.5-scaled
/// shell cannot reuse, and wndpos persistence is not wired up.
const WINDOW_RIGHT: f32 = 700.0;
const WINDOW_TOP: f32 = 40.0;

/// Window-space `(x, y, w, h)` from the resinfo file, rebased into the shell's
/// content space.
const fn content_rect(rect: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    (rect.0 - ORIGIN_X, rect.1 - ORIGIN_Y, rect.2, rect.3)
}

// --- Art extents (vanilla leaves these `Rect="…,0,0"` and takes them from the
// texture; all read off the DDJ files' DDS headers) --------------------------

/// `interface/ifcommon/com_button.ddj`.
const BUTTON_W: f32 = 76.0;
const BUTTON_H: f32 = 24.0;
/// `interface/ifcommon/com_checkbutton_{off,on}.ddj`.
const CHECKBOX: f32 = 16.0;
/// `interface/pet/pt_figure.ddj`, the numeric value's inset box.
const DATA_BOX_W: f32 = 36.0;
const DATA_BOX_H: f32 = 20.0;
/// `interface/ifcommon/com_scroll_button.ddj`, the slider thumb.
const THUMB: f32 = 16.0;
/// `interface/ifcommon/com_qst_{down,leftt,right}arrow_button.ddj`, on the lists
/// and on both ends of a slider.
const ARROW: f32 = 20.0;
/// `interface/underbar/ub_{up,down}_arrow.ddj`, on the spin control.
const SPIN_ARROW_W: f32 = 20.0;
const SPIN_ARROW_H: f32 = 12.0;

// --- Section `Create` (ifautopotion.txt), drawn back to front = ascending ID -

/// `GDR_AUTO_POTION_FRAME_1:CIFFrame` id 1, `13,42,368,465`.
const FRAME_1_RECT: (f32, f32, f32, f32) = content_rect((13.0, 42.0, 368.0, 465.0));
/// `GDR_AUTO_POTION_BG_1:CIFNormalTile` id 2, `29,58,336,433`.
const BG_RECT: (f32, f32, f32, f32) = content_rect((29.0, 58.0, 336.0, 433.0));
/// `GDR_AUTO_POTION_FRAME_2:CIFFrame` id 5, `24,55,346,126`.
const FRAME_2_RECT: (f32, f32, f32, f32) = content_rect((24.0, 55.0, 346.0, 126.0));
/// `GDR_AUTO_POTION_DESC_PML:CIFPML` id 7, `43,76,309,83`.
const DESC_RECT: (f32, f32, f32, f32) = content_rect((43.0, 76.0, 309.0, 83.0));
/// `GDR_AUTO_POTION_SLOT_HP:CIFAutoPotionSlot` id 10, `23,197,347,73`.
const SLOT_HP_RECT: (f32, f32, f32, f32) = content_rect((23.0, 197.0, 347.0, 73.0));
/// `GDR_AUTO_POTION_SLOT_MP:CIFAutoPotionSlot` id 11, `23,283,347,73`.
const SLOT_MP_RECT: (f32, f32, f32, f32) = content_rect((23.0, 283.0, 347.0, 73.0));
/// `GDR_AUTO_POTION_OK_BTN:CIFButton` id 30, `117,462,0,0`.
const OK_RECT: (f32, f32, f32, f32) = content_rect((117.0, 462.0, BUTTON_W, BUTTON_H));
/// `GDR_AUTO_POTION_CANCEL_BTN:CIFButton` id 31, `205,462,0,0`.
const CANCEL_RECT: (f32, f32, f32, f32) = content_rect((205.0, 462.0, BUTTON_W, BUTTON_H));

// --- Section `AbnormalSlot` -------------------------------------------------

/// id 15, `30,377,0,0`.
const ABNORMAL_CHECK_RECT: (f32, f32, f32, f32) = content_rect((30.0, 377.0, CHECKBOX, CHECKBOX));
/// id 16, `55,379,61,12`.
const ABNORMAL_NAME_RECT: (f32, f32, f32, f32) = content_rect((55.0, 379.0, 61.0, 12.0));
/// id 17, `136,379,45,12`.
const ABNORMAL_BELT_LABEL_RECT: (f32, f32, f32, f32) = content_rect((136.0, 379.0, 45.0, 12.0));
/// id 18, `188,375,57,20`.
const ABNORMAL_BELT_COMBO_RECT: (f32, f32, f32, f32) = content_rect((188.0, 375.0, 57.0, 20.0));
/// id 19, `255,379,45,12`.
const ABNORMAL_QUICK_LABEL_RECT: (f32, f32, f32, f32) = content_rect((255.0, 379.0, 45.0, 12.0));
/// id 20, `306,375,57,20`.
const ABNORMAL_QUICK_COMBO_RECT: (f32, f32, f32, f32) = content_rect((306.0, 375.0, 57.0, 20.0));

// --- Section `PotionDelaySlot` ----------------------------------------------

/// id 25, `30,416,0,0`.
const DELAY_CHECK_RECT: (f32, f32, f32, f32) = content_rect((30.0, 416.0, CHECKBOX, CHECKBOX));
/// id 26, `55,417,105,12`.
const DELAY_NAME_RECT: (f32, f32, f32, f32) = content_rect((55.0, 417.0, 105.0, 12.0));
/// id 27, `306,413,58,25` — `CIFVerticalSpinCtrl`, the only occurrence of that
/// class in the corpus.
const DELAY_SPIN_RECT: (f32, f32, f32, f32) = content_rect((306.0, 413.0, 58.0, 25.0));

// --- The slot template (ifautopotionslot.txt), slot-local -------------------

/// id 1, `7,8,0,0`.
const L_CHECK: (f32, f32, f32, f32) = (7.0, 8.0, CHECKBOX, CHECKBOX);
/// id 2, `32,10,19,12` — empty `Text`, runtime-filled with the row's name.
const L_NAME: (f32, f32, f32, f32) = (32.0, 10.0, 19.0, 12.0);
/// id 5, `54,8,0,0` — `interface\pet\pt_figure.ddj`.
const L_DATA_BOX: (f32, f32, f32, f32) = (54.0, 8.0, DATA_BOX_W, DATA_BOX_H);
/// id 6, `59,11,25,12` — the numeric value, inside the box above.
const L_DATA: (f32, f32, f32, f32) = (59.0, 11.0, 25.0, 12.0);
/// id 7, `91,10,14,12` — a 14px one-glyph slot butted against the box's right
/// edge (54 + 36 = 90): the `%` sign.
const L_UNIT: (f32, f32, f32, f32) = (91.0, 10.0, 14.0, 12.0);
/// id 10, `113,10,45,12`.
const L_BELT_LABEL: (f32, f32, f32, f32) = (113.0, 10.0, 45.0, 12.0);
/// id 11, `165,6,57,20`.
const L_BELT_COMBO: (f32, f32, f32, f32) = (165.0, 6.0, 57.0, 20.0);
/// id 12, `232,10,45,12`.
const L_QUICK_LABEL: (f32, f32, f32, f32) = (232.0, 10.0, 45.0, 12.0);
/// id 13, `282,6,57,20`.
const L_QUICK_COMBO: (f32, f32, f32, f32) = (282.0, 6.0, 57.0, 20.0);
/// id 15, `6,32,334,21` — `CIFSliderCtrl` on `interface\recovery\re_selectbar.ddj`.
const L_SLIDER: (f32, f32, f32, f32) = (6.0, 32.0, 334.0, 21.0);
/// ids 17/18/19, `10,55,26,12` / `164,56,26,12` / `317,55,26,12` — all with an
/// empty `Text` in the data; the original fills in the ends and the middle of
/// the slider's range.
const L_MIN: (f32, f32, f32, f32) = (10.0, 55.0, 26.0, 12.0);
const L_CENTER: (f32, f32, f32, f32) = (164.0, 56.0, 26.0, 12.0);
const L_MAX: (f32, f32, f32, f32) = (317.0, 55.0, 26.0, 12.0);

// --- Slider anatomy ---------------------------------------------------------

/// `re_selectbar.ddj` is a 336x24 canvas whose opaque track occupies x 1..333
/// and y 0..20 — i.e. the `334x21` control rect *is* the art's extent inside a
/// padded canvas. So the track is drawn at its native size at the rect's
/// origin: stretching the canvas into 334x21 would squash the track by 12.5%
/// vertically.
const SLIDER_ART_W: f32 = 336.0;
const SLIDER_ART_H: f32 = 24.0;
/// The slider goes from 1 to 100 %. The thumb starts beside the left arrow and
/// ends beside the right one [F OpenVSRO, e404152d5].
const PERCENT: (u8, u8) = (1, 100);
const THUMB_X: f32 = 20.0;
const THUMB_Y: f32 = 2.0;
const THUMB_TRAVEL: f32 = 276.0;
const NEXT_X: f32 = 312.0;
/// What an arrow of the spin control adds or takes, in 100 ms.
const DELAY_STEP: i8 = 5;

// --- Art paths --------------------------------------------------------------

const FRAME_1_DIR: &str = "media://interface/inventory/int_window_";
const FRAME_2_DIR: &str = "media://interface/frame/frameg_wnd_";
const BG_TILE_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";
const CHECK_OFF_DDJ: &str = "media://interface/ifcommon/com_checkbutton_off.ddj";
const CHECK_ON_DDJ: &str = "media://interface/ifcommon/com_checkbutton_on.ddj";
const DATA_BOX_DDJ: &str = "media://interface/pet/pt_figure.ddj";
const SLIDER_DDJ: &str = "media://interface/recovery/re_selectbar.ddj";
const SLIDER_OFF_DDJ: &str = "media://interface/recovery/re_selectbar_disable.ddj";
/// The buttons, without the ending of their state (see [`spawn_button`]).
const BUTTON: &str = "media://interface/ifcommon/com_button";
const THUMB_BUTTON: &str = "media://interface/ifcommon/com_scroll_button";
const PREVIOUS_BUTTON: &str = "media://interface/ifcommon/com_qst_lefttarrow_button";
const NEXT_BUTTON: &str = "media://interface/ifcommon/com_qst_rightarrow_button";
const LIST_BUTTON: &str = "media://interface/ifcommon/com_qst_downarrow_button";
const UP_BUTTON: &str = "media://interface/underbar/ub_up_arrow";
const DOWN_BUTTON: &str = "media://interface/underbar/ub_down_arrow";

// --- Colours (resinfo `COLOR` is A,R,G,B) -----------------------------------

/// `FontColor="255,239,218,164"` on the Belt / Quick-slot statics
/// (`ifautopotion.txt:188,226`, `ifautopotionslot.txt:106,144`).
const LABEL_COLOR: Color = Color::srgb_u8(239, 218, 164);
/// `FontColor="255,255,255,255"` on the row-name, value and description statics.
const TEXT_COLOR: Color = Color::WHITE;
/// `FontColor="255,255,247,202"` on the OK / Cancel buttons
/// (`ifautopotion.txt:11,30`).
const BUTTON_TEXT_COLOR: Color = Color::srgb_u8(255, 247, 202);

// --- What shows the draft ---------------------------------------------------

#[derive(Component)]
pub struct ApWindowRoot;

/// A text that is a value of the draft.
#[derive(Component, Clone, Copy)]
pub enum ApText {
    Percent(Potion),
    /// The page of the bar, by the key that brings it up.
    Page(Potion),
    /// The slot on that page, by its key.
    Slot(Potion),
    /// In seconds.
    Delay,
}

impl ApText {
    fn of(self, draft: &AutoPotionSettings) -> String {
        let potion = |potion: Potion| draft.potions[potion as usize];
        match self {
            ApText::Percent(of) => potion(of).percent.to_string(),
            ApText::Page(of) => format!("F{}", potion(of).slot / SLOTS_PER_PAGE + 1),
            ApText::Slot(of) => ((potion(of).slot + 1) % SLOTS_PER_PAGE).to_string(),
            ApText::Delay => format!("{:.1}", f32::from(draft.delay) / 10.0),
        }
    }
}

/// A picture that is whether something is on in the draft.
#[derive(Component, Clone, Copy)]
pub enum ApImage {
    Check(Potion),
    DelayCheck,
    Track(Potion),
}

impl ApImage {
    fn of(self, draft: &AutoPotionSettings) -> &'static str {
        let on = |potion: Potion| draft.potions[potion as usize].on;
        let (is_on, art) = match self {
            ApImage::Check(potion) => (on(potion), [CHECK_OFF_DDJ, CHECK_ON_DDJ]),
            ApImage::DelayCheck => (draft.own_delay, [CHECK_OFF_DDJ, CHECK_ON_DDJ]),
            ApImage::Track(potion) => (on(potion), [SLIDER_OFF_DDJ, SLIDER_DDJ]),
        };
        art[usize::from(is_on)]
    }
}

/// The thumb and the arrows of a slider, there only while its potion is on.
#[derive(Component)]
pub struct ApKnobs(Potion);

/// A slider's thumb.
#[derive(Component)]
pub struct ApThumb {
    potion: Potion,
    /// The percentage at which the player took hold of it.
    from: u8,
}

// --- Spawning ---------------------------------------------------------------

/// Spawn the (initially hidden) auto-potion window.
pub fn spawn_autopotion_window(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    cam_query: Query<Entity, With<Camera2d>>,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(camera) = cam_query.single() else {
        warn!("autopotion: no 2d camera to attach to");
        return;
    };
    let s = hud_scale();
    let title = ui_strings
        .get_or("UIIT_PAG_MACROPOTION_TITLE", "Auto potion")
        .to_string();

    let window = game_window::spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        &title,
        (CONTENT_W, CONTENT_H),
        (WINDOW_RIGHT, WINDOW_TOP),
        s,
    );
    commands
        .entity(window.root)
        .insert(ApWindowRoot)
        .entry::<Node>()
        .and_modify(|mut node| node.display = Display::None);
    commands
        .entity(window.expect_close_button())
        .observe(on_close);

    commands.entity(window.content).with_children(|content| {
        let ui = |key: &str, fallback: &str| ui_strings.get_or(key, fallback).to_string();

        // --- backdrop: int_window_ ring, bg tiling, then the description's
        // own frameg_wnd_ ring (ascending control id = back to front)
        spawn_frame(
            content,
            &asset_server,
            FRAME_1_DIR,
            FRAME_1_RECT,
            16.0,
            16.0,
            s,
        );
        content.spawn((
            abs_node(BG_RECT, s),
            ImageNode {
                image: asset_server.load(BG_TILE_DDJ),
                image_mode: NodeImageMode::Tiled {
                    tile_x: true,
                    tile_y: true,
                    stretch_value: s,
                },
                ..default()
            },
            Pickable::IGNORE,
        ));
        spawn_frame(
            content,
            &asset_server,
            FRAME_2_DIR,
            FRAME_2_RECT,
            24.0,
            16.0,
            s,
        );
        content.spawn((
            Text::new(strip_pml(&ui(
                "UIIT_STT_MACROPOTION_CONTENTS",
                "Set the % of the HP/MP gage to the preferred value, then auto potion recovery \
                 will be in use. To not use auto recovery for a certain category, remove the \
                 check from the check box.",
            ))),
            text_font(&fonts, 7.5, s),
            TextColor(TEXT_COLOR),
            abs_node(DESC_RECT, s),
            Pickable::IGNORE,
        ));

        let belt = ui("UIIT_STT_MACROPOTION_BELT", "Belt");
        let quickslot = ui("UIIT_STT_MACROPOTION_QUICKSLOT", "Quick slot");

        // --- the two CIFAutoPotionSlot instantiations
        for (potion, rect, name) in [
            (
                Potion::Hp,
                SLOT_HP_RECT,
                ui("UIIT_STT_MACROPOTION_HP", "HP"),
            ),
            (
                Potion::Mp,
                SLOT_MP_RECT,
                ui("UIIT_STT_MACROPOTION_MP", "MP"),
            ),
        ] {
            let labels = [name.as_str(), &belt, &quickslot];
            spawn_slot(content, &asset_server, &fonts, potion, rect, labels, s);
        }

        // --- Section AbnormalSlot: a potion without a percentage
        spawn_check(content, &asset_server, Potion::Cure, ABNORMAL_CHECK_RECT, s);
        content.spawn(static_text(
            &fonts,
            ABNORMAL_NAME_RECT,
            ui("UIIT_STT_MACROPOTION_ABNORMAL", "Abnormal status"),
            TEXT_COLOR,
            Justify::Left,
            s,
        ));
        for (rect, label) in [
            (ABNORMAL_BELT_LABEL_RECT, belt),
            (ABNORMAL_QUICK_LABEL_RECT, quickslot),
        ] {
            content.spawn(static_text(
                &fonts,
                rect,
                label,
                LABEL_COLOR,
                Justify::Right,
                s,
            ));
        }
        spawn_lists(
            content,
            &asset_server,
            &fonts,
            Potion::Cure,
            [ABNORMAL_BELT_COMBO_RECT, ABNORMAL_QUICK_COMBO_RECT],
            s,
        );

        // --- Section PotionDelaySlot
        content
            .spawn(check_box(
                &asset_server,
                ApImage::DelayCheck,
                DELAY_CHECK_RECT,
                s,
            ))
            .observe(|_: On<Activate>, mut draft: ResMut<AutoPotionDraft>| {
                draft.0.own_delay = !draft.0.own_delay;
            });
        content.spawn(static_text(
            &fonts,
            DELAY_NAME_RECT,
            ui("UIIT_STT_MACROPOTION_DELAY", "Potion use delay"),
            TEXT_COLOR,
            Justify::Left,
            s,
        ));
        spawn_delay_spin(content, &asset_server, &fonts, s);

        spawn_text_button(
            content,
            &asset_server,
            &fonts,
            OK_RECT,
            ui("UIIT_CTL_CONFIRM", "Confirm"),
            s,
        )
        .observe(on_confirm);
        spawn_text_button(
            content,
            &asset_server,
            &fonts,
            CANCEL_RECT,
            ui("UIIT_CTL_CANCEL", "Cancel"),
            s,
        )
        .observe(on_close);
    });
}

/// One `CIFAutoPotionSlot` instance: a container at the slot's own `347x73` box
/// whose children carry `ifautopotionslot.txt`'s slot-local rects verbatim.
fn spawn_slot(
    content: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    potion: Potion,
    rect: (f32, f32, f32, f32),
    [name, belt, quickslot]: [&str; 3],
    s: f32,
) {
    content
        .spawn((
            Name::from(format!("AutoPotion Slot {potion:?}")),
            abs_node(rect, s),
            Pickable::IGNORE,
        ))
        .with_children(|slot| {
            spawn_check(slot, asset_server, potion, L_CHECK, s);
            slot.spawn(static_text(
                fonts,
                L_NAME,
                name.to_string(),
                TEXT_COLOR,
                Justify::Left,
                s,
            ));
            slot.spawn((
                abs_node(L_DATA_BOX, s),
                ImageNode {
                    image: asset_server.load(DATA_BOX_DDJ),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                Pickable::IGNORE,
            ));
            slot.spawn((
                ApText::Percent(potion),
                static_text(fonts, L_DATA, String::new(), TEXT_COLOR, Justify::Right, s),
            ));
            slot.spawn(static_text(
                fonts,
                L_UNIT,
                "%".to_string(),
                TEXT_COLOR,
                Justify::Left,
                s,
            ));
            for (rect, label) in [(L_BELT_LABEL, belt), (L_QUICK_LABEL, quickslot)] {
                slot.spawn(static_text(
                    fonts,
                    rect,
                    label.to_string(),
                    LABEL_COLOR,
                    Justify::Right,
                    s,
                ));
            }
            let lists = [L_BELT_COMBO, L_QUICK_COMBO];
            spawn_lists(slot, asset_server, fonts, potion, lists, s);
            spawn_slider(slot, asset_server, potion, s);
            let (min, max) = PERCENT;
            for (rect, mark) in [(L_MIN, min), (L_CENTER, max / 2), (L_MAX, max)] {
                slot.spawn(static_text(
                    fonts,
                    rect,
                    mark.to_string(),
                    LABEL_COLOR,
                    Justify::Left,
                    s,
                ));
            }
        });
}

/// A potion's `CIFCheckBox`. Put on, the slider comes back where it was saved, as
/// in the original.
fn spawn_check(
    parent: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    potion: Potion,
    rect: (f32, f32, f32, f32),
    s: f32,
) {
    parent
        .spawn(check_box(asset_server, ApImage::Check(potion), rect, s))
        .observe(
            move |_: On<Activate>,
                  settings: Res<AutoPotionSettings>,
                  mut draft: ResMut<AutoPotionDraft>| {
                let saved = settings.potions[potion as usize];
                let draft = &mut draft.0.potions[potion as usize];
                draft.on = !draft.on;
                if draft.on {
                    draft.percent = saved.percent;
                }
            },
        );
}

/// The two lists of the quickslot a potion comes from: its page, and the slot on
/// that page.
fn spawn_lists(
    parent: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    potion: Potion,
    [page, slot]: [(f32, f32, f32, f32); 2],
    s: f32,
) {
    spawn_list(parent, asset_server, fonts, page, ApText::Page(potion), s).observe(
        move |_: On<Activate>, mut draft: ResMut<AutoPotionDraft>| {
            draft.0.potions[potion as usize].turn_page();
        },
    );
    spawn_list(parent, asset_server, fonts, slot, ApText::Slot(potion), s).observe(
        move |_: On<Activate>, mut draft: ResMut<AutoPotionDraft>| {
            draft.0.potions[potion as usize].turn_slot();
        },
    );
}

/// A `CIFComboBox`: what is chosen on a plate, and at its right end the arrow,
/// which this returns.
fn spawn_list<'a>(
    parent: &'a mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    (x, y, w, h): (f32, f32, f32, f32),
    chosen: ApText,
    s: f32,
) -> EntityCommands<'a> {
    let arrow = (x + w - ARROW, y, ARROW, ARROW);
    spawn_plate(parent, asset_server, fonts, (x, y, w - ARROW, h), chosen, s);
    spawn_button(parent, asset_server, LIST_BUTTON, arrow, s)
}

/// The `CIFSliderCtrl` of a slot: the track, and over it what moves the value.
fn spawn_slider(
    slot: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    potion: Potion,
    s: f32,
) {
    slot.spawn((
        ApImage::Track(potion),
        abs_node((L_SLIDER.0, L_SLIDER.1, SLIDER_ART_W, SLIDER_ART_H), s),
        ImageNode {
            image: asset_server.load(SLIDER_DDJ),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        Pickable::IGNORE,
    ));
    slot.spawn((ApKnobs(potion), abs_node(L_SLIDER, s), Pickable::IGNORE))
        .with_children(|slider| {
            for (art, x, step) in [(PREVIOUS_BUTTON, 0.0, -1), (NEXT_BUTTON, NEXT_X, 1)] {
                spawn_button(slider, asset_server, art, (x, 0.0, ARROW, ARROW), s).observe(
                    move |_: On<Activate>, mut draft: ResMut<AutoPotionDraft>| {
                        let percent = &mut draft.0.potions[potion as usize].percent;
                        let next = percent.saturating_add_signed(step);
                        *percent = next.clamp(PERCENT.0, PERCENT.1);
                    },
                );
            }
            let thumb = (thumb_left(PERCENT.0), THUMB_Y, THUMB, THUMB);
            spawn_button(slider, asset_server, THUMB_BUTTON, thumb, s)
                .insert(ApThumb { potion, from: 0 })
                .observe(on_thumb_drag_start)
                .observe(on_thumb_drag);
        });
}

/// The `CIFVerticalSpinCtrl` of the delay. Its upper arrow takes half a second
/// away and the lower one adds it, as in the original.
fn spawn_delay_spin(
    content: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    s: f32,
) {
    let (x, y, w, h) = DELAY_SPIN_RECT;
    let plate = (x, y, w - SPIN_ARROW_W, h);
    spawn_plate(content, asset_server, fonts, plate, ApText::Delay, s);
    for (art, top, step) in [
        (UP_BUTTON, 1.0, -DELAY_STEP),
        (DOWN_BUTTON, h - SPIN_ARROW_H, DELAY_STEP),
    ] {
        let arrow = (x + plate.2, y + top, SPIN_ARROW_W, SPIN_ARROW_H);
        spawn_button(content, asset_server, art, arrow, s).observe(
            move |_: On<Activate>, mut draft: ResMut<AutoPotionDraft>| {
                let delay = draft.0.delay.saturating_add_signed(step);
                draft.0.delay = delay.clamp(OWN_DELAY.0, OWN_DELAY.1);
            },
        );
    }
}

pub fn cleanup_autopotion_window(
    mut commands: Commands,
    windows: Query<Entity, With<ApWindowRoot>>,
) {
    for entity in windows.iter() {
        commands.entity(entity).despawn();
    }
}

// --- Spawn helpers ----------------------------------------------------------

fn text_font(fonts: &FontAssets, size: f32, s: f32) -> TextFont {
    TextFont {
        font: fonts.two.clone().into(),
        font_size: FontSize::Px(text_px(size, s)),
        ..default()
    }
}

/// A `CIFStatic` label at a rect.
fn static_text(
    fonts: &FontAssets,
    rect: (f32, f32, f32, f32),
    text: String,
    color: Color,
    justify: Justify,
    s: f32,
) -> impl Bundle {
    (
        Text::new(text),
        text_font(fonts, 8.0, s),
        TextColor(color),
        TextLayout::justify(justify),
        abs_node(rect, s),
        Pickable::IGNORE,
    )
}

/// A `CIFCheckBox`.
fn check_box(
    asset_server: &AssetServer,
    checked: ApImage,
    rect: (f32, f32, f32, f32),
    s: f32,
) -> impl Bundle {
    (
        checked,
        Button,
        Hovered::default(),
        abs_node(rect, s),
        ImageNode {
            image: asset_server.load(CHECK_OFF_DDJ),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
    )
}

/// The black plate a `CIFComboBox` and a `CIFVerticalSpinCtrl` show their value
/// on.
fn spawn_plate(
    parent: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    rect: (f32, f32, f32, f32),
    value: ApText,
    s: f32,
) {
    let (x, y, w, h) = rect;
    let line = 12.0;
    parent.spawn((
        abs_node(rect, s),
        BackgroundColor(Color::BLACK),
        Pickable::IGNORE,
    ));
    spawn_blacksquare(parent, asset_server, rect, s);
    parent.spawn((
        value,
        static_text(
            fonts,
            (x, y + (h - line) / 2.0, w, line),
            String::new(),
            TEXT_COLOR,
            Justify::Center,
            s,
        ),
    ));
}

/// A `CIFButton`: `art` names its picture, and `_focus` and `_press` behind it the
/// ones under the pointer and pressed.
fn spawn_button<'a>(
    parent: &'a mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    art: &str,
    rect: (f32, f32, f32, f32),
    s: f32,
) -> EntityCommands<'a> {
    let style = ImageButtonStyle {
        normal: asset_server.load(format!("{art}.ddj")),
        hover: asset_server.load(format!("{art}_focus.ddj")),
        press: asset_server.load(format!("{art}_press.ddj")),
        ..Default::default()
    };
    parent.spawn((
        Button,
        Hovered::default(),
        abs_node(rect, s),
        ImageNode {
            image: style.normal.clone(),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        style,
    ))
}

/// A `com_button.ddj` push button with a centred caption.
fn spawn_text_button<'a>(
    parent: &'a mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    rect: (f32, f32, f32, f32),
    label: String,
    s: f32,
) -> EntityCommands<'a> {
    let mut button = spawn_button(parent, asset_server, BUTTON, rect, s);
    button.with_children(|button| {
        button.spawn((
            Text::new(label),
            text_font(fonts, 8.5, s),
            TextColor(BUTTON_TEXT_COLOR),
            TextLayout::justify(Justify::Center),
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(6.0 * s),
                width: Val::Percent(100.0),
                ..default()
            },
            Pickable::IGNORE,
        ));
    });
    button
}

/// Minimal local copy of the private 9-slice recipe in `inventory::ui`: eight
/// `*_wnd_` border pieces in a 3x3 CSS grid (corners fixed to the art's extent,
/// edges stretched) around an open centre. Local because that helper hardcodes
/// the inventory's own scale and promoting it would mean restructuring a shared
/// window for no gain here.
#[allow(clippy::too_many_arguments)]
fn spawn_frame(
    parent: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    dir: &str,
    rect: (f32, f32, f32, f32),
    corner_w: f32,
    corner_h: f32,
    s: f32,
) {
    let (side, bar) = (corner_w * s, corner_h * s);
    let piece = |name: &str| asset_server.load::<Image>(format!("{dir}{name}.ddj"));
    parent
        .spawn((
            Node {
                display: Display::Grid,
                grid_template_columns: vec![
                    RepeatedGridTrack::px(1, side),
                    RepeatedGridTrack::flex(1, 1.0),
                    RepeatedGridTrack::px(1, side),
                ],
                grid_template_rows: vec![
                    RepeatedGridTrack::px(1, bar),
                    RepeatedGridTrack::flex(1, 1.0),
                    RepeatedGridTrack::px(1, bar),
                ],
                ..abs_node(rect, s)
            },
            Pickable::IGNORE,
        ))
        .with_children(|g| {
            // Row-major: TL, T, TR, L, (open centre), R, BL, B, BR.
            for name in [
                Some("left_up"),
                Some("mid_up"),
                Some("right_up"),
                Some("left_side"),
                None,
                Some("right_side"),
                Some("left_down"),
                Some("mid_down"),
                Some("right_down"),
            ] {
                let mut cell = g.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    Pickable::IGNORE,
                ));
                if let Some(name) = name {
                    cell.insert(ImageNode {
                        image: piece(name),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    });
                }
            }
        });
}

/// `UIIT_STT_MACROPOTION_CONTENTS` is authored for the original's `CIFPML`
/// rich-text control, so it carries markup a plain `Text` node would render
/// literally. Minimal local copy of `intro_v2::captcha`'s private `plain_text`
/// (keep the authored breaks, drop every other tag) rather than making that
/// scene's helper public.
fn strip_pml(pml: &str) -> String {
    let mut out = String::with_capacity(pml.len());
    let mut rest = pml;
    while let Some(open) = rest.find('<') {
        let Some(len) = rest[open..].find('>') else {
            break;
        };
        out.push_str(&rest[..open]);
        if rest[open + 1..open + len]
            .trim_end_matches('/')
            .eq_ignore_ascii_case("br")
        {
            out.push('\n');
        }
        rest = &rest[open + len + 1..];
    }
    out.push_str(rest);
    out
}

// --- Behaviour --------------------------------------------------------------

/// OK: what the window shows holds from now on, and the server keeps it.
fn on_confirm(
    _: On<Activate>,
    draft: Res<AutoPotionDraft>,
    mut settings: ResMut<AutoPotionSettings>,
    mut state: ResMut<AutoPotionState>,
    out: NetOut,
) {
    if settings.set_if_neq(draft.0) {
        out.send(draft.0.save());
    }
    state.open = false;
}

/// Cancel and the shell's X.
fn on_close(_: On<Activate>, mut state: ResMut<AutoPotionState>) {
    state.open = false;
}

/// The thumb's left edge in its slider.
fn thumb_left(percent: u8) -> f32 {
    let (min, max) = PERCENT;
    let steps = percent.clamp(min, max) - min;
    THUMB_X + THUMB_TRAVEL * f32::from(steps) / f32::from(max - min)
}

/// The percentage of a thumb that was at `from` and is pulled `by` to the right.
fn dragged(from: u8, by: f32) -> u8 {
    let (min, max) = PERCENT;
    let steps = by / THUMB_TRAVEL * f32::from(max - min);
    let percent = (f32::from(from) + steps).round();
    percent.clamp(min.into(), max.into()) as u8
}

fn on_thumb_drag_start(
    drag: On<PointerDragStart>,
    draft: Res<AutoPotionDraft>,
    mut thumbs: Query<&mut ApThumb>,
) {
    if let Ok(mut thumb) = thumbs.get_mut(drag.entity) {
        thumb.from = draft.0.potions[thumb.potion as usize].percent;
    }
}

fn on_thumb_drag(
    drag: On<PointerDrag>,
    thumbs: Query<&ApThumb>,
    mut draft: ResMut<AutoPotionDraft>,
) {
    if let Ok(thumb) = thumbs.get(drag.entity) {
        let percent = dragged(thumb.from, drag.distance.x / hud_scale());
        draft.0.potions[thumb.potion as usize].percent = percent;
    }
}

/// Reflect `AutoPotionState.open` in the window's display. It opens with the
/// settings that hold.
pub fn apply_autopotion_visibility(
    state: Res<AutoPotionState>,
    settings: Res<AutoPotionSettings>,
    mut draft: ResMut<AutoPotionDraft>,
    mut roots: Query<&mut Node, With<ApWindowRoot>>,
) {
    if !state.is_changed() {
        return;
    }
    if state.open {
        draft.0 = *settings;
    }
    for mut node in roots.iter_mut() {
        node.display = if state.open {
            Display::Flex
        } else {
            Display::None
        };
    }
}

/// Run condition: the draft changed, or the window was respawned.
pub fn autopotion_needs_refresh(
    draft: Res<AutoPotionDraft>,
    fresh: Query<(), Added<ApWindowRoot>>,
) -> bool {
    draft.is_changed() || !fresh.is_empty()
}

/// Paints the draft on every control.
pub fn refresh_autopotion(
    draft: Res<AutoPotionDraft>,
    asset_server: Res<AssetServer>,
    mut texts: Query<(&ApText, &mut Text)>,
    mut images: Query<(&ApImage, &mut ImageNode)>,
    mut knobs: Query<(&ApKnobs, &mut Visibility)>,
    mut thumbs: Query<(&ApThumb, &mut Node)>,
) {
    let draft = &draft.0;
    for (value, mut text) in &mut texts {
        text.set_if_neq(Text(value.of(draft)));
    }
    for (picture, mut image) in &mut images {
        image.image = asset_server.load(picture.of(draft));
    }
    for (knobs, mut visibility) in &mut knobs {
        let on = draft.potions[knobs.0 as usize].on;
        *visibility = if on {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    for (thumb, mut node) in &mut thumbs {
        let percent = draft.potions[thumb.potion as usize].percent;
        node.left = Val::Px(thumb_left(percent) * hud_scale());
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::net::connection::{AgentConnection, SilkroadConnection};

    /// `ginterface.txt:1500` — `GDR_AUTO_POTION` is `0,0,394,520`, so the shared
    /// shell must wrap our content box in exactly that.
    #[test]
    fn outer_window_matches_the_vanilla_window_rect() {
        assert_eq!(ORIGIN_X, 12.0);
        assert_eq!(ORIGIN_Y, 36.0);
        assert_eq!((CONTENT_W, CONTENT_H), (370.0, 468.0));
        assert_eq!(
            game_window::outer_size((CONTENT_W, CONTENT_H)),
            (OUTER_W, OUTER_H)
        );
    }

    /// Every interior rect equals its vanilla `ifautopotion.txt` rect minus the
    /// shell's content origin, computed from `game_window`'s own constants so a
    /// change there cannot silently desync this window (#310).
    #[test]
    fn interior_rects_sit_on_the_shells_content_origin() {
        // (vanilla x, vanilla y, ours) — control ids 1, 2, 5, 7, 10, 11, 30, 31
        // then the AbnormalSlot ids 15..20 and the PotionDelaySlot ids 25..27.
        let cases = [
            (13.0, 42.0, FRAME_1_RECT),
            (29.0, 58.0, BG_RECT),
            (24.0, 55.0, FRAME_2_RECT),
            (43.0, 76.0, DESC_RECT),
            (23.0, 197.0, SLOT_HP_RECT),
            (23.0, 283.0, SLOT_MP_RECT),
            (117.0, 462.0, OK_RECT),
            (205.0, 462.0, CANCEL_RECT),
            (30.0, 377.0, ABNORMAL_CHECK_RECT),
            (55.0, 379.0, ABNORMAL_NAME_RECT),
            (136.0, 379.0, ABNORMAL_BELT_LABEL_RECT),
            (188.0, 375.0, ABNORMAL_BELT_COMBO_RECT),
            (255.0, 379.0, ABNORMAL_QUICK_LABEL_RECT),
            (306.0, 375.0, ABNORMAL_QUICK_COMBO_RECT),
            (30.0, 416.0, DELAY_CHECK_RECT),
            (55.0, 417.0, DELAY_NAME_RECT),
            (306.0, 413.0, DELAY_SPIN_RECT),
        ];
        for (vanilla_x, vanilla_y, ours) in cases {
            assert_eq!(ours.0, vanilla_x - ORIGIN_X, "x of vanilla {vanilla_x}");
            assert_eq!(ours.1, vanilla_y - ORIGIN_Y, "y of vanilla {vanilla_y}");
        }
        // Nothing overflows the content box — except the outer `int_window_`
        // ring, which vanilla runs 3 units past it into the shell's bottom band
        // (`13,42,368,465` ends at window y 507 against the content's 504).
        // Deliberate, and the same kind of overhang the character window's
        // bottom ornament has over its own frame.
        assert_eq!(FRAME_1_RECT.1 + FRAME_1_RECT.3 - CONTENT_H, 3.0);
        assert!(FRAME_1_RECT.0 + FRAME_1_RECT.2 <= CONTENT_W);
        for rect in [
            BG_RECT,
            FRAME_2_RECT,
            DESC_RECT,
            SLOT_MP_RECT,
            CANCEL_RECT,
            ABNORMAL_QUICK_COMBO_RECT,
            DELAY_SPIN_RECT,
        ] {
            assert!(
                rect.0 + rect.2 <= CONTENT_W,
                "{rect:?} wider than the content"
            );
            assert!(
                rect.1 + rect.3 <= CONTENT_H,
                "{rect:?} taller than the content"
            );
        }
    }

    /// `ifautopotionslot.txt`'s rects are slot-local, and the window nests each
    /// slot's children under a container at the slot's own box — so a child's
    /// window-space position is `slot origin + local`. Pinned for both
    /// instantiations (HP `23,197`, MP `23,283`).
    #[test]
    fn slot_template_lands_at_both_instantiations() {
        // (slot content rect, vanilla slot origin)
        for (slot, origin) in [(SLOT_HP_RECT, (23.0, 197.0)), (SLOT_MP_RECT, (23.0, 283.0))] {
            assert_eq!((slot.0 + ORIGIN_X, slot.1 + ORIGIN_Y), origin);
            // the numeric value: local 59,11 -> window 82,208 / 82,294
            assert_eq!(slot.0 + L_DATA.0 + ORIGIN_X, origin.0 + 59.0);
            assert_eq!(slot.1 + L_DATA.1 + ORIGIN_Y, origin.1 + 11.0);
            // the slider: local 6,32 -> window 29,229 / 29,315
            assert_eq!(slot.0 + L_SLIDER.0 + ORIGIN_X, origin.0 + 6.0);
            assert_eq!(slot.1 + L_SLIDER.1 + ORIGIN_Y, origin.1 + 32.0);
            // the MAX label: local 317,55 -> window 340,252 / 340,338
            assert_eq!(slot.0 + L_MAX.0 + ORIGIN_X, origin.0 + 317.0);
            assert_eq!(slot.1 + L_MAX.1 + ORIGIN_Y, origin.1 + 55.0);
            // every child stays inside the slot's own 347x73 box
            for local in [
                L_CHECK,
                L_NAME,
                L_DATA_BOX,
                L_DATA,
                L_UNIT,
                L_BELT_LABEL,
                L_BELT_COMBO,
                L_QUICK_LABEL,
                L_QUICK_COMBO,
                L_SLIDER,
                L_MIN,
                L_CENTER,
                L_MAX,
            ] {
                assert!(local.0 + local.2 <= slot.2, "{local:?} overflows the slot");
                assert!(local.1 + local.3 <= slot.3, "{local:?} overflows the slot");
            }
        }
    }

    /// The thumb goes from beside the one arrow to beside the other, and pulled to
    /// where a percentage has it, it gives that percentage.
    #[test]
    fn the_thumb_is_where_its_percentage_is() {
        let (min, max) = PERCENT;
        assert_eq!(thumb_left(min), ARROW);
        assert_eq!(thumb_left(max) + THUMB, NEXT_X);
        for percent in min..=max {
            assert_eq!(dragged(min, thumb_left(percent) - THUMB_X), percent);
            assert_eq!(dragged(max, thumb_left(percent) - NEXT_X + THUMB), percent);
        }
        assert_eq!([dragged(50, -999.0), dragged(50, 999.0)], [min, max]);
    }

    /// OK sends what the player changed, once, and closes the window.
    #[test]
    fn a_confirmed_change_goes_to_the_server() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut world = World::new();
        world.init_resource::<AutoPotionSettings>();
        world.init_resource::<AutoPotionDraft>();
        let server = world.spawn((connection, AgentConnection)).id();
        let ok = world.spawn_empty().observe(on_confirm).id();
        let mut confirm = |on| {
            world.resource_mut::<AutoPotionDraft>().0.potions[Potion::Hp as usize].on = on;
            world.insert_resource(AutoPotionState { open: true });
            world.trigger(Activate { entity: ok });
            assert!(!world.resource::<AutoPotionState>().open);
            let connection = world.get::<SilkroadConnection>(server);
            connection.unwrap().queued()
        };

        assert!(confirm(false).is_empty());
        let frame = vec![2, 0x11, 0xB2, 0x12, 0x32, 0x13, 0x00, 0x8A];
        assert_eq!(confirm(true), [(0x7158, frame)]);
        assert!(confirm(true).is_empty());
    }

    /// The `CIFPML` description carries markup; only its authored breaks survive.
    #[test]
    fn pml_markup_is_stripped_to_plain_text() {
        assert_eq!(
            strip_pml("<sml2><font color=\"1,2,3,4\">Head</font><br>Body</sml2>"),
            "Head\nBody"
        );
    }
}
