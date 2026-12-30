//! COS info page — `resinfo/ifcosinfo.txt`, the first of the shell's three
//! pages (`GDR_COS_INFO:CIFCOSInfo`, id 121).
//!
//! Idea: the shell (`ui.rs`) already hosts three empty page containers; this
//! fills the first one from the descriptor rather than from a design. Every
//! rect, art path and string key below is transcribed from the user's own
//! `ifcosinfo.txt` (35 blocks, all of them here), and each constant names the
//! `GDR_*` block it came from so the transcription can be re-checked against
//! the data. Rects are in the page's own space — the page container is already
//! placed at vanilla's `12,66,331,314`, so nothing here is rebased again.
//!
//! The file carries one preprocessor branch, on `GDR_COS_INFO_NONE`:
//! `UI_UPDATE_2009_FIRST` is defined (`Media/config/define.txt:17`), so the
//! live rect is `68,191,194,11` with `HAlign=1`, not the `#else` arm's
//! `94,191,194,11`.
//!
//! **Where the values come from.** Vanilla ships the eight stat statics and the
//! two time statics with `Text=STRING,""`. Name, **level, EXP and HGP** all come
//! off `0x30C8`'s growth block (see [`packets::agent::pet::CosGrowth`], whose
//! three fields were `[U]` by name until the 2026-08-19 Grey Wolf capture); HP is
//! the entity's own vitals over characterdata `MaxHP`. The time that a pet is rented for is on no
//! COS packet either: it belongs to the item that called it, and comes with the
//! character's record and with `0x3040`.
//!
//! The six combat stats are on no COS packet at all. The client reads them off
//! its own tables, see [`combat_stat`]. `GDR_COS_INFO_NONE`
//! (`UIIT_MSG_COS_NOT_ABILITY`) is where the stats are unless a growth pet is
//! out, and a grab pet shows how long it is rented for where every other summon
//! has its life ([`CosInfoPart`]).
//!
//! Art sizes for the four `w=h=0` controls are measured from the user's PK2
//! (a `w=h=0` rect means "size to the art"): `pt_messagebox` 200x24,
//! `pt_time` 280x28, `pt_stat_window` 284x24, `com_mall_button` 76x24.

use bevy::prelude::*;

use packets::agent::pet::CosKind;

use crate::assets::FontAssets;
use crate::plugins::cos::ActiveCosList;
use crate::plugins::hud::cos::name::spawn_name_button;
use crate::plugins::hud::cos::state::{Cos, ShownCos, HGP_FULL};
use crate::plugins::hud::game_window::{abs_node, text_line};
use crate::plugins::net::entities::{EntityVitals, NetworkEntities};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientCharacterData, ClientLevelData, ClientUiStrings, Tables};

// --- Colours, straight off each block's FontColor ----------------------------

/// `FontColor=COLOR,"255,240,217,168"` — the eight stat captions.
const CAPTION_GOLD: Color = Color::srgb_u8(240, 217, 168);
/// `FontColor=COLOR,"255,255,255,255"` — every value static and the gauge
/// captions.
const VALUE_WHITE: Color = Color::WHITE;
/// `FontColor=COLOR,"255,153,153,153"` — `GDR_COS_INFO_NONE`, and the stats of
/// a weak pet.
const NONE_GREY: Color = Color::srgb_u8(153, 153, 153);

const ART: &str = "media://interface/";

// --- Rects (page space), one per GDR_* block ---------------------------------

/// `GDR_COS_GFRAME:CIFFrame` id 10 — the `frameg_wnd_` ring around the page.
const GFRAME_RECT: (f32, f32, f32, f32) = (8.0, 9.0, 315.0, 297.0);
/// The `frameg_wnd_` pieces, measured from the user's PK2: corners 24x16,
/// `mid_*` 128x16, `*_side` 24x52 — so the ring is 24px at the sides and 16px
/// top and bottom.
const GFRAME_SIDE: f32 = 24.0;
const GFRAME_TOP: f32 = 16.0;
/// `GDR_COS_BG_01:CIFNormalTile` id 5 — `com_bg_tile_b` fill inside it.
const BG_RECT: (f32, f32, f32, f32) = (32.0, 25.0, 267.0, 265.0);
/// `GDR_COS_INFO_BLACKBOX_NAME:CIFStatic` id 25, `pt_messagebox.ddj` (200x24).
const NAME_BOX_RECT: (f32, f32, f32, f32) = (25.0, 41.0, 200.0, 24.0);
/// `GDR_COS_INFO_NAME:CIFStatic` id 27, `HAlign=1` (centred).
const NAME_RECT: (f32, f32, f32, f32) = (45.0, 47.0, 164.0, 11.0);
/// `GDR_COS_INFO_NAME_BTN:CIFButton` id 26, `com_mall_button.ddj` (76x24).
const NAME_BTN_RECT: (f32, f32, f32, f32) = (232.0, 41.0, 76.0, 24.0);
/// `GDR_COS_INFO_TIME_WND:CIFStatic` id 50, `pt_time.ddj` (280x28).
const TIME_BOX_RECT: (f32, f32, f32, f32) = (26.0, 80.0, 280.0, 28.0);
/// `GDR_COS_INFO_TIME_STA` id 51 (`HAlign=2`, right) and `_TIME` id 52.
const TIME_CAPTION_RECT: (f32, f32, f32, f32) = (29.0, 88.0, 63.0, 11.0);
const TIME_VALUE_RECT: (f32, f32, f32, f32) = (106.0, 88.0, 188.0, 11.0);

/// The three gauge rows. Each row is a `pt_stat_window.ddj` plate (284x24, the
/// `w=h=0` `_STAT_*_WND` blocks), a right-aligned caption, a 228x12 gauge and a
/// centred percentage static. Vanilla's y values differ per row by design —
/// they are transcribed, not derived from a pitch.
struct GaugeRow {
    /// `GDR_COS_INFO_STAT_*_WND` id 30/31/32.
    plate: (f32, f32, f32, f32),
    /// `GDR_COS_INFO_*_STA` id 40/42/44, `HAlign=2`.
    caption: (f32, f32, f32, f32),
    /// `GDR_COS_INFO_*_GAUGE:CIFGauge` id 35/36/37.
    gauge: (f32, f32, f32, f32),
    /// `GDR_COS_INFO_*_PERCENT` id 41/43/45, `HAlign=1`.
    percent: (f32, f32, f32, f32),
    /// The gauge's own `DDJ=` art.
    art: &'static str,
    /// The caption's `Text=` key, with an English fallback.
    key: (&'static str, &'static str),
    /// What the static at `percent` tells.
    field: CosInfoField,
    part: CosInfoPart,
}

const HP_ROW: GaugeRow = GaugeRow {
    plate: (24.0, 83.0, 284.0, 24.0),
    caption: (36.0, 91.0, 28.0, 11.0),
    gauge: (75.0, 89.0, 228.0, 12.0),
    percent: (82.0, 90.0, 214.0, 11.0),
    art: "pet/pt_hp.ddj",
    key: ("PARAM_HP", "HP"),
    field: CosInfoField::HpPercent,
    part: CosInfoPart::Life,
};
const HGP_ROW: GaugeRow = GaugeRow {
    plate: (24.0, 113.0, 284.0, 24.0),
    caption: (36.0, 121.0, 28.0, 11.0),
    gauge: (75.0, 119.0, 228.0, 12.0),
    percent: (82.0, 121.0, 214.0, 11.0),
    art: "pet/pt_hgp.ddj",
    key: ("UIIT_STT_COSNEWUI_BASICINFO_HGP", "HGP"),
    field: CosInfoField::HgpPercent,
    part: CosInfoPart::GrowthPet,
};
const EXP_ROW: GaugeRow = GaugeRow {
    plate: (24.0, 142.0, 284.0, 24.0),
    caption: (36.0, 149.0, 28.0, 11.0),
    gauge: (75.0, 148.0, 228.0, 12.0),
    percent: (82.0, 149.0, 214.0, 11.0),
    art: "pet/pt_exp.ddj",
    key: ("UIO_CHARINFO_STT_EXP", "EXP"),
    field: CosInfoField::ExpPercent,
    part: CosInfoPart::GrowthPet,
};

/// `GDR_COS_INFO_NONE:CIFStatic` id 100 — the "this COS has no such ability"
/// line, live arm (`UI_UPDATE_2009_FIRST`).
const NONE_RECT: (f32, f32, f32, f32) = (68.0, 191.0, 194.0, 11.0);

/// The 4x2 stat grid: caption (`*_STA`) then value (`*_DATA`), in the file's
/// own order. Columns are at x=36/108 and x=174/246, rows at y=198/218/238/258.
struct StatCell {
    caption: (f32, f32, f32, f32),
    value: (f32, f32, f32, f32),
    key: (&'static str, &'static str),
    field: CosInfoField,
}

const STAT_CELLS: [StatCell; 8] = [
    // ids 60/65
    StatCell {
        caption: (36.0, 198.0, 59.0, 11.0),
        value: (108.0, 198.0, 59.0, 11.0),
        key: ("UIIT_CTL_COSNEWUI_PETINFO_LEVEL", "Level"),
        field: CosInfoField::Level,
    },
    // ids 61/66
    StatCell {
        caption: (36.0, 218.0, 59.0, 11.0),
        value: (108.0, 218.0, 59.0, 11.0),
        key: ("UIIT_STT_HIT_RATIO", "Hit ratio"),
        field: CosInfoField::HitRatio,
    },
    // ids 62/67
    StatCell {
        caption: (36.0, 238.0, 59.0, 11.0),
        value: (108.0, 238.0, 59.0, 11.0),
        key: ("UIIT_STT_PHYSICAL_ATTACK", "Phy. attack"),
        field: CosInfoField::PhysicalAttack,
    },
    // ids 63/68
    StatCell {
        caption: (36.0, 258.0, 59.0, 11.0),
        value: (108.0, 258.0, 59.0, 11.0),
        key: ("UIIT_STT_PHYSICAL_DEFENCE", "Phy. defense"),
        field: CosInfoField::PhysicalDefense,
    },
    // ids 71/76
    StatCell {
        caption: (174.0, 218.0, 59.0, 11.0),
        value: (246.0, 218.0, 59.0, 11.0),
        key: ("UIIT_STT_PARRY_RATIO", "Parry ratio"),
        field: CosInfoField::ParryRatio,
    },
    // ids 72/77
    StatCell {
        caption: (174.0, 238.0, 59.0, 11.0),
        value: (246.0, 238.0, 59.0, 11.0),
        key: ("UIIT_STT_MAGICAL_ATTACK", "Mag. attack"),
        field: CosInfoField::MagicalAttack,
    },
    // ids 73/78
    StatCell {
        caption: (174.0, 258.0, 59.0, 11.0),
        value: (246.0, 258.0, 59.0, 11.0),
        key: ("UIIT_STT_MAGICAL_DEFENCE", "Mag. defense"),
        field: CosInfoField::MagicalDefense,
    },
    // the file has no caption at (174,198): vanilla leaves that cell empty, so
    // the grid is 7 stats in a 4x2 frame. Kept as an explicit hole rather than
    // being closed up, because closing it would move six transcribed rects.
    StatCell {
        caption: (174.0, 198.0, 0.0, 0.0),
        value: (246.0, 198.0, 0.0, 0.0),
        key: ("", ""),
        field: CosInfoField::Unused,
    },
];

// --- Markers ----------------------------------------------------------------

/// A value static the state can write into.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CosInfoField {
    /// `GDR_COS_INFO_NAME` — the pet's own name (`0x30C8` body).
    Name,
    /// `GDR_COS_INFO_LEVEL_DATA` — the pet's own level from `0x30C8`'s growth
    /// block, falling back to characterdata `Lvl` for the kinds that carry no
    /// block. It used to read characterdata unconditionally, which is the
    /// *growth stage's* base level: the two agree on the ladder rows (a wolf at
    /// `COS_P_WOLF_005` is level 5 in both), but only the wire is right while a
    /// stage swap is in flight, and only the wire exists at all before one.
    Level,
    /// `GDR_COS_INFO_HGP_PERCENT` — `0x30C8`'s growth block, then `0x30C9`
    /// arm 4. Per-10,000, see [`super::state::HGP_FULL`].
    HgpPercent,
    /// `GDR_COS_INFO_HP_PERCENT` — the entity's own vitals over the
    /// characterdata `MaxHP` of the resolved (growth-stage) ref id.
    HpPercent,
    /// `GDR_COS_INFO_EXP_PERCENT` — `Cos::exp` over the leveldata column-1
    /// threshold at the pet's level. **`[V]`.**
    ///
    /// It shipped `[S]` first, reasoned from the binary: the original's pet
    /// level-up loop reads `FUN_00937f20(pet_level)`, which
    /// `docs/re/net/inbound/misc-debug.md:618` identifies as the `CRefLevel`
    /// (= `leveldata.txt`) row accessor, and round 2
    /// (`docs/re/round2/gamedata.md` G6a) reconstructs that record as
    /// `vtable | int Level | __int64 Exp | int×7` — putting the `__int64 Exp`
    /// at `+0x8` on **column 1**, the same curve a character levels on.
    ///
    /// The playtest then settled it. `packet_dump/0x30c9.log`'s 2026-08-19T22:25
    /// session replays exactly: seven exp deltas from the capture's own seed
    /// reproduce all three arm-7 model swaps (stages 3, 4, 5), and both rival
    /// readings die on the first kill — leveldata column 5 lands on stage 8, and
    /// resetting exp to 0 per level lands on stage 2. See
    /// [`super::state::apply_pet_exp_gain`], where that replay is a test.
    ExpPercent,
    /// This one and the five below it: see [`combat_stat`].
    HitRatio,
    PhysicalAttack,
    PhysicalDefense,
    ParryRatio,
    MagicalAttack,
    MagicalDefense,
    /// The empty cell in the 4x2 grid — never spawned.
    Unused,
}

/// What of the page is there for which pet [F OpenVSRO, e404152d5].
#[derive(Component, Clone, Copy)]
pub enum CosInfoPart {
    /// The gauge of its life.
    Life,
    /// The other gauges and the stats.
    GrowthPet,
    /// How long it is rented for.
    GrabPet,
    /// The `GDR_COS_INFO_NONE` line, where the stats of a growth pet are.
    NoStats,
}

impl CosInfoPart {
    fn is_for(self, pet: Option<CosKind>) -> bool {
        match self {
            CosInfoPart::Life => pet.is_some_and(|kind| kind != CosKind::GrabPet),
            CosInfoPart::GrowthPet => pet == Some(CosKind::GrowthPet),
            CosInfoPart::GrabPet => pet == Some(CosKind::GrabPet),
            CosInfoPart::NoStats => pet != Some(CosKind::GrowthPet),
        }
    }
}

/// `GDR_COS_INFO_TIME`, and the minutes that it shows.
#[derive(Component, Default)]
pub struct CosRentTime(Option<u32>);

/// The HGP gauge's fill node (width = HGP fraction).
#[derive(Component)]
pub struct CosHgpFill;

/// The HP gauge's fill node.
#[derive(Component)]
pub struct CosHpFill;

/// The EXP gauge's fill node.
#[derive(Component)]
pub struct CosExpFill;

// --- Building ---------------------------------------------------------------

/// Fill the `CosPage::Info` container. Called from `ui::spawn_cos_window` with
/// the page entity's child builder, so the page keeps owning its children.
pub fn build_info_page(
    page: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
    s: f32,
) {
    let img = |rect: (f32, f32, f32, f32), path: String, mode: NodeImageMode| {
        (
            abs_node(rect, s),
            ImageNode {
                image: asset_server.load(path),
                image_mode: mode,
                ..default()
            },
            Pickable::IGNORE,
        )
    };
    let label = |rect, text: String, color: Color, justify: Justify| {
        (
            Text::new(text),
            TextColor(color),
            text_line(fonts, 0, justify, rect),
        )
    };
    let ui = |key: &str, fallback: &str| ui_strings.get_or(key, fallback).to_string();

    // GDR_COS_BG_01 first, then the frame ring over it
    page.spawn(img(
        BG_RECT,
        format!("{ART}ifcommon/bg_tile/com_bg_tile_b.ddj"),
        NodeImageMode::Tiled {
            tile_x: true,
            tile_y: true,
            stretch_value: s,
        },
    ));
    // GDR_COS_GFRAME's DDJ is the `frameg_wnd_` PREFIX, i.e. a 9-slice: the
    // eight pieces measure 24x16 (corners), 128x16 (mid) and 24x52 (sides) in
    // the user's PK2, so the ring's border is 24px wide and 16px tall.
    let (fx, fy, fw, fh) = GFRAME_RECT;
    for ((x, y, w, h), piece) in [
        ((0.0, 0.0, GFRAME_SIDE, GFRAME_TOP), "left_up"),
        (
            (GFRAME_SIDE, 0.0, fw - 2.0 * GFRAME_SIDE, GFRAME_TOP),
            "mid_up",
        ),
        ((fw - GFRAME_SIDE, 0.0, GFRAME_SIDE, GFRAME_TOP), "right_up"),
        (
            (0.0, GFRAME_TOP, GFRAME_SIDE, fh - 2.0 * GFRAME_TOP),
            "left_side",
        ),
        (
            (
                fw - GFRAME_SIDE,
                GFRAME_TOP,
                GFRAME_SIDE,
                fh - 2.0 * GFRAME_TOP,
            ),
            "right_side",
        ),
        ((0.0, fh - GFRAME_TOP, GFRAME_SIDE, GFRAME_TOP), "left_down"),
        (
            (
                GFRAME_SIDE,
                fh - GFRAME_TOP,
                fw - 2.0 * GFRAME_SIDE,
                GFRAME_TOP,
            ),
            "mid_down",
        ),
        (
            (fw - GFRAME_SIDE, fh - GFRAME_TOP, GFRAME_SIDE, GFRAME_TOP),
            "right_down",
        ),
    ] {
        page.spawn(img(
            (fx + x, fy + y, w, h),
            format!("{ART}frame/frameg_wnd_{piece}.ddj"),
            NodeImageMode::Stretch,
        ));
    }

    // name box + centred name + the "give it a name" button
    page.spawn(img(
        NAME_BOX_RECT,
        format!("{ART}pet/pt_messagebox.ddj"),
        NodeImageMode::Stretch,
    ));
    page.spawn((
        CosInfoField::Name,
        label(NAME_RECT, String::new(), VALUE_WHITE, Justify::Center),
    ));
    spawn_name_button(page, asset_server, NAME_BTN_RECT);
    let (x, y, w, _) = NAME_BTN_RECT;
    page.spawn(label(
        (x, y + 6.0, w, 12.0),
        ui("UIIT_STT_COSNEWUI_BASICINFO_MAKENAME", "Name"),
        Color::srgb_u8(255, 245, 218),
        Justify::Center,
    ));

    // rent timer plate: caption right-aligned, value centred
    page.spawn((
        CosInfoPart::GrabPet,
        img(
            TIME_BOX_RECT,
            format!("{ART}pet/pt_time.ddj"),
            NodeImageMode::Stretch,
        ),
    ));
    page.spawn((
        CosInfoPart::GrabPet,
        label(
            TIME_CAPTION_RECT,
            ui("UIIT_STT_COSNEWUI_RENTTIME", "Rental period"),
            VALUE_WHITE,
            Justify::Right,
        ),
    ));
    page.spawn((
        CosInfoPart::GrabPet,
        CosRentTime::default(),
        label(TIME_VALUE_RECT, String::new(), VALUE_WHITE, Justify::Center),
    ));

    // the three gauge rows
    for row in [HP_ROW, HGP_ROW, EXP_ROW] {
        page.spawn((
            row.part,
            img(
                row.plate,
                format!("{ART}pet/pt_stat_window.ddj"),
                NodeImageMode::Stretch,
            ),
        ));
        page.spawn((
            row.part,
            label(
                row.caption,
                ui(row.key.0, row.key.1),
                VALUE_WHITE,
                Justify::Right,
            ),
        ));
        // CIFGauge Style=0 draws its art 1:1 and crops along X, so the fill is
        // a clipping wrapper over a full-width image, never a stretched one.
        let mut gauge_node = abs_node(row.gauge, s);
        gauge_node.overflow = Overflow::clip();
        page.spawn((row.part, gauge_node, Pickable::IGNORE))
            .with_children(|wrap| {
                let fill = Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(0.0),
                    height: Val::Percent(100.0),
                    overflow: Overflow::clip(),
                    ..default()
                };
                let mut fill = wrap.spawn((fill, Pickable::IGNORE));
                match row.field {
                    CosInfoField::HgpPercent => fill.insert(CosHgpFill),
                    CosInfoField::HpPercent => fill.insert(CosHpFill),
                    _ => fill.insert(CosExpFill),
                };
                fill.with_children(|fill| {
                    fill.spawn(img(
                        (0.0, 0.0, row.gauge.2, row.gauge.3),
                        format!("{ART}{}", row.art),
                        NodeImageMode::Stretch,
                    ));
                });
            });
        page.spawn((
            row.part,
            row.field,
            label(row.percent, String::new(), VALUE_WHITE, Justify::Center),
        ));
    }

    // the 4x2 stat grid (7 stats, one empty cell)
    for cell in STAT_CELLS {
        if cell.field == CosInfoField::Unused {
            continue;
        }
        page.spawn((
            CosInfoPart::GrowthPet,
            label(
                cell.caption,
                ui(cell.key.0, cell.key.1),
                CAPTION_GOLD,
                Justify::Left,
            ),
        ));
        page.spawn((
            CosInfoPart::GrowthPet,
            cell.field,
            label(cell.value, String::new(), VALUE_WHITE, Justify::Left),
        ));
    }

    // GDR_COS_INFO_NONE, centred (HAlign=1)
    page.spawn((
        CosInfoPart::NoStats,
        label(
            NONE_RECT,
            ui("UIIT_MSG_COS_NOT_ABILITY", "This COS has no such ability."),
            NONE_GREY,
            Justify::Center,
        ),
    ));
}

// --- Repaint ----------------------------------------------------------------

/// Mirror the summoned pet onto the page's statics and gauges.
///
/// HP is not gated on `CosState` changing: it follows the entity's own vitals,
/// which move with no COS packet in sight.
#[allow(clippy::type_complexity)]
pub fn apply_cos_info(
    shown: ShownCos,
    tables: Res<Tables>,
    list: Res<ActiveCosList>,
    index: Res<NetworkEntities>,
    vitals: Query<&EntityVitals>,
    mut values: Query<(&CosInfoField, &mut Text, &mut TextColor)>,
    mut hgp_fill: Query<&mut Node, (With<CosHgpFill>, Without<CosHpFill>, Without<CosExpFill>)>,
    mut hp_fill: Query<&mut Node, (With<CosHpFill>, Without<CosHgpFill>, Without<CosExpFill>)>,
    mut exp_fill: Query<&mut Node, (With<CosExpFill>, Without<CosHgpFill>, Without<CosHpFill>)>,
) {
    let char_data = &tables.character_data;
    let level_data = &tables.level_data;
    let cos = shown.get();
    // Live HP over the growth stage's own characterdata maximum, with the
    // summon-time seed as the fallback while the entity has not spawned.
    let hp = cos.and_then(|pet| {
        let body = index.get(pet.unique_id);
        let live = body.and_then(|entity| vitals.get(entity).ok());
        let seed = || list.get(pet.unique_id).map(|pet| (pet.hp, pet.hp_max));
        let (hp, max) = live.map(|life| (life.hp, life.max_hp)).or_else(seed)?;
        Some((u64::from(hp), u64::from(max)))
    });
    for mut node in hp_fill.iter_mut() {
        let width = Val::Percent(hp.map_or(0.0, fill));
        if node.width != width {
            node.width = width;
        }
    }
    let hp = hp.map(hp_text).unwrap_or_default();
    for (field, mut text, _) in values.iter_mut() {
        if *field == CosInfoField::HpPercent && text.0 != hp {
            text.0.clone_from(&hp);
        }
    }

    if !shown.is_changed() {
        return;
    }
    let level = cos.and_then(|cos| pet_level(cos, &char_data));
    let exp = cos.and_then(|cos| Some((cos.exp, exp_needed(level, &level_data)?)));
    for (field, mut text, mut color) in values.iter_mut() {
        let value = match (field, cos) {
            (_, None) => String::new(),
            (CosInfoField::Name, Some(cos)) => cos.shown_name(&tables),
            (CosInfoField::Level, Some(_)) => {
                level.map(|level| level.to_string()).unwrap_or_default()
            }
            (CosInfoField::HgpPercent, Some(cos)) => cos.hgp.map(hgp_text).unwrap_or_default(),
            (CosInfoField::HpPercent, Some(_)) => continue,
            (CosInfoField::ExpPercent, Some(_)) => exp.map(exp_text).unwrap_or_default(),
            (combat, Some(cos)) => {
                color.0 = if cos.is_weak() {
                    NONE_GREY
                } else {
                    VALUE_WHITE
                };
                combat_stat(*combat, cos, &tables).unwrap_or_default()
            }
        };
        if text.0 != value {
            text.0 = value;
        }
    }
    for mut node in hgp_fill.iter_mut() {
        let fraction = cos.and_then(|cos| cos.hgp_fraction()).unwrap_or(0.0);
        node.width = Val::Percent(fraction * 100.0);
    }
    for mut node in exp_fill.iter_mut() {
        node.width = Val::Percent(exp.map_or(0.0, fill));
    }
}

/// Show what is there for the pet that is out.
pub fn show_parts(shown: ShownCos, mut parts: Query<(Ref<CosInfoPart>, &mut Visibility)>) {
    let pet = shown.get().map(|pet| pet.kind);
    for (part, mut visibility) in &mut parts {
        if shown.is_changed() || part.is_added() {
            visibility.set_if_neq(if part.is_for(pet) {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }
    }
}

/// Tell how long the pet that is out is rented for yet.
pub fn show_rent(
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    mut times: Query<(&mut CosRentTime, &mut Text)>,
) {
    let left = inventories.single().ok().and_then(Inventory::rent_left);
    let minutes = left.map(|seconds| seconds / 60);
    for (mut shown, mut text) in &mut times {
        if shown.0 != minutes {
            shown.0 = minutes;
            let time = left.map(|seconds| rent_text(seconds, &tables.ui_strings));
            text.0 = time.unwrap_or_default();
        }
    }
}

/// The time that a pet is rented for, as the original writes it [F OpenVSRO, e404152d5].
pub fn rent_text(seconds: u32, ui_strings: &ClientUiStrings) -> String {
    let day = ui_strings.get_or("PARAM_DAY", "Day");
    let hour = ui_strings.get_or("PARAM_HOUR", "Hour");
    let minute = ui_strings.get_or("PARAM_MINUTE", "Minute");
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!("{}{day} {}{hour} {minutes}{minute}", hours / 24, hours % 24)
}

/// The pet's level: the wire's own value, or the growth stage's characterdata
/// `Lvl` for the kinds that carry no growth block.
fn pet_level(cos: &Cos, char_data: &ClientCharacterData) -> Option<u32> {
    cos.level.map(u32::from).or_else(|| {
        char_data
            .get(&(cos.ref_obj_id as i32))
            .and_then(|row| row.level())
    })
}

/// What the combat cell `field` says of a growth pet: values of its characterdata
/// row, and the power of its attack out of skilldata. A weak pet has half of each
/// [F OpenVSRO, e404152d5: CCOSDataMgr::RefreshCosStats].
fn combat_stat(field: CosInfoField, cos: &Cos, tables: &Tables) -> Option<String> {
    /// The kinds of an attack, bits of the first argument of its `'att'`.
    const PHYSICAL: i64 = 4;
    const MAGICAL: i64 = 8;

    let pet = tables.character_data.get(&(cos.ref_obj_id as i32))?;
    let part: u32 = if cos.is_weak() { 2 } else { 1 };
    let attack = |kind: i64| {
        let skills = pet.default_skills();
        let mut skills = skills.filter_map(|id| tables.skill_data.get(&(id as i32)));
        let skill = skills.find(|skill| skill.param_after("att").is_some_and(|is| is & kind != 0));
        let power = |n| Some(skill?.param_arg("att", n)? / i64::from(part));
        let range = power(2).zip(power(3));
        range.map_or("0".to_owned(), |(least, most)| format!("{least} ~ {most}"))
    };
    Some(match field {
        CosInfoField::HitRatio => (pet.hit_ratio() / part).to_string(),
        CosInfoField::PhysicalAttack => attack(PHYSICAL),
        CosInfoField::PhysicalDefense => (pet.physical_defence()? / part).to_string(),
        CosInfoField::ParryRatio => (pet.parry_ratio()? / part).to_string(),
        CosInfoField::MagicalAttack => attack(MAGICAL),
        CosInfoField::MagicalDefense => (pet.magical_defence() / part).to_string(),
        _ => return None,
    })
}

/// What a pet of `level` needs for the next one. `Cos::exp` is a *within-level* offset:
/// [`super::state::apply_pet_exp_gain`] subtracts each threshold that is crossed. The
/// provenance is on [`CosInfoField::ExpPercent`].
///
/// **None past the end of the table**, so that the gauge is blank there rather than stuck full.
fn exp_needed(level: Option<u32>, level_data: &ClientLevelData) -> Option<u64> {
    let level = u8::try_from(level?).ok()?;
    level_data.max_exp(level).filter(|needed| *needed > 0)
}

/// What there is of something, and the most that there can be.
type Share = (u64, u64);

/// How much of its gauge a share fills, in percent.
fn fill((now, most): Share) -> f32 {
    (now as f32 / most.max(1) as f32).min(1.0) * 100.0
}

/// What the original writes on the gauge of the life, the percent cut off
/// [F OpenVSRO, e404152d5: CIFCOSInfo].
fn hp_text((hp, most): Share) -> String {
    format!("{hp}/{most} ({}%)", hp * 100 / most.max(1))
}

/// What it writes on that of the hunger: one percent more than there is.
fn hgp_text(hgp: u16) -> String {
    format!("{}% ({hgp})", (hgp / (HGP_FULL / 100) + 1).min(100))
}

/// What it writes on that of the experience: never the full hundred percent.
fn exp_text((exp, needed): Share) -> String {
    let percent = (exp as f64 / needed as f64 * 100.0).min(99.99);
    format!("{exp}/{needed} ({percent:.2}%)")
}

#[cfg(test)]
pub(super) mod test {
    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::leveldata::LevelData;
    use crate::assets::textdata::skilldata::SkillData;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::ClientSkillData;
    use packets::agent::pet::{CosBody, CosGrowth};

    pub fn wolf(exp: u64, level: Option<u8>, hgp: Option<u16>) -> Cos {
        Cos {
            unique_id: 0x0002_6cd1,
            ref_obj_id: 6106,
            kind: CosKind::GrowthPet,
            body: CosBody {
                hp: 360,
                mp: 0,
                growth: level.map(|level| CosGrowth {
                    exp,
                    level,
                    hgp: hgp.unwrap_or(0),
                }),
                settings: Some(0),
                name: Some(String::new()),
                inventory_size: 0,
                items: Vec::new(),
                owner: None,
                summon_slot: None,
            },
            hgp,
            exp,
            level,
        }
    }

    /// leveldata column 1 for the first few levels, from the user's own
    /// `Media.pk2` table (row "1 118" = 118 exp to go 1 -> 2).
    fn leveldata() -> ClientLevelData {
        let mut data = LevelData::default();
        for (level, exp) in [(1u8, 118u64), (2, 320), (3, 1058)] {
            data.exp.insert(level, exp);
        }
        ClientLevelData::from_data(data)
    }

    /// The captured Grey Wolf, end to end: 77 exp at level 1 against the 118
    /// the client's own leveldata asks for. All three numbers come off one
    /// packet, which is the whole point of the change.
    #[test]
    fn the_captured_wolf_reads_level_one_at_sixty_five_percent() {
        let cos = wolf(77, Some(1), Some(9_932));
        let level = pet_level(&cos, &ClientCharacterData::default());
        assert_eq!(level, Some(1));

        let needed = exp_needed(level, &leveldata()).expect("level 1 has a threshold");
        assert_eq!(exp_text((cos.exp, needed)), "77/118 (65.25%)");
    }

    #[test]
    fn a_gauge_tells_the_number_and_the_percent() {
        assert_eq!(hp_text((360, 441)), "360/441 (81%)");
        assert_eq!(hgp_text(6_950), "70% (6950)");
        assert_eq!(hgp_text(HGP_FULL), "100% (10000)");
        assert_eq!(exp_text((118, 118)), "118/118 (99.99%)");
    }

    /// The arm-3 loop keeps `exp` under the level's threshold, so a fraction
    /// over 1.0 should be unreachable — but the loop stops at the end of the
    /// table and on a server whose rates outrun the curve, so the gauge draws
    /// full rather than overdrawing its own track.
    #[test]
    fn an_offset_over_the_threshold_pins_the_gauge_at_full() {
        assert_eq!(fill((1_180, 118)), 100.0);
    }

    /// Past the end of the table there is no threshold to be a fraction of, so
    /// the gauge goes blank rather than sitting full forever.
    #[test]
    fn a_level_off_the_end_of_the_table_leaves_the_gauge_blank() {
        assert_eq!(exp_needed(Some(140), &leveldata()), None);
    }

    /// The wolf of level 40 (6145) and its attack (3863), as they stand in the
    /// user's own tables. No growth pet there has a magical attack.
    #[test]
    fn a_weak_wolf_has_half_its_stats() {
        let row = |size, columns: &[(usize, &str)]| {
            let mut row = vec![String::from("0"); size];
            for (column, value) in columns {
                row[*column] = value.to_string();
            }
            row
        };
        let pet = [
            (71, "199"),
            (72, "318"),
            (75, "105"),
            (77, "105"),
            (83, "3863"),
        ];
        let hit = [
            (69, "6386804"),
            (70, "5"),
            (71, "104"),
            (72, "504"),
            (73, "590"),
            (74, "104"),
        ];
        let pets = CharacterData([(6145, test_row(row(105, &pet)))].into());
        let tables = Tables {
            character_data: ClientCharacterData::from_table(pets),
            skill_data: ClientSkillData::from_data(SkillData(
                [(3863, test_row(row(119, &hit)))].into(),
            )),
            ..default()
        };
        let stats = |hgp| {
            use CosInfoField::*;
            let mut cos = wolf(0, Some(40), Some(hgp));
            cos.ref_obj_id = 6145;
            let combat = [
                HitRatio,
                PhysicalAttack,
                PhysicalDefense,
                ParryRatio,
                MagicalAttack,
                MagicalDefense,
            ];
            combat.map(|field| combat_stat(field, &cos, &tables).unwrap())
        };
        assert_eq!(stats(3_001), ["105", "504 ~ 590", "199", "105", "0", "318"]);
        assert_eq!(stats(3_000), ["52", "252 ~ 295", "99", "52", "0", "159"]);
    }

    /// The kinds with no growth block fall back to the growth stage's own
    /// characterdata level, which is what every kind used to do.
    #[test]
    fn a_kind_without_a_growth_block_falls_back_to_characterdata() {
        let mut cos = wolf(0, None, None);
        cos.kind = CosKind::GrabPet;
        // an empty table -> no row, so no level rather than a made-up one
        assert_eq!(pet_level(&cos, &ClientCharacterData::default()), None);
        assert_eq!(exp_needed(None, &leveldata()), None);
    }

    #[test]
    fn a_grab_pet_has_its_rent_where_a_wolf_has_its_gauges() {
        let parts = [
            CosInfoPart::Life,
            CosInfoPart::GrowthPet,
            CosInfoPart::GrabPet,
            CosInfoPart::NoStats,
        ];
        let shown = |pet| parts.map(|part| part.is_for(pet));
        assert_eq!(shown(Some(CosKind::GrowthPet)), [true, true, false, false]);
        assert_eq!(shown(Some(CosKind::Vehicle)), [true, false, false, true]);
        assert_eq!(shown(Some(CosKind::GrabPet)), [false, false, true, true]);
        assert_eq!(shown(None), [false, false, false, true]);
    }

    #[test]
    fn a_rent_is_told_in_days_hours_and_minutes() {
        let seconds = ((2 * 24 + 23) * 60 + 59) * 60 + 59;
        let text = rent_text(seconds, &ClientUiStrings::default());
        assert_eq!(text, "2Day 23Hour 59Minute");
    }

    /// Every rect this page draws is inside vanilla's page control
    /// (`ifcos.txt`, `12,66,331,314` — the page's own space is 331x314).
    #[test]
    fn every_transcribed_rect_fits_the_page() {
        let page = (331.0, 314.0);
        let mut rects = vec![
            GFRAME_RECT,
            BG_RECT,
            NAME_BOX_RECT,
            NAME_RECT,
            NAME_BTN_RECT,
            TIME_BOX_RECT,
            TIME_CAPTION_RECT,
            TIME_VALUE_RECT,
            NONE_RECT,
        ];
        for row in [HP_ROW, HGP_ROW, EXP_ROW] {
            rects.extend([row.plate, row.caption, row.gauge, row.percent]);
        }
        for cell in STAT_CELLS {
            rects.extend([cell.caption, cell.value]);
        }
        for (x, y, w, h) in rects {
            assert!(x + w <= page.0, "{x}+{w} overflows the page width");
            assert!(y + h <= page.1, "{y}+{h} overflows the page height");
        }
    }

    /// The gauge rects are byte-identical to their art (228x12), which is what
    /// makes `CIFGauge Style=0`'s 1:1-and-crop reading applicable here.
    #[test]
    fn gauges_are_the_size_of_their_art() {
        for row in [HP_ROW, HGP_ROW, EXP_ROW] {
            assert_eq!((row.gauge.2, row.gauge.3), (228.0, 12.0), "{}", row.art);
        }
    }

    /// The stat grid is two columns of captions/values at vanilla's own x
    /// positions, four rows 20px apart — asserted so a later edit cannot
    /// silently re-space it.
    #[test]
    fn the_stat_grid_keeps_the_authored_columns_and_pitch() {
        let ys: Vec<f32> = STAT_CELLS
            .iter()
            .filter(|c| c.caption.0 == 36.0)
            .map(|c| c.caption.1)
            .collect();
        assert_eq!(ys, vec![198.0, 218.0, 238.0, 258.0]);
        for cell in STAT_CELLS {
            assert!(
                (cell.caption.0, cell.value.0) == (36.0, 108.0)
                    || (cell.caption.0, cell.value.0) == (174.0, 246.0),
                "{:?} is not on an authored column",
                cell.field
            );
        }
    }

    /// Vanilla authors seven stats in a 4x2 frame; the eighth cell carries no
    /// block at all, so it must stay unspawned rather than being filled.
    #[test]
    fn the_grid_has_one_authored_hole() {
        let unused = STAT_CELLS
            .iter()
            .filter(|c| c.field == CosInfoField::Unused)
            .count();
        assert_eq!(unused, 1);
        assert_eq!(STAT_CELLS.len() - unused, 7);
    }
}
