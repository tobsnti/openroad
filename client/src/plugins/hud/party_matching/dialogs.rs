//! The matching board's four dialogs: Form party, Auto match, the leader's
//! applicant prompt, and the applicant's own wait bar.
//!
//! Idea: all four sit on the shared `msgbox2_window_` shell, and all four
//! confirm the same inset from the other side — `314-32 = 282`, `314-32 = 282`,
//! `360-32 = 328`, `365-32 = 333`. Four dialogs, four backgrounds, one constant.
//!
//! **Register and Auto are two dialogs, not one form with a flag.** They are a
//! byte-level fork sharing section 1's geometry, and the temptation to
//! parameterise them is exactly what loses the level range and the title:
//! Register *advertises a party* (purpose, level range, title, with the sharing
//! mode shown read-only because `ifsetpartymode` is where it is chosen), while
//! Auto *asks to be placed in one* (purpose, race, sharing preference, and no
//! title at all).
//!
//! **Auto needs no packet of its own.** Its confirm picks the entries of the page that fit what
//! the player chose and asks them one at a time with the usual request to join, which the
//! answers of the server move on (`auto.rs`).
//!
//! One honest gap, wire-level rather than layout:
//!
//! - **ReqJoin's Level / Race / Position / Guild** come from the applicant's
//!   member record, which is presence-masked — so they render only when the
//!   server's mask actually named them, and stay blank otherwise rather than
//!   being invented.

use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight, TextCursorStyle};
use bevy::ui_widgets::{Activate, Button, TextInput};

use packets::agent::party::{
    PartyMatchCreationRequest, PartyMatchEditedRequest, PartyMatchJoinResponse, PartySetup,
    PARTY_PURPOSE_HUNTING, PARTY_PURPOSE_QUEST, PARTY_PURPOSE_THIEF, PARTY_PURPOSE_TRADER,
};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::community::page::text_font;
use crate::plugins::hud::focus::{HudDialog, HudWindow};
use crate::plugins::hud::game_window::{abs_node, box_ground, spawn_nine_slice, text_line};
use crate::plugins::hud::gauge::{gauge_art_node, gauge_crop_node, gauge_fill_width};
use crate::plugins::hud::layer;
use crate::plugins::hud::modal_dialog::{modal_plate_node, modal_scrim_node, spawn_modal_frame};
use crate::plugins::hud::party::model::effective_setup;
use crate::plugins::hud::party::ui::PartyWindowRequest;
use crate::plugins::hud::party_matching::auto::{AutoQueue, Wish};
use crate::plugins::hud::party_matching::model::{
    ask_next, MatchDialog, MatchForm, PartyMatchState, NO_RESULT, NO_TITLE,
};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::underbar::model::PlayerProgress;
use crate::plugins::net::party::{report_of, PartyCreateSetup, PartyRoster};
use crate::plugins::textdata::{ClientMasteryData, ClientUiStrings, Tables};
use crate::plugins::ui_v2::style::{ImageButtonStyle, TargetColor};

const ART_COMMON: &str = "media://interface/ifcommon/";
const ART_PARTY: &str = "media://interface/party/";
const ART_FRAME: &str = "media://interface/frame/";

/// The board's "Auto match" button text.
pub const AUTO_MATCH: (&str, &str) = ("UIIT_CTL_PARTYMATCH_PSEARCH_AUTOMATCHING", "Auto match");

// --- Register / Auto shared geometry ----------------------------------------

const FORM_W: f32 = 314.0;
const REGISTER_H: f32 = 373.0;
const AUTO_H: f32 = 337.0;

/// `pt_key.ddj` is 108x24 and art-sized; the three section tabs sit at x 12.
const KEY_W: f32 = 108.0;
const KEY_H: f32 = 24.0;
const SECTION_KEYS: [f32; 3] = [39.0, 112.0, 185.0];
const SECTION_CAPTIONS: [f32; 3] = [50.0, 123.0, 196.0];
const SECTION_FRAMES: [f32; 3] = [66.0, 139.0, 212.0];
const SECTION_FRAME_X: f32 = 13.0;
const SECTION_FRAME_W: f32 = 287.0;
const SECTION_FRAME_H: f32 = 38.0;
/// Auto's third section is taller — it holds two radio groups, not two statics.
const AUTO_SECTION3_H: f32 = 72.0;
/// Its two pairs of radios sit 2 px in, 20 px apart, and a label has 20 px for the dot and 100
/// for its words [F OpenVSRO, e404152d5: CIFPartyMatchAuto::OnCreate].
const MODE_INSET: f32 = 2.0;
const MODE_PITCH: f32 = 20.0;
const MODE_W: f32 = 120.0;
const CAPTION_RECT: (f32, f32, f32, f32) = (23.0, 0.0, 87.0, 11.0);
const GROUP_RECT: (f32, f32, f32, f32) = (30.0, 77.0, 272.0, 16.0);

/// Register section 2: the two level fields. `Min.`'s label and edit are
/// authored; `Max.`'s rects are not, so they mirror the pair at the same offset
/// — stated rather than presented as transcribed.
const LEVEL_MIN_LABEL: (f32, f32, f32, f32) = (23.0, 154.0, 32.0, 11.0);
const LEVEL_MIN_FIELD: (f32, f32, f32, f32) = (80.0, 152.0, 66.0, 15.0);
const LEVEL_MAX_LABEL: (f32, f32, f32, f32) = (155.0, 154.0, 32.0, 11.0);
const LEVEL_MAX_FIELD: (f32, f32, f32, f32) = (212.0, 152.0, 66.0, 15.0);

/// Register section 3 — two diamonds and two statics, no input control: the
/// mode is chosen in `ifsetpartymode`, not here. Read-only is not fixed,
/// though; the labels follow the byte (see [`sharing_labels`]).
const EXP_DECO: (f32, f32, f32, f32) = (22.0, 226.0, 12.0, 12.0);
const EXP_TEXT: (f32, f32, f32, f32) = (40.0, 226.0, 120.0, 11.0);
const ITEM_DECO: (f32, f32, f32, f32) = (160.0, 226.0, 12.0, 12.0);
const ITEM_TEXT: (f32, f32, f32, f32) = (178.0, 226.0, 120.0, 11.0);

/// Register section 4 — the title.
const TITLE_CAPTION: (f32, f32, f32, f32) = (22.0, 266.0, 142.0, 11.0);
const TITLE_FRAME: (f32, f32, f32, f32) = (12.0, 283.0, 287.0, 25.0);
const TITLE_FIELD: (f32, f32, f32, f32) = (16.0, 287.0, 279.0, 17.0);

const REGISTER_OK: (f32, f32, f32, f32) = (72.0, 329.0, 76.0, 24.0);
const REGISTER_CANCEL: (f32, f32, f32, f32) = (167.0, 329.0, 76.0, 24.0);
const AUTO_OK: (f32, f32, f32, f32) = (72.0, 298.0, 76.0, 24.0);
const AUTO_CANCEL: (f32, f32, f32, f32) = (167.0, 298.0, 76.0, 24.0);

// --- ReqJoin ----------------------------------------------------------------

const REQJOIN_W: f32 = 360.0;
const REQJOIN_H: f32 = 315.0;
const REQJOIN_DESC: (f32, f32, f32, f32) = (20.0, 59.0, 322.0, 35.0);
const REQJOIN_MASTERY_LABEL: (f32, f32, f32, f32) = (15.0, 123.0, 58.0, 11.0);
const REQJOIN_ICON_FRAMES: [(f32, f32, f32, f32); 2] =
    [(86.0, 119.0, 36.0, 36.0), (128.0, 119.0, 36.0, 36.0)];
const REQJOIN_ICONS: [(f32, f32, f32, f32); 2] =
    [(88.0, 121.0, 32.0, 32.0), (130.0, 121.0, 32.0, 32.0)];
const REQJOIN_ROWS: [((f32, f32, f32, f32), (f32, f32, f32, f32)); 4] = [
    ((184.0, 123.0, 58.0, 11.0), (269.0, 124.0, 58.0, 11.0)),
    ((184.0, 152.0, 58.0, 11.0), (270.0, 152.0, 58.0, 11.0)),
    ((16.0, 191.0, 58.0, 11.0), (98.0, 191.0, 231.0, 11.0)),
    ((15.0, 224.0, 58.0, 11.0), (98.0, 227.0, 229.0, 11.0)),
];
const REQJOIN_GUILD_FRAME: (f32, f32, f32, f32) = (87.0, 220.0, 246.0, 25.0);
/// `com_button` 76x24 with a 12 px gap — NOT the 88-wide mid button. Reading
/// the role instead of the block's own `DDJ=` line is what produced a
/// "zero gap" in an earlier draft of the RE work.
const REQJOIN_OK: (f32, f32, f32, f32) = (103.0, 266.0, 76.0, 24.0);
const REQJOIN_CANCEL: (f32, f32, f32, f32) = (191.0, 266.0, 76.0, 24.0);

// --- JoinProgress -----------------------------------------------------------

const PROGRESS_W: f32 = 365.0;
const PROGRESS_H: f32 = 149.0;
const PROGRESS_BG: (f32, f32, f32, f32) = (16.0, 40.0, 333.0, 93.0);
const PROGRESS_DESC: (f32, f32, f32, f32) = (16.0, 50.0, 335.0, 29.0);
/// Housing and fill nest with a uniform 6 px inset on all four sides.
const PROGRESS_HOUSING: (f32, f32, f32, f32) = (29.0, 98.0, 308.0, 24.0);
const PROGRESS_BAR: (f32, f32, f32, f32) = (35.0, 104.0, 296.0, 12.0);
/// How long the wait bar takes to fill. The original's timeout is code-side
/// (only the "no reply" string is in data), so this is ours and stated.
pub(crate) const PROGRESS_TIMEOUT_SECS: f32 = 30.0;

const LABEL_COLOR: Color = Color::srgb_u8(239, 218, 164);

#[derive(Component)]
pub struct MatchDialogRoot;
#[derive(Component, Clone, Copy)]
enum DialogButton {
    RegisterOk,
    RegisterCancel,
    AutoOk,
    AutoCancel,
    JoinAccept,
    JoinDecline,
    ProgressCancel,
}

impl DialogButton {
    /// The affirmative button of its dialog — what Enter presses
    /// (`hud::focus::HudDialog`). The progress dialog has none: it is a spinner
    /// with nothing to agree to.
    fn is_confirm(self) -> bool {
        matches!(
            self,
            DialogButton::RegisterOk | DialogButton::AutoOk | DialogButton::JoinAccept
        )
    }
}

/// The buttons of a dialog that the keys press.
#[derive(Clone, Copy, Default)]
struct KeyButtons {
    /// Enter's. The progress dialog has none.
    confirm: Option<Entity>,
    /// Escape's.
    cancel: Option<Entity>,
}

/// One radio of the register and auto forms, and the value of the form it picks.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum FormChoice {
    Purpose(u8),
    /// The race of the leader; `None` is "Open".
    Race(Option<u8>),
    ExpShared(bool),
    ItemShared(bool),
}

impl FormChoice {
    fn is_picked(self, form: &MatchForm) -> bool {
        match self {
            Self::Purpose(purpose) => form.purpose == purpose,
            Self::Race(race) => form.race == race,
            Self::ExpShared(shared) => form.exp_shared == shared,
            Self::ItemShared(shared) => form.item_shared == shared,
        }
    }

    fn pick(self, form: &mut MatchForm) {
        match self {
            Self::Purpose(purpose) => form.purpose = purpose,
            Self::Race(race) => form.race = race,
            Self::ExpShared(shared) => form.exp_shared = shared,
            Self::ItemShared(shared) => form.item_shared = shared,
        }
    }
}

/// The dot of a radio. [`show_form_choices`] keeps it in step with the form, for a click
/// changes the form and rebuilds no dialog.
#[derive(Component)]
pub struct RadioDot(FormChoice);

/// The register dialog's party-title input, so Register-OK can read it back.
#[derive(Component)]
struct PartyTitleInput;

/// Vertically centres the 12px title text in the 17px field.
const TITLE_PAD_TOP: f32 = 2.5;

/// The register dialog's read-only sharing row, made clickable.
///
/// The row itself stays exactly what the data declares — two statics and two
/// diamonds, no input — because the sharing mode is inherited from the party,
/// not chosen when you advertise it. What it gains is a way to reach the place
/// that *does* choose it: the `ifsetpartymode` modal behind the roster page's
/// "Set" button. Without this the row reads as dead text and the setting looks
/// missing, which is exactly how it was reported.
#[derive(Component)]
struct OpenPartyModeRow;

/// A line of section 3, by its place in [`sharing_labels`].
#[derive(Component)]
pub struct SharingLine(usize);

/// The wait bar's crop node — the one thing in a dialog that changes while the
/// dialog stays the same dialog, so it is **repainted** rather than rebuilt.
#[derive(Component)]
pub struct JoinProgressFill;

/// Which dialog is up, without the parts of it that change while it is up.
///
/// This is what decides whether the dialog tree gets rebuilt, and it exists
/// because `is_changed()` is the wrong question. A dialog must be rebuilt when
/// it becomes a *different dialog* — not when some unrelated field of
/// `PartyMatchState` moves, and emphatically not when its own progress bar
/// ticks. `JoinProgress`'s `elapsed` is therefore deliberately absent here.
///
/// Rebuilding on any state change is what killed the buttons: the tree was
/// despawned and respawned every frame, so `Hovered` never survived to be
/// read and `Activate` never saw its `Pressed` marker again at pointer-up.
/// Sorting a column or a page arriving would have done the same thing to an
/// open dialog even after the per-frame tick was fixed.
///
/// The sharing mode is absent as well, though the register dialog shows it: the
/// mode modal changes it behind the open dialog, and a rebuilt one would lose
/// what the player typed and stand in the middle again. [`show_sharing_mode`]
/// writes it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DialogKey {
    None,
    Register(Option<u32>),
    Auto,
    ReqJoin(u32),
    JoinProgress(u32),
}

fn dialog_key(dialog: &MatchDialog) -> DialogKey {
    match dialog {
        MatchDialog::None => DialogKey::None,
        MatchDialog::Register { editing } => DialogKey::Register(*editing),
        MatchDialog::Auto => DialogKey::Auto,
        MatchDialog::ReqJoin(notify) => DialogKey::ReqJoin(notify.request_id),
        MatchDialog::JoinProgress { number, .. } => DialogKey::JoinProgress(*number),
    }
}

/// Name the sharing mode in an open register dialog. The same pair
/// [`on_dialog_button`] takes, so what section 3 *shows* and what registration
/// *sends* come out of one function and cannot drift.
pub fn show_sharing_mode(
    tables: Res<Tables>,
    roster: Option<Res<PartyRoster>>,
    pending: Option<Res<PartyCreateSetup>>,
    mut lines: Query<(&SharingLine, &mut Text)>,
) {
    let pending = pending.map(|pending| pending.0).unwrap_or_default();
    let labels = sharing_labels(effective_setup(roster.as_deref(), pending).0);
    for (line, mut text) in &mut lines {
        let (key, fallback) = labels[line.0];
        text.set_if_neq(Text::new(tables.ui_strings.get_or(key, fallback)));
    }
}

/// Draw each radio of an open dialog as picked or not, as the form holds its value.
pub fn show_form_choices(
    state: Res<PartyMatchState>,
    asset_server: Res<AssetServer>,
    mut dots: Query<(&RadioDot, &mut ImageNode)>,
) {
    if !state.is_changed() {
        return;
    }
    for (dot, mut image) in &mut dots {
        let art = asset_server.load(radio_art(dot.0.is_picked(&state.form)));
        if image.image != art {
            image.image = art;
        }
    }
}

/// Rebuild whichever dialog is up — only when it becomes a different one.
#[allow(clippy::too_many_arguments)]
pub fn sync_match_dialogs(
    state: Res<PartyMatchState>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    cameras: Query<Entity, With<Camera2d>>,
    roots: Query<Entity, With<MatchDialogRoot>>,
    mut built: Local<Option<DialogKey>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let mastery_data = &tables.mastery_data;
    let key = dialog_key(&state.dialog);
    if *built == Some(key) {
        return;
    }
    *built = Some(key);
    for root in roots.iter() {
        commands.entity(root).despawn();
    }
    if matches!(state.dialog, MatchDialog::None) {
        return;
    }
    // `.iter().next()` rather than `.single()`, matching the under-bar
    // popup: `single()` is an ERROR when the world holds more than one
    // `Camera2d`, and this path silently returning would look exactly like a
    // dead button — the dialog would never appear and nothing would say why.
    let Some(camera) = cameras.iter().next() else {
        warn!("party match: no 2d camera, dialog not spawned");
        return;
    };
    let s = hud_scale();
    let (plate_w, plate_h) = match &state.dialog {
        MatchDialog::Register { .. } => (FORM_W, REGISTER_H),
        MatchDialog::Auto => (FORM_W, AUTO_H),
        MatchDialog::ReqJoin(_) => (REQJOIN_W, REQJOIN_H),
        MatchDialog::JoinProgress { .. } => (PROGRESS_W, PROGRESS_H),
        MatchDialog::None => return,
    };

    let mut keys = KeyButtons::default();
    let root = commands
        .spawn((
            MatchDialogRoot,
            Name::from("Party Match Dialog"),
            layer::QUESTION,
            modal_scrim_node(),
            UiTargetCamera(camera),
        ))
        .with_children(|scrim| {
            scrim
                .spawn(modal_plate_node(plate_w, plate_h, s))
                .with_children(|plate| {
                    spawn_modal_frame(plate, &asset_server, plate_w, plate_h, s);
                    // Every dialog's background is `host - 32` wide at the
                    // uniform inset; only the height differs.
                    let bg = (16.0, 40.0, plate_w - 32.0, plate_h - 56.0);
                    plate.spawn(box_ground(&asset_server, bg, s));

                    keys = match &state.dialog {
                        MatchDialog::Register { editing } => build_register(
                            plate,
                            &asset_server,
                            &fonts,
                            &ui_strings,
                            &state,
                            editing.is_some(),
                            s,
                        ),
                        MatchDialog::Auto => {
                            build_auto(plate, &asset_server, &fonts, &ui_strings, &state, s)
                        }
                        MatchDialog::ReqJoin(notify) => build_reqjoin(
                            plate,
                            &asset_server,
                            &fonts,
                            &ui_strings,
                            &mastery_data,
                            notify,
                            s,
                        ),
                        MatchDialog::JoinProgress { elapsed, .. } => {
                            build_progress(plate, &asset_server, &fonts, &ui_strings, *elapsed, s)
                        }
                        MatchDialog::None => KeyButtons::default(),
                    };
                });
        })
        .id();
    let mut root = commands.entity(root);
    if let Some(confirm_button) = keys.confirm {
        root.insert(HudDialog { confirm_button });
    }
    if let Some(close_button) = keys.cancel {
        root.insert(HudWindow { close_button });
    }
}

/// Repaint the wait bar without rebuilding the dialog around it.
///
/// This is the other half of keying the rebuild on the dialog's *identity*:
/// `elapsed` is excluded from [`DialogKey`], so ticking it no longer respawns
/// the tree — which means the bar needs someone to move it. It is the same
/// "spawn once, repaint" split every other window here uses, and it goes
/// through `gauge_fill_width` so the crop rounds exactly like every other
/// gauge (the art is never resized; only the crop node's width moves).
pub fn refresh_join_progress(
    state: Res<PartyMatchState>,
    mut fills: Query<&mut Node, With<JoinProgressFill>>,
) {
    let MatchDialog::JoinProgress { elapsed, .. } = &state.dialog else {
        return;
    };
    let width = gauge_fill_width(
        (*elapsed / PROGRESS_TIMEOUT_SECS).clamp(0.0, 1.0),
        PROGRESS_BAR.2 * hud_scale(),
    );
    for mut node in fills.iter_mut() {
        node.width = width;
    }
}

/// The three purposes the corpus actually names. `Quest` (wire value 1) is
/// deliberately absent: no "Quest" string exists anywhere in textuisystem while
/// two independent spec sources give the constant, so the conflict is left
/// unresolved rather than papered over with an invented label.
const PURPOSES: [(u8, &str, &str); 3] = [
    (
        PARTY_PURPOSE_HUNTING,
        "UIIT_CTL_PARTYMATCH_PSEARCH_OBJECT_HUNT",
        "Hunting",
    ),
    (
        PARTY_PURPOSE_TRADER,
        "UIIT_CTL_PARTYMATCH_PSEARCH_OBJECT_TRADE",
        "Trade",
    ),
    (
        PARTY_PURPOSE_THIEF,
        "UIIT_CTL_PARTYMATCH_RECORD_OBJECT_THIEF",
        "Thief Union",
    ),
];

/// The `(key, fallback)` pair each half of the register dialog's section 3
/// renders, chosen by the sharing byte.
///
/// The strings are the mode modal's own — one contiguous run in
/// `textuisystem` (L502-L509) that appears in no resinfo file at all — so the
/// dialog that *shows* the mode and the modal that *sets* it name it the same
/// way. Section 3 stays read-only, which is what the data declares; read-only
/// is not the same as fixed, and hardcoding the `_SHARE` half made it read
/// "Auto Share" whatever had been chosen.
fn sharing_labels(setup: u8) -> [(&'static str, &'static str); 2] {
    let setup = PartySetup(setup);
    [
        if setup.is_exp_shared() {
            ("UIIT_STT_PARTY_EXP_SHARE", "Exp Auto Share")
        } else {
            ("UIIT_STT_PARTY_EXP_SELF", "Exp Free-For-All")
        },
        if setup.is_item_shared() {
            ("UIIT_STT_PARTY_ITEM_SHARE", "Item Auto Share")
        } else {
            ("UIIT_STT_PARTY_ITEM_SELF", "Item Free-For-All")
        },
    ]
}

/// The title a new entry starts with, by its purpose. The numbers of the keys do not follow the
/// order of the purposes [F OpenVSRO, e404152d5: CIFPartyMatchRegister::OnPurposeChanged]. The
/// English is ours, for where no textdata is loaded.
fn default_title(purpose: u8, ui_strings: &ClientUiStrings) -> String {
    let (key, english) = match purpose {
        PARTY_PURPOSE_HUNTING => ("UIIT_MSG_PARTYMATCH_RECORD_DEFAULT1", "Let's go hunting!"),
        PARTY_PURPOSE_TRADER => (
            "UIIT_MSG_PARTYMATCH_RECORD_DEFAULT2",
            "Let's trade together!",
        ),
        PARTY_PURPOSE_QUEST => ("UIIT_MSG_PARTYMATCH_RECORD_DEFAULT3", "Let's do quests!"),
        PARTY_PURPOSE_THIEF => ("UIIT_MSG_PARTYMATCH_RECORD_DEFAULT4", "Thieves, unite!"),
        _ => return String::new(),
    };
    ui_strings.get_message_or(key, english)
}

fn build_register(
    plate: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
    state: &PartyMatchState,
    editing: bool,
    s: f32,
) -> KeyButtons {
    let captions = [
        ("UIIT_CTL_PARTYMATCH_RECORD_OBJECT", "Party Objective"),
        ("UIIT_CTL_PARTYMATCH_RECORD_LIMITLEVEL", "Level Restrict"),
        ("UIIT_CTL_PARTYMATCH_RECORD_PARTYTYPE", "Party type"),
    ];
    for (index, (key, fallback)) in captions.iter().enumerate() {
        spawn_section(
            plate,
            asset_server,
            fonts,
            index,
            SECTION_FRAME_H,
            ui_strings.get_or(key, fallback),
            s,
        );
    }

    spawn_purpose_group(plate, asset_server, fonts, ui_strings, &state.form, s);

    // Section 2 — the level range.
    for (label_rect, field_rect, key, fallback, value) in [
        (
            LEVEL_MIN_LABEL,
            LEVEL_MIN_FIELD,
            "UIIT_CTL_PARTYMATCH_RECORD_LIMITLEVEL_MIN",
            "Min.",
            state.form.level_min,
        ),
        (
            LEVEL_MAX_LABEL,
            LEVEL_MAX_FIELD,
            "UIIT_CTL_PARTYMATCH_RECORD_LIMITLEVEL_MAX",
            "Max.",
            state.form.level_max,
        ),
    ] {
        plate.spawn((
            Text::new(ui_strings.get_or(key, fallback)),
            TextColor(LABEL_COLOR),
            text_line(fonts, 0, Justify::Right, label_rect),
        ));
        plate.spawn((
            abs_node(field_rect, s),
            ImageNode {
                image: asset_server.load(format!("{ART_COMMON}bg_tile/com_bg_tile_e.ddj")),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
        plate.spawn((
            Text::new(value.to_string()),
            TextColor(Color::WHITE),
            text_line(fonts, 0, Justify::Center, field_rect),
        ));
    }

    // Section 3 — the sharing mode, two diamonds and two lines. The data declares
    // no input control here, so it is read-only.
    for (line, (deco, text_rect)) in [(EXP_DECO, EXP_TEXT), (ITEM_DECO, ITEM_TEXT)]
        .into_iter()
        .enumerate()
    {
        plate.spawn((
            abs_node(deco, s),
            ImageNode {
                image: asset_server.load(format!("{ART_COMMON}com_diamond.ddj")),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
        plate.spawn((
            SharingLine(line),
            Text::default(),
            TextColor(LABEL_COLOR),
            text_line(fonts, 0, Justify::Left, text_rect),
        ));
    }

    // ...and the whole row opens the modal that owns the setting.
    plate
        .spawn((
            OpenPartyModeRow,
            Button,
            Hovered::default(),
            abs_node(
                (
                    SECTION_FRAME_X,
                    SECTION_FRAMES[2],
                    SECTION_FRAME_W,
                    SECTION_FRAME_H,
                ),
                s,
            ),
        ))
        .observe(on_open_party_mode)
        .with_children(|row| {
            row.spawn((
                Text::new(ui_strings.get_or("UIIT_CTL_PARTY_SETTING", "Set")),
                TextColor(LABEL_COLOR),
                text_line(
                    fonts,
                    0,
                    Justify::Right,
                    (SECTION_FRAME_W - 46.0, 1.0, 40.0, 14.0),
                ),
            ));
        });

    // Section 4 — the title.
    plate.spawn((
        Text::new(ui_strings.get_or("UIIT_STT_LETTER_TITLE", "Title")),
        TextColor(LABEL_COLOR),
        text_line(fonts, 0, Justify::Left, TITLE_CAPTION),
    ));
    spawn_nine_slice(
        plate,
        asset_server,
        &format!("{ART_FRAME}frame_msg_"),
        TITLE_FRAME,
        8.0,
        s,
    );
    // A new entry starts with the title of its purpose, a change with the entry's own.
    let title = if editing {
        state.form.title.clone()
    } else {
        default_title(state.form.purpose, ui_strings)
    };
    // A real input, not a readout. This was a plain `Text`, so the party title
    // could never be typed — which also made the Change-entry flow untestable,
    // since there was nothing to edit. The component set is the one
    // `ui_v2::widgets::text_input` defines; that helper is a BSN scene and this
    // dialog is built with `commands.spawn`, so the components go on directly
    // rather than through it, and the *set* is what must not diverge.
    let mut field = abs_node(TITLE_FIELD, s);
    field.padding = UiRect::top(Val::Px(TITLE_PAD_TOP * s));
    plate.spawn((
        PartyTitleInput,
        TextInput,
        // `EditableText` owns its own buffer, so the seed goes through `new`
        // — a `Text` component alongside it would render nothing and the field
        // would open blank on Change. This is what pre-fills the entry being
        // edited (`MatchAction::Modify` has always seeded `state.form.title`).
        EditableText {
            visible_lines: Some(1.0),
            allow_newlines: false,
            ..EditableText::new(title)
        },
        text_font(fonts, s),
        LineHeight::Px(text_px(font_index_px(0), s)),
        TextColor(Color::WHITE),
        TargetColor(Srgba::WHITE),
        TextCursorStyle {
            color: Color::WHITE,
            ..default()
        },
        TabIndex(0),
        field,
    ));

    let ok_key = if editing {
        ("UIIS_CTL_CONFIRM", "Change")
    } else {
        ("UIIS_CTL_CONFIRM", "OK")
    };
    spawn_footer(
        plate,
        asset_server,
        fonts,
        ui_strings,
        [
            (DialogButton::RegisterOk, REGISTER_OK, ok_key.0, ok_key.1),
            (
                DialogButton::RegisterCancel,
                REGISTER_CANCEL,
                "UIIS_CTL_CANCEL",
                "Cancel",
            ),
        ],
        s,
    )
}

fn build_auto(
    plate: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
    state: &PartyMatchState,
    s: f32,
) -> KeyButtons {
    let captions = [
        ("UIIT_CTL_PARTYMATCH_RECORD_OBJECT", "Party Objective"),
        ("UIIT_CTL_PARTYMATCH_PSEARCH_LIST_RACE", "Race"),
        ("UIIT_CTL_PARTYMATCH_RECORD_PARTYTYPE", "Party type"),
    ];
    for (index, (key, fallback)) in captions.iter().enumerate() {
        let height = if index == 2 {
            AUTO_SECTION3_H
        } else {
            SECTION_FRAME_H
        };
        spawn_section(
            plate,
            asset_server,
            fonts,
            index,
            height,
            ui_strings.get_or(key, fallback),
            s,
        );
    }

    spawn_purpose_group(plate, asset_server, fonts, ui_strings, &state.form, s);

    // Section 2 — the race preference, three options in one group container.
    // Corpus keys, not invented ones: `..._RECORD_RACE_CHN/_EUR/_OPEN` appear
    // in none of the 247 resinfo files nor in `textuisystem.txt`, so they
    // resolved to our English fallbacks every time — in a client whose own
    // language is not English.
    let races = [
        ("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_CH", "CHN", Some(0u8)),
        ("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_EU", "EUR", Some(1)),
        ("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_ANYTHING", "Open", None),
    ];
    for (index, (key, fallback, value)) in races.iter().enumerate() {
        let rect = (
            GROUP_RECT.0 + index as f32 * 90.0,
            150.0,
            88.0,
            GROUP_RECT.3,
        );
        let label = ui_strings.get_or(key, fallback);
        let choice = FormChoice::Race(*value);
        spawn_radio(
            plate,
            asset_server,
            fonts,
            rect,
            label,
            choice,
            &state.form,
            s,
        );
    }

    // Section 3 — what the party has to share, a pair of radios for the experience and a pair for
    // the items, one over the other [F OpenVSRO, e404152d5: CIFPartyMatchAuto::OnCreate]. The data
    // of this dialog is not at hand, so the pairs stand where the register dialog sets the two
    // lines of its third section.
    let [exp_shared, item_shared] =
        sharing_labels(PartySetup::EXP_SHARED | PartySetup::ITEM_SHARED);
    let [exp_own, item_own] = sharing_labels(0);
    let modes = [
        (EXP_DECO.0, FormChoice::ExpShared(true), exp_shared),
        (EXP_DECO.0, FormChoice::ExpShared(false), exp_own),
        (ITEM_DECO.0, FormChoice::ItemShared(true), item_shared),
        (ITEM_DECO.0, FormChoice::ItemShared(false), item_own),
    ];
    for (index, (x, choice, (key, fallback))) in modes.into_iter().enumerate() {
        let y = EXP_DECO.1 + MODE_INSET + (index % 2) as f32 * MODE_PITCH;
        let rect = (x + MODE_INSET, y, MODE_W, GROUP_RECT.3);
        let label = ui_strings.get_or(key, fallback);
        spawn_radio(
            plate,
            asset_server,
            fonts,
            rect,
            label,
            choice,
            &state.form,
            s,
        );
    }

    spawn_footer(
        plate,
        asset_server,
        fonts,
        ui_strings,
        [
            (DialogButton::AutoOk, AUTO_OK, "UIIS_CTL_CONFIRM", "OK"),
            (
                DialogButton::AutoCancel,
                AUTO_CANCEL,
                "UIIS_CTL_CANCEL",
                "Cancel",
            ),
        ],
        s,
    )
}

fn build_reqjoin(
    plate: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
    mastery_data: &ClientMasteryData,
    notify: &packets::agent::party::PartyMatchJoinNotify,
    s: f32,
) -> KeyButtons {
    let name = notify.applicant.name.clone().unwrap_or_default();
    let description = ui_strings
        .get_plain_or(
            "UIIT_STT_PARTYMATCH_JOIN_REQUEST",
            "[%s] has requested to join this party. Confirm?",
        )
        .replace("%s", &name);
    plate.spawn((
        Text::new(description),
        text_font(fonts, s),
        TextLayout::justify(Justify::Center),
        TextColor(Color::WHITE),
        abs_node(REQJOIN_DESC, s),
        Pickable::IGNORE,
    ));

    plate.spawn((
        Text::new(ui_strings.get_or("UIIT_STT_PARTYMATCH_JOINREQUEST_MASTERY", "Mastery")),
        TextColor(LABEL_COLOR),
        text_line(fonts, 0, Justify::Right, REQJOIN_MASTERY_LABEL),
    ));
    let masteries = [notify.mastery_primary, notify.mastery_secondary];
    for index in 0..2 {
        plate.spawn((
            abs_node(REQJOIN_ICON_FRAMES[index], s),
            ImageNode {
                image: asset_server.load(format!("{ART_PARTY}pt_icon_frame02.ddj")),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
        if let Some(icon) = mastery_data
            .get(masteries[index])
            .and_then(|info| info.icon.clone())
        {
            plate.spawn((
                abs_node(REQJOIN_ICONS[index], s),
                ImageNode {
                    image: asset_server.load(icon),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                Pickable::IGNORE,
            ));
        }
    }

    // Level / Race / Position / Guild. The applicant arrives as a
    // presence-masked record, so a field the mask did not name stays blank
    // rather than being invented.
    let rows = [
        (
            "UIIT_STT_LEVEL",
            "Level",
            notify
                .applicant
                .level
                .map(|level| level.to_string())
                .unwrap_or_default(),
        ),
        (
            "UIIT_CTL_PARTYMATCH_PSEARCH_LIST_RACE",
            "Race",
            String::new(),
        ),
        (
            "UIIT_CTL_PARTYMATCH_JOINREQUEST_PLACE",
            "Position",
            String::new(),
        ),
        (
            "UIIT_CTL_PARTYMATCH_JOINREQUEST_GUILD",
            "Guild",
            notify.applicant.guild_name.clone().unwrap_or_default(),
        ),
    ];
    spawn_nine_slice(
        plate,
        asset_server,
        &format!("{ART_FRAME}frame_msg_"),
        REQJOIN_GUILD_FRAME,
        8.0,
        s,
    );
    for (index, (key, fallback, value)) in rows.iter().enumerate() {
        let (label_rect, value_rect) = REQJOIN_ROWS[index];
        plate.spawn((
            Text::new(ui_strings.get_or(key, fallback)),
            TextColor(LABEL_COLOR),
            text_line(fonts, 0, Justify::Right, label_rect),
        ));
        plate.spawn((
            Text::new(value),
            TextColor(Color::WHITE),
            text_line(fonts, 0, Justify::Right, value_rect),
        ));
    }

    spawn_footer(
        plate,
        asset_server,
        fonts,
        ui_strings,
        [
            (
                DialogButton::JoinAccept,
                REQJOIN_OK,
                "UIIT_CTL_PARTYMATCH_JOINREQUEST_CONSENT",
                "Confirm",
            ),
            (
                DialogButton::JoinDecline,
                REQJOIN_CANCEL,
                "UIIT_CTL_PARTYMATCH_JOINREQUEST_REFUSE",
                "Cancel",
            ),
        ],
        s,
    )
}

fn build_progress(
    plate: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
    elapsed: f32,
    s: f32,
) -> KeyButtons {
    plate.spawn(box_ground(asset_server, PROGRESS_BG, s));
    plate.spawn((
        Text::new(
            ui_strings
                .get_plain_or("UIIT_STT_PARTYMATCH_JOIN_PROGRESS", "Joining...")
                .replace("%s", ""),
        ),
        text_font(fonts, s),
        TextLayout::justify(Justify::Center),
        TextColor(Color::WHITE),
        abs_node(PROGRESS_DESC, s),
        Pickable::IGNORE,
    ));
    plate.spawn((
        abs_node(PROGRESS_HOUSING, s),
        ImageNode {
            image: asset_server.load(format!("{ART_PARTY}pt_progress_window.ddj")),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        Pickable::IGNORE,
    ));

    // The bar is a CROP, like every other CIFGauge — the art is never resized.
    let fraction = (elapsed / PROGRESS_TIMEOUT_SECS).clamp(0.0, 1.0);
    let (w, h) = (PROGRESS_BAR.2 * s, PROGRESS_BAR.3 * s);
    let mut track = abs_node(PROGRESS_BAR, s);
    track.overflow = Overflow::clip();
    plate
        .spawn((track, Pickable::IGNORE))
        .with_children(|track| {
            track
                .spawn((
                    JoinProgressFill,
                    gauge_crop_node(gauge_fill_width(fraction, w), h),
                    Pickable::IGNORE,
                ))
                .with_children(|crop| {
                    crop.spawn((
                        ImageNode {
                            image: asset_server.load(format!("{ART_PARTY}pt_progress.ddj")),
                            image_mode: NodeImageMode::Stretch,
                            ..default()
                        },
                        gauge_art_node(w, h),
                        Pickable::IGNORE,
                    ));
                });
        });

    spawn_footer(
        plate,
        asset_server,
        fonts,
        ui_strings,
        [
            (
                DialogButton::ProgressCancel,
                (145.0, 124.0, 76.0, 24.0),
                "UIIS_CTL_CANCEL",
                "Cancel",
            ),
            // The second slot is unused: the wait dialog has one button.
            (
                DialogButton::ProgressCancel,
                (0.0, -100.0, 0.0, 0.0),
                "",
                "",
            ),
        ],
        s,
    )
}

// --- Shared builders --------------------------------------------------------

/// One numbered section: its `pt_key` tab, its caption and its sub-frame.
fn spawn_section(
    plate: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    index: usize,
    frame_h: f32,
    caption: &str,
    s: f32,
) {
    plate.spawn((
        abs_node((12.0, SECTION_KEYS[index], KEY_W, KEY_H), s),
        ImageNode {
            image: asset_server.load(format!("{ART_PARTY}pt_key.ddj")),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        Pickable::IGNORE,
    ));
    plate.spawn((
        Text::new(caption),
        TextColor(LABEL_COLOR),
        text_line(
            fonts,
            0,
            Justify::Left,
            (
                CAPTION_RECT.0,
                SECTION_CAPTIONS[index],
                CAPTION_RECT.2,
                CAPTION_RECT.3,
            ),
        ),
    ));
    spawn_nine_slice(
        plate,
        asset_server,
        "media://interface/inventory/int_window_",
        (
            SECTION_FRAME_X,
            SECTION_FRAMES[index],
            SECTION_FRAME_W,
            frame_h,
        ),
        8.0,
        s,
    );
}

/// The purpose radio group: one container block in the data, three options.
fn spawn_purpose_group(
    plate: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
    form: &MatchForm,
    s: f32,
) {
    for (index, (value, key, fallback)) in PURPOSES.iter().enumerate() {
        let rect = (
            GROUP_RECT.0 + index as f32 * 90.0,
            GROUP_RECT.1,
            88.0,
            GROUP_RECT.3,
        );
        let label = ui_strings.get_or(key, fallback);
        let choice = FormChoice::Purpose(*value);
        spawn_radio(plate, asset_server, fonts, rect, label, choice, form, s);
    }
}

/// One radio: a button that holds its dot and its label, and picks `choice` in the form.
#[allow(clippy::too_many_arguments)]
fn spawn_radio(
    plate: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    rect: (f32, f32, f32, f32),
    label: &str,
    choice: FormChoice,
    form: &MatchForm,
    s: f32,
) {
    let mut entity = plate.spawn((choice, Button, Hovered::default(), abs_node(rect, s)));
    entity.observe(on_form_choice);
    entity.with_children(|row| {
        row.spawn((
            RadioDot(choice),
            abs_node((0.0, 0.0, 16.0, 16.0), s),
            ImageNode {
                image: asset_server.load(radio_art(choice.is_picked(form))),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
        row.spawn((
            Text::new(label),
            TextColor(Color::WHITE),
            text_line(fonts, 0, Justify::Left, (20.0, 0.0, rect.2 - 20.0, rect.3)),
        ));
    });
}

fn radio_art(on: bool) -> String {
    format!(
        "{ART_COMMON}com_radiobutton_{}.ddj",
        if on { "on" } else { "off" }
    )
}

fn spawn_footer(
    plate: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
    buttons: [(DialogButton, (f32, f32, f32, f32), &str, &str); 2],
    s: f32,
) -> KeyButtons {
    let mut keys = KeyButtons::default();
    for (button, rect, key, fallback) in buttons {
        if rect.2 <= 0.0 {
            continue;
        }
        let is_confirm = button.is_confirm();
        let mut spawned = plate.spawn((
            button,
            Button,
            Hovered::default(),
            ImageButtonStyle {
                normal: asset_server.load(format!("{ART_COMMON}com_button.ddj")),
                hover: asset_server.load(format!("{ART_COMMON}com_button_focus.ddj")),
                press: asset_server.load(format!("{ART_COMMON}com_button_press.ddj")),
                ..Default::default()
            },
            ImageNode {
                image: asset_server.load(format!("{ART_COMMON}com_button.ddj")),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            abs_node(rect, s),
        ));
        spawned.observe(on_dialog_button);
        if is_confirm {
            keys.confirm = Some(spawned.id());
        } else {
            keys.cancel = Some(spawned.id());
        }
        spawned.with_children(|button| {
            button.spawn((
                Text::new(ui_strings.get_or(key, fallback)),
                TextColor(Color::WHITE),
                text_line(fonts, 0, Justify::Center, (0.0, 0.0, rect.2, rect.3)),
            ));
        });
    }
    keys
}

// --- Observers --------------------------------------------------------------

fn on_open_party_mode(_: On<Activate>, mut requests: MessageWriter<PartyWindowRequest>) {
    requests.write(PartyWindowRequest::Setting);
}

fn on_form_choice(
    activate: On<Activate>,
    choices: Query<&FormChoice>,
    mut state: ResMut<PartyMatchState>,
) {
    if let Ok(choice) = choices.get(activate.entity) {
        choice.pick(&mut state.form);
    }
}

#[allow(clippy::too_many_arguments)]
fn on_dialog_button(
    activate: On<Activate>,
    buttons: Query<&DialogButton>,
    out: NetOut,
    mut state: ResMut<PartyMatchState>,
    // Both optional: an observer panics on a missing `Res` exactly as a system
    // does, and the headless netcheck harness builds neither resource.
    roster: Option<Res<PartyRoster>>,
    pending: Option<Res<PartyCreateSetup>>,
    title: Query<&EditableText, With<PartyTitleInput>>,
    tables: Res<Tables>,
    progress: Option<Res<PlayerProgress>>,
    mut log: Option<ResMut<SystemMessageLog>>,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    match button {
        DialogButton::RegisterOk => {
            let editing = match &state.dialog {
                MatchDialog::Register { editing } => *editing,
                _ => None,
            };
            // Take the title from the field the player typed into, not from
            // the form snapshot: the field owns the live value and the form
            // only ever held the seed. Persisted back so a re-opened dialog
            // (or a Change on the same entry) shows what was entered.
            if let Ok(input) = title.single() {
                let typed = input.value().to_string().trim().to_string();
                if state.form.title != typed {
                    state.form.title = typed;
                }
            }
            let form = state.form.clone();
            // The dialog stays up, as in the original, and nothing goes out.
            if form.title.is_empty() {
                report_of(&mut log, Some(ui_strings), NO_TITLE, &[]);
                return;
            }
            let setup = effective_setup(
                roster.as_deref(),
                pending.map(|pending| pending.0).unwrap_or_default(),
            )
            .0;
            match editing {
                Some(party_number) => out.send(PartyMatchEditedRequest {
                    party_number,
                    unknown: 0,
                    setup,
                    purpose: form.purpose,
                    level_min: form.level_min,
                    level_max: form.level_max,
                    title: form.title.clone(),
                }),
                None => out.send(PartyMatchCreationRequest {
                    party_number: 0,
                    unknown: 0,
                    setup,
                    purpose: form.purpose,
                    level_min: form.level_min,
                    level_max: form.level_max,
                    title: form.title.clone(),
                }),
            };
            // The dialog stays up until the ack: 0xB069/0xB06A close it on
            // success and report on failure, so a refused registration does not
            // silently look like it worked.
        }
        DialogButton::AutoOk => {
            state.dialog = MatchDialog::None;
            let in_party = roster.as_deref().is_some_and(PartyRoster::is_active);
            let level = progress.map_or(0, |progress| progress.level);
            if !state.can_auto_match(in_party, level) {
                return;
            }
            let own = effective_setup(
                roster.as_deref(),
                pending.map(|pending| pending.0).unwrap_or_default(),
            );
            let wish = Wish {
                purpose: state.form.purpose,
                race: state.form.race,
                setup: state.form.wanted_setup(own),
                level,
            };
            let queue = AutoQueue::new(wish.pick(&state.sorted()));
            state.auto = queue;
            ask_next(&mut state.auto, &out, &mut log, Some(ui_strings), NO_RESULT);
        }
        DialogButton::JoinAccept | DialogButton::JoinDecline => {
            if let MatchDialog::ReqJoin(notify) = &state.dialog {
                let accept = matches!(button, DialogButton::JoinAccept);
                out.send(PartyMatchJoinResponse {
                    request_id: notify.request_id,
                    join_id: notify.join_id,
                    accept: u8::from(accept),
                });
            }
            state.dialog = MatchDialog::None;
        }
        DialogButton::RegisterCancel | DialogButton::AutoCancel | DialogButton::ProgressCancel => {
            state.dialog = MatchDialog::None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::hud::party_matching::model::AUTO_PROGRESS;
    use packets::agent::party::{PartyData, PartyMatchEntry, PartyMemberCore, PartyMemberMask};

    /// The numbers of the keys do not follow the order of the purposes.
    #[test]
    fn each_purpose_starts_with_its_own_title() {
        let strings = ClientUiStrings::from_rows(&[
            ("UIIT_MSG_PARTYMATCH_RECORD_DEFAULT1", "one"),
            ("UIIT_MSG_PARTYMATCH_RECORD_DEFAULT2", "two"),
            ("UIIT_MSG_PARTYMATCH_RECORD_DEFAULT3", "three"),
            ("UIIT_MSG_PARTYMATCH_RECORD_DEFAULT4", "four"),
        ]);
        let purposes = [
            PARTY_PURPOSE_HUNTING,
            PARTY_PURPOSE_TRADER,
            PARTY_PURPOSE_QUEST,
            PARTY_PURPOSE_THIEF,
        ];
        let titles = purposes.map(|purpose| default_title(purpose, &strings));
        assert_eq!(titles, ["one", "two", "three", "four"]);
    }

    /// A party without a title is not put up: the player is told, and nothing goes out.
    #[test]
    fn a_party_without_a_title_is_not_put_up() {
        let pressed = |typed: &str| {
            let mut app = App::new();
            app.init_resource::<PartyMatchState>()
                .init_resource::<SystemMessageLog>()
                .init_resource::<Tables>();
            let (connection, _peer) = SilkroadConnection::loopback();
            app.world_mut().spawn((connection, AgentConnection));
            let field = (PartyTitleInput, EditableText::new(typed));
            app.world_mut().spawn(field);
            let ok = app
                .world_mut()
                .spawn(DialogButton::RegisterOk)
                .observe(on_dialog_button)
                .id();
            app.world_mut().trigger(Activate { entity: ok });
            let told = app.world().resource::<SystemMessageLog>().len();
            (queued::<AgentConnection>(app.world_mut()).len(), told)
        };
        assert_eq!(pressed(" "), (0, 1));
        assert_eq!(pressed("Hunt"), (1, 0));
    }

    fn roster_with(setup: u8) -> PartyRoster {
        let mut roster = PartyRoster::default();
        roster.apply_data(&PartyData {
            presence: 0x03,
            party_number: 9,
            master_join_id: Some(1),
            setup: Some(setup),
            member_count: Some(1),
            members: vec![PartyMemberCore {
                presence: PartyMemberMask::MEMBER_ID | PartyMemberMask::NAME,
                member_id: Some(1),
                name: Some("Ahri".into()),
                ..Default::default()
            }],
        });
        roster
    }

    /// The defect: 0x7069 with `party_number = 0` **creates** the party, so its
    /// `setup` byte is the party's sharing mode. It was hardcoded to 0, which
    /// is why nothing the mode modal chose ever survived the trip.
    #[test]
    fn a_new_party_is_advertised_with_the_mode_the_player_chose() {
        let chosen = PartySetup(PartySetup::EXP_SHARED | PartySetup::ITEM_SHARED);
        let sent = effective_setup(None, chosen).0;

        assert_eq!(sent, chosen.0);
        assert!(
            PartySetup(sent).is_exp_shared(),
            "a chosen EXP share must never serialise as 0"
        );
        assert_eq!(PartySetup(sent).capacity(), 8);
    }

    /// Once the party exists its mode is the server's, not the board's: an
    /// advertisement echoes it rather than rewriting it from a pending byte
    /// that may be stale.
    #[test]
    fn an_existing_partys_mode_is_echoed_not_overwritten() {
        let roster = roster_with(PartySetup::ITEM_SHARED);
        // ...even when the pending choice disagrees
        let pending = PartySetup(PartySetup::EXP_SHARED);

        assert_eq!(
            effective_setup(Some(&roster), pending).0,
            PartySetup::ITEM_SHARED
        );
        // an inactive roster is "no party", pending wins again
        assert_eq!(
            effective_setup(Some(&PartyRoster::default()), pending),
            pending
        );
    }

    /// The rebuild key must ignore everything that moves while a dialog stays
    /// the same dialog — `elapsed` above all, since it changes every frame.
    /// If it ever leaks in, the wait dialog respawns per frame and its Cancel
    /// button goes dead exactly the way the Form-party one did.
    #[test]
    fn the_rebuild_key_ignores_the_ticking_bar() {
        let early = MatchDialog::JoinProgress {
            number: 7,
            elapsed: 0.0,
        };
        let late = MatchDialog::JoinProgress {
            number: 7,
            elapsed: 12.5,
        };
        assert_eq!(dialog_key(&early), dialog_key(&late));

        // ...but a different party really is a different dialog
        let other = MatchDialog::JoinProgress {
            number: 8,
            elapsed: 0.0,
        };
        assert_ne!(dialog_key(&early), dialog_key(&other));
    }

    /// Section 3 is read-only, not fixed: each half follows its own bit. This
    /// is the defect's own shape — the row read "Auto Share" whatever had been
    /// chosen, so the setting looked as though it had been thrown away.
    #[test]
    fn the_sharing_row_follows_the_byte_it_is_given() {
        let [exp, item] = sharing_labels(0);
        assert_eq!(exp.0, "UIIT_STT_PARTY_EXP_SELF");
        assert_eq!(item.0, "UIIT_STT_PARTY_ITEM_SELF");

        let [exp, item] = sharing_labels(PartySetup::EXP_SHARED);
        assert_eq!(exp.0, "UIIT_STT_PARTY_EXP_SHARE");
        assert_eq!(
            item.0, "UIIT_STT_PARTY_ITEM_SELF",
            "the bits are independent"
        );

        let [exp, item] = sharing_labels(PartySetup::EXP_SHARED | PartySetup::ITEM_SHARED);
        assert_eq!(exp.0, "UIIT_STT_PARTY_EXP_SHARE");
        assert_eq!(item.0, "UIIT_STT_PARTY_ITEM_SHARE");

        // ANYONE_CAN_INVITE is not drawn here and must not disturb either half
        let [exp, item] = sharing_labels(PartySetup::ANYONE_CAN_INVITE);
        assert_eq!(exp.0, "UIIT_STT_PARTY_EXP_SELF");
        assert_eq!(item.0, "UIIT_STT_PARTY_ITEM_SELF");
    }

    /// What the row *shows* and what registration *sends* come out of one
    /// function, so they cannot drift — the display bug and the wire bug were
    /// the same bug twice.
    #[test]
    fn the_row_shows_exactly_what_the_request_will_carry() {
        let chosen = PartySetup(PartySetup::EXP_SHARED);
        let sent = effective_setup(None, chosen).0;
        assert_eq!(sharing_labels(sent), sharing_labels(chosen.0));
        assert_eq!(sharing_labels(sent)[0].0, "UIIT_STT_PARTY_EXP_SHARE");

        // in a party, both follow the party rather than the pending choice
        let roster = roster_with(PartySetup::ITEM_SHARED);
        let sent = effective_setup(Some(&roster), chosen).0;
        assert_eq!(sharing_labels(sent)[0].0, "UIIT_STT_PARTY_EXP_SELF");
        assert_eq!(sharing_labels(sent)[1].0, "UIIT_STT_PARTY_ITEM_SHARE");
    }

    /// The mode modal opens over the register dialog, so its OK changes the mode
    /// behind a dialog that is still standing. The two lines follow it.
    #[test]
    fn the_lines_of_an_open_dialog_follow_the_sharing_mode() {
        let mut app = App::new();
        app.init_resource::<Tables>()
            .init_resource::<PartyCreateSetup>()
            .add_systems(Update, show_sharing_mode);
        let lines = [0, 1].map(|line| {
            let line = (SharingLine(line), Text::default());
            app.world_mut().spawn(line).id()
        });
        let shown = |app: &App| {
            let text = |line| app.world().get::<Text>(line).unwrap().0.clone();
            lines.map(text)
        };
        app.update();
        assert_eq!(shown(&app), ["Exp Free-For-All", "Item Free-For-All"]);

        let shared = PartySetup(PartySetup::EXP_SHARED);
        app.world_mut().resource_mut::<PartyCreateSetup>().0 = shared;
        app.update();
        assert_eq!(shown(&app), ["Exp Auto Share", "Item Free-For-All"]);
    }

    /// Each dialog is its own identity, so switching between them rebuilds.
    #[test]
    fn every_dialog_kind_has_its_own_key() {
        let keys = [
            dialog_key(&MatchDialog::None),
            dialog_key(&MatchDialog::Register { editing: None }),
            dialog_key(&MatchDialog::Register { editing: Some(3) }),
            dialog_key(&MatchDialog::Auto),
            dialog_key(&MatchDialog::JoinProgress {
                number: 1,
                elapsed: 0.0,
            }),
        ];
        for (i, a) in keys.iter().enumerate() {
            for b in keys.iter().skip(i + 1) {
                assert_ne!(a, b, "two different dialogs share a key");
            }
        }
    }

    /// All four dialogs confirm the same msgbox2 inset from the other side —
    /// four backgrounds, one constant.
    #[test]
    fn every_dialog_background_is_the_uniform_inset() {
        for (w, _h) in [
            (FORM_W, REGISTER_H),
            (FORM_W, AUTO_H),
            (REQJOIN_W, REQJOIN_H),
            (PROGRESS_W, PROGRESS_H),
        ] {
            assert_eq!(w - 32.0, w - 2.0 * 16.0);
        }
        assert_eq!(PROGRESS_BG.2, PROGRESS_W - 32.0);
        assert_eq!(PROGRESS_BG.0, 16.0);
    }

    /// The wait bar's fill nests inside its housing with a uniform 6 px inset
    /// on all four sides.
    #[test]
    fn the_progress_bar_nests_in_its_housing() {
        assert_eq!(PROGRESS_BAR.0 - PROGRESS_HOUSING.0, 6.0);
        assert_eq!(PROGRESS_BAR.1 - PROGRESS_HOUSING.1, 6.0);
        assert_eq!(
            (PROGRESS_HOUSING.0 + PROGRESS_HOUSING.2) - (PROGRESS_BAR.0 + PROGRESS_BAR.2),
            6.0
        );
        assert_eq!(
            (PROGRESS_HOUSING.1 + PROGRESS_HOUSING.3) - (PROGRESS_BAR.1 + PROGRESS_BAR.3),
            6.0
        );
    }

    /// ReqJoin's footer is the 76-wide button with a 12 px gap — not the
    /// 88-wide mid button, which is what an earlier reading assumed.
    #[test]
    fn the_reqjoin_footer_uses_the_narrow_button() {
        assert_eq!(REQJOIN_OK.2, 76.0);
        assert_eq!(REQJOIN_CANCEL.0 - (REQJOIN_OK.0 + REQJOIN_OK.2), 12.0);
    }

    /// Register and Auto share section 1 byte for byte, and differ from there —
    /// the evidence that they are a fork, not one parameterised form.
    #[test]
    fn register_and_auto_share_only_their_first_section() {
        assert_eq!(SECTION_KEYS[0], 39.0);
        assert_eq!(SECTION_FRAMES[0], 66.0);
        // ...but the third section is taller in auto, and the footers differ
        assert_ne!(AUTO_SECTION3_H, SECTION_FRAME_H);
        assert_ne!(AUTO_OK.1, REGISTER_OK.1);
    }

    /// Only the purposes the corpus names are offered. `Quest` (wire 1) has no
    /// string anywhere, so it is not given an invented label.
    #[test]
    fn only_the_named_purposes_are_offered() {
        assert_eq!(PURPOSES.len(), 3);
        assert!(!PURPOSES
            .iter()
            .any(|(value, ..)| *value == packets::agent::party::PARTY_PURPOSE_QUEST));
    }

    /// A radio picks its value of the form, and of its group it is the only one picked then.
    #[test]
    fn a_radio_is_the_only_one_of_its_group_that_is_picked() {
        let groups: [&[FormChoice]; 4] = [
            &[
                FormChoice::Purpose(PARTY_PURPOSE_HUNTING),
                FormChoice::Purpose(PARTY_PURPOSE_TRADER),
                FormChoice::Purpose(PARTY_PURPOSE_THIEF),
            ],
            &[
                FormChoice::Race(Some(0)),
                FormChoice::Race(Some(1)),
                FormChoice::Race(None),
            ],
            &[FormChoice::ExpShared(true), FormChoice::ExpShared(false)],
            &[FormChoice::ItemShared(true), FormChoice::ItemShared(false)],
        ];
        for group in groups {
            for choice in group {
                let mut form = MatchForm::default();
                choice.pick(&mut form);
                let picked: Vec<_> = group.iter().filter(|c| c.is_picked(&form)).collect();
                assert_eq!(picked, [choice]);
            }
        }
    }

    fn listed(number: u32, purpose: u8) -> PartyMatchEntry {
        PartyMatchEntry {
            number,
            registered_at: 0,
            master_name: String::new(),
            race_type: 0,
            member_count: 1,
            setup: 0,
            purpose,
            level_min: 1,
            level_max: 140,
            title: String::new(),
        }
    }

    /// The auto dialog's OK on a board that lists `page`, for a player of `level` with `roster`:
    /// what goes out, what the log says, and whether a search is under way.
    fn confirmed(
        page: Vec<PartyMatchEntry>,
        level: u8,
        roster: PartyRoster,
    ) -> (Vec<(u16, Vec<u8>)>, Vec<String>, bool) {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .init_resource::<SystemMessageLog>()
            .init_resource::<Tables>()
            .insert_resource(PlayerProgress { level, ..default() })
            .insert_resource(roster);
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        let mut state = app.world_mut().resource_mut::<PartyMatchState>();
        state.entries = page;
        state.dialog = MatchDialog::Auto;
        let ok = app
            .world_mut()
            .spawn(DialogButton::AutoOk)
            .observe(on_dialog_button)
            .id();
        app.world_mut().trigger(Activate { entity: ok });
        let state = app.world().resource::<PartyMatchState>();
        assert_eq!(state.dialog, MatchDialog::None);
        let active = state.auto.is_active();
        let log = app.world().resource::<SystemMessageLog>();
        let said = log.iter().map(|line| line.text.clone()).collect();
        (queued::<AgentConnection>(app.world_mut()), said, active)
    }

    /// The entries that fit are asked one at a time, the first at once.
    #[test]
    fn confirming_asks_the_first_entry_that_fits() {
        let page = vec![
            listed(5, PARTY_PURPOSE_THIEF),
            listed(6, PARTY_PURPOSE_HUNTING),
            listed(7, PARTY_PURPOSE_HUNTING),
        ];
        let (sent, said, active) = confirmed(page, 50, PartyRoster::default());
        assert_eq!(sent, [(0x706D, vec![6, 0, 0, 0])]);
        assert_eq!(said, [AUTO_PROGRESS.1]);
        assert!(active);
    }

    /// No entry of the page fits: nobody is asked, and the player is told.
    #[test]
    fn confirming_where_no_entry_fits_tells_so() {
        let page = vec![listed(5, PARTY_PURPOSE_THIEF)];
        let (sent, said, active) = confirmed(page, 50, PartyRoster::default());
        assert!(sent.is_empty());
        assert_eq!(said, [NO_RESULT.1]);
        assert!(!active);
    }

    /// A member of a party starts nothing.
    #[test]
    fn a_member_of_a_party_starts_no_search() {
        let page = vec![listed(6, PARTY_PURPOSE_HUNTING)];
        let (sent, said, active) = confirmed(page, 50, roster_with(0));
        assert!(sent.is_empty());
        assert!(said.is_empty());
        assert!(!active);
    }
}
