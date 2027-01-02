//! Options -> Setting pane (`OptionsTab::Game`): the gameplay/HUD toggle rows.
//!
//! Idea: vanilla's Game pane declares **no rows of its own**. `ifoption_game.txt`
//! is four blocks — two section headers (`UIIT_STT_NAMEVIEW` at `13,19`,
//! `UIIT_STT_GAMESET` at `13,162`) over two `CIFScrollManager` viewports
//! (`14,46,336,101` and `14,189,336,101`) that the original fills at runtime. The
//! row shape comes from `ifgameoptionslot.txt`: label `14,8,70,16`, a second
//! static `93,8,31,16`, and one `CIFCheckBox` `130,6,16,16` on
//! `com_checkbutton_off.ddj`. So the rows below are a table, not a layout.
//!
//! That is the **classic** tree, and it is the one we build — but say so out
//! loud, because the corpus ships a second one. `Media/res_ui/optionwnd.2dt`
//! holds a 4th-generation Options window (20 `CNIFGameOptionSlot` instances
//! under four sub-tabs `UIIT_STT_DISPLAY` / `_COMMUNITY` / `_NAMEVIEW` /
//! `_SILKMALL_ETC`), and `APPLY_UI_4TH` is uncommented in `Media/config/define.txt`
//! (line 15; the file is CP949, so grep it accordingly). Which generation v1.188
//! actually renders is still UNKNOWN.
//!
//! What tips it here is that the two files above carry **no `#ifdef` at all** —
//! unlike `ifoption.txt`, `ifoption_video.txt` and `ifvideooptionslot.txt`, which
//! do gate blocks on `APPLY_UI_4TH`. The Game tab's own resinfo is unconditional,
//! so this layout is what its data describes either way. If the generation
//! question later resolves toward the 2DT tree, this pane's row set is scoped
//! wrong by construction and the `Setting` ids with no home here (2001-2004,
//! 2009, 2016, 2017, 2025-2028) gain one.
//!
//! Each row carries its `SROptionSet` id (`docs/formats/sroptionset.md:106-133`)
//! and its textuisystem key, and writes straight into
//! `GameOptions.gameplay.toggles`, which is already id-keyed and already
//! persisted. The ids with a runtime consumer today are the four quick-state
//! bars 2021-2024 (`hud/quick_state.rs`), the five name indicators
//! (`hud/nameplates.rs:88-92`), the hiding of the grab pets 2018 (`unseen.rs`),
//! the two Community switches 2002/2003 (`hud/petition.rs::auto_refusal`) and
//! the autohide of the system messages 2008 (`hud/system_message/ui.rs`) —
//! those are `Backing::Live`; the rows that step a value of `config.yaml` are
//! `Backing::Extra`, below. The beginner's
//! mark has no id: it belongs to the own character
//! ([`crate::plugins::options_beginner_mark`]).
//!
//! 2021/2022/2023/2024 are **one** family, not four features. Their keys are
//! `UIIT_STT_QUICKSTATE_OWNER` / `_COS` / `_PARTY` / `_MONSTER` (textuisystem
//! :866-869) — the same `QUICKSTATE` widget, `GDR_QUICK_STATE*`
//! (`ginterface.txt:6,25`), gated per **entity category**. `hud/quick_state.rs`
//! is that widget and reads all four. The COS stack (`hud/cos_status.rs`,
//! `ifcosstatus.txt`) and the party window (`hud/party/`, opened by keymap 3005
//! only) are *different* resinfo trees with their own gauges, and hanging these
//! ids on them would wire an option to the wrong widget. Which widget draws a
//! category is a HUD matter and
//! not an options one; documented rather than faked here.
//!
//! The two warnings 2019/2020 are `Backing::Extra`. The original has a box for
//! each and one fixed level, 30 % [F OpenVSRO, e404152d5]; here both rows step the
//! one `hud.low_vitals_caution_percent` that the overlays of HP and MP read (off,
//! then 10 to 50 %), and `settings::extras` keeps the choice. A deviation
//! (ADR 0009): the player picks the level instead of the game, and HP and MP
//! cannot be switched apart until their readers look at the two ids.
//!
//! The warning tone (`UIIT_STT_CAUTION_SOUND`) has a label and a tooltip but no
//! id. Its row is of the same kind and switches `hud.low_vitals_caution_sound`,
//! which `audio_events::play_caution_sound` reads at every drop; the tone
//! sounds only while the level above is on.

use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::ScrollPosition;
use bevy::ui_widgets::{Activate, Button};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::scroll_bar::wheel_way;
use crate::plugins::options_beginner_mark::{on_click, MarkRow};
use crate::plugins::settings::extras::{Extra, HELPERS};
use crate::plugins::settings::options::{default_toggle, GameOptions};
use crate::plugins::settings::persistence::{sroptionset_import_path, ImportOriginalSettings};
use crate::plugins::settings::tooltip::attach_tooltip;
use crate::plugins::settings::window_positions::ResetWindowPlaces;
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// Section header positions, pane-local (`ifoption_game.txt:31,50`).
const NAME_VIEW_HEADER: (f32, f32) = (13.0, 19.0);
const GAME_SET_HEADER: (f32, f32) = (13.0, 162.0);
/// The two scroll viewports (`ifoption_game.txt:69,88`).
const NAME_VIEW_VIEWPORT: (f32, f32, f32, f32) = (14.0, 46.0, 336.0, 101.0);
const GAME_SET_VIEWPORT: (f32, f32, f32, f32) = (14.0, 189.0, 336.0, 101.0);

/// Row metrics from the `ifgameoptionslot.txt` prototype.
const ROW_H: f32 = 24.0;
const ROW_LABEL: (f32, f32, f32, f32) = (14.0, 8.0, 70.0, 16.0);
const ROW_MARK: (f32, f32, f32, f32) = (93.0, 8.0, 31.0, 16.0);
const ROW_CHECKBOX: (f32, f32, f32, f32) = (130.0, 6.0, 16.0, 16.0);

/// Both texts take their size from the tree. The two section headers
/// `GDR_GAME_OPTION_TAB_1`/`_2` (`ifoption_game.txt:31,12`) and the slot
/// prototype's two statics `GDR_GAME_OPTION_SLOT_STA1`/`_STA2`
/// (`ifgameoptionslot.txt:50,31`) all carry `FontIndex=0`, which is 12 px on the
/// ladder ([`font_index_px`]) — and the prototype's own `70x16` and `31x16`
/// rects hold that line with room to spare. The header was already 12 px; the
/// rows' 11 px was in neither file.
const TEXT_FONT_INDEX: usize = 0;

/// What `CIFScrollManager` ships with, and it is not a bare clip: the class's
/// own prototype `ifscrollmanager.txt` is a single `GDR_VSCROLL:CIFVerticalScroll`
/// **16 px wide** (rect `312,15,16,153`), and that class's parts are
/// `ifverticalscroll.txt` — a 16x16 thumb on `com_scroll_button.ddj` plus
/// `chat_arrow_up.ddj` / `chat_arrow_down.ddj`, with **no track art** (the
/// manager's own 9-slice shows through).
/// So the original's Setting list is reachable by dragging a visible bar, not
/// only by a wheel. Same three assets and the same "no track" rule as
/// `hud/chat/ui.rs:78-82`, which is the tree's transcription of that file and
/// the pattern this pane docks onto.
const SCROLLBAR_W: f32 = 16.0;
const SCROLL_ARROW: f32 = 16.0;
const SCROLL_THUMB_ART: &str = "media://interface/ifcommon/com_scroll_button.ddj";
const SCROLL_UP_ART: &str = "media://interface/chattingwnd/chat_arrow_up.ddj";
const SCROLL_DOWN_ART: &str = "media://interface/chattingwnd/chat_arrow_down.ddj";
/// One wheel notch and one arrow click move exactly one row. `ROW_H` is the
/// list's only natural unit, and a row-quantised step is what keeps a 4.2-row
/// viewport from ending on a half-drawn label.
const WHEEL_STEP: f32 = ROW_H;

/// The prototype's own right edge (checkbox `130 + 16`) versus the width the
/// manager it is instantiated into actually offers (`336` minus the 16 px
/// `CIFVerticalScroll`): the slot art was authored 174 px narrower than its
/// host, and vanilla's Korean labels fit the 70 px label column where the
/// English ones do not (`Party Member Status` is 105 px wide at 11 px
/// FiraSans-Bold, `Exchange Request` 91, `Monster Condition` 90; the pane now
/// draws the tree's own 12 px, see [`WIDEST_LABEL_PX`]).
///
/// Stated deviation (ADR 0009): the label keeps its authored origin `14,8` and
/// its authored **single** line — the slot's static is 16 px high and vanilla's
/// wrapping class is `CIFPML`, which this prototype does not use — and the two
/// right-hand columns are anchored to the host's usable right edge instead of
/// to the prototype's left origin, keeping every authored gap (state column 31
/// wide, 6 px to the checkbox, checkbox 16). Without it the label wraps to two
/// lines inside a 24 px row and overprints the row below it.
const ROW_RIGHT_SHIFT: f32 =
    (GAME_SET_VIEWPORT.2 - SCROLLBAR_W) - (ROW_CHECKBOX.0 + ROW_CHECKBOX.2);

/// The three columns as this pane draws them: authored y, authored heights,
/// authored 9 px gap between label and state column ([`ROW_LABEL`] ends at 84,
/// [`ROW_MARK`] starts at 93), with the label taking every pixel the shift
/// frees. The authored constants above stay untouched because they are the
/// citation; these are the drawing.
const ROW_LABEL_W: f32 = (ROW_MARK.0 + ROW_RIGHT_SHIFT) - 9.0 - ROW_LABEL.0;
const ROW_LABEL_DRAWN: (f32, f32, f32, f32) = (ROW_LABEL.0, ROW_LABEL.1, ROW_LABEL_W, ROW_LABEL.3);
const ROW_MARK_DRAWN: (f32, f32, f32, f32) = (
    ROW_MARK.0 + ROW_RIGHT_SHIFT,
    ROW_MARK.1,
    ROW_MARK.2,
    ROW_MARK.3,
);
const ROW_CHECKBOX_DRAWN: (f32, f32, f32, f32) = (
    ROW_CHECKBOX.0 + ROW_RIGHT_SHIFT,
    ROW_CHECKBOX.1,
    ROW_CHECKBOX.2,
    ROW_CHECKBOX.3,
);
/// The widest label this pane can draw, in the pane's own font
/// (`FiraSans-Bold.ttf`). Measured at 11 px: `Party Member Status` = 105 px,
/// `Exchange Request` = 91, `Monster Condition` = 90, `Beginner's Mark` = 80.
/// The pane draws at the tree's size instead — `font_index_px(TEXT_FONT_INDEX)`
/// is 12 px — so the bound is that 105 px scaled by 12/11. The authored 70 px
/// column breaks six of the fifteen labels onto a second line;
/// [`ROW_LABEL_W`] must stay above this or the labels overlap.
#[cfg(test)]
const WIDEST_LABEL_PX: f32 = 115.0;

pub(super) const CHECKBOX_OFF: &str = "media://interface/ifcommon/com_checkbutton_off.ddj";
pub(super) const CHECKBOX_ON: &str = "media://interface/ifcommon/com_checkbutton_on.ddj";
pub(super) const CHECKBOX_DISABLED: &str =
    "media://interface/ifcommon/com_checkbutton_on_disable.ddj";

/// `FontColor="255,255,255,255"` on the slot prototype (`ifgameoptionslot.txt:11`).
pub(super) const LABEL_COLOR: Color = Color::srgb_u8(255, 255, 255);
/// The two section headers are gold, not white: `FontColor="255,239,218,164"`
/// (AARRGGBB) on both `CIFStatic`s in `ifoption_game.txt`. They also carry
/// `DDJ="interface\option\opt_video_quality_tab.ddj"` with `ClientRect="28,12,0,0"`,
/// i.e. vanilla draws each header on a tab graphic — not transcribed here yet.
const HEADER_COLOR: Color = Color::srgb_u8(239, 218, 164);
/// openroad-only: rows whose toggle nothing reads yet are dimmed and inert, so
/// they read as present-but-unimplemented instead of as silent no-ops.
pub(super) const LABEL_INERT: Color = Color::srgb_u8(128, 128, 128);

/// The row prototype's **second** static column, `GDR_GAME_OPTION_SLOT_STA2`
/// (`ifgameoptionslot.txt:25`, `CIFStatic` id 2, rect `93,8,31,16`) — the one
/// between the label and the checkbox. The prototype declares **no `Text=`** on
/// it, so vanilla fills it at runtime and the *content* is unknown.
///
/// openroad's decision (ADR 0009: a stated deviation is legitimate, an
/// unsourced number is not): the column shows the row's **state text**, `On` /
/// `Off`, taken from the two keys the original itself ships for exactly that
/// purpose — `UIIT_STT_ON` / `UIIT_STT_OFF` (textuisystem :959/:960, the
/// same `UIIT_STT_OFF` the item mall's toggle button uses). Reasons, in order:
/// 31 px at font 12 fits a two- or three-letter word and little else; the state
/// is the only datum
/// that varies per row and is not already in the label; and a checkbox glyph
/// alone is the weakest possible state indicator for a colour-blind or
/// low-vision player, so a redundant textual state is an accessibility gain
/// even if vanilla turns out to have left the column empty.
///
/// If the column turns out to be empty in the original, or to show something
/// else, the two constants and [`spawn_state_column`] are the whole change.
const STATE_ON_KEY: &str = "UIIT_STT_ON";
const STATE_OFF_KEY: &str = "UIIT_STT_OFF";
const STATE_ON_FALLBACK: &str = "On";
const STATE_OFF_FALLBACK: &str = "Off";
/// What an *inert* row (no consumer yet) puts in that column instead: a dash,
/// so "present but not wired" stays visible rather than implied.
pub(super) const STATE_INERT_MARK: &str = "-";

/// The original's hover help for this pane: `UIIT_STT_GAMESET_TTDESC_01..05`
/// (textuisystem :985-989). **Five strings for seven rows**, and not in row
/// order — the mapping below is by what each English string names, which is the
/// only thing that ties a tooltip to a row here:
///
/// | key | string names | row |
/// |---|---|---|
/// | `_01` | "status of COS such as Pet, Vehicles" | 2022 |
/// | `_02` | "party member status while in a party" | 2023 |
/// | `_03` | "warning when the HP drops" | 2019 |
/// | `_04` | "warning when the MP drops" | 2020 |
/// | `_05` | "Warning tone is sounded" | Warning Sound (no id) |
///
/// So **Self Condition (2021) and Monster Condition (2024) have no tooltip in
/// the original's data** — that is the answer to the open count in the
/// `GAME_SET_ROWS` comment above, and the reason this table has five rows.
///
/// The `Indicate Name Settings` section is deliberately left without help:
/// `UIIT_STT_GAME_NAMEVIEW_TTDESC_01..06` (:1027-1032) exists, but its order
/// disagrees with the id order this pane renders (see the `NAME_VIEW_ROWS`
/// comment), so every assignment would be a guess.
const ROW_TOOLTIPS: [(&str, &str, &str); 5] = [
    (
        "UIIT_STT_QUICKSTATE_COS",
        "UIIT_STT_GAMESET_TTDESC_01",
        "Shows how your pets and mounts are doing.",
    ),
    (
        "UIIT_STT_QUICKSTATE_PARTY",
        "UIIT_STT_GAMESET_TTDESC_02",
        "Shows how your party members are doing.",
    ),
    (
        "UIIT_STT_CAUTION_HP",
        "UIIT_STT_GAMESET_TTDESC_03",
        "Warns you on screen when your HP is low.",
    ),
    (
        "UIIT_STT_CAUTION_MP",
        "UIIT_STT_GAMESET_TTDESC_04",
        "Warns you on screen when your MP is low.",
    ),
    (
        "UIIT_STT_CAUTION_SOUND",
        "UIIT_STT_GAMESET_TTDESC_05",
        "Warns you with a sound when your HP or MP is low.",
    ),
];

/// The `Community` rows' help, from a **different** block: the two switches are
/// named outright by `UIIT_STT_GAME_OPTION_TTDESC_06` and `_07` (textuisystem
/// :1038/:1039), so the mapping is the string's own wording, not an order
/// guess. (`_08` names the personal-message switch 2004, which this pane does
/// not render — see [`COMMUNITY_ROWS`].)
const COMMUNITY_TOOLTIPS: [(&str, &str, &str); 2] = [
    (
        "UIIT_STT_INVITE_PARTY_SIGN",
        "UIIT_STT_GAME_OPTION_TTDESC_06",
        "Lets others invite you to a party. Without the tick no invitation reaches you.",
    ),
    (
        "UIIT_STT_REQUEST_EXCHANGE_SIGN",
        "UIIT_STT_GAME_OPTION_TTDESC_07",
        "Lets others ask you for a trade. Without the tick no request reaches you.",
    ),
];

/// The resolved help text for a row's label key, or `None` when the original
/// ships none for it (see [`ROW_TOOLTIPS`], [`COMMUNITY_TOOLTIPS`]).
fn row_tooltip(ui_strings: &ClientUiStrings, label_key: &str) -> Option<String> {
    ROW_TOOLTIPS
        .iter()
        .chain(COMMUNITY_TOOLTIPS.iter())
        .find(|(row_key, _, _)| *row_key == label_key)
        .map(|(_, key, english)| ui_strings.get_or(key, english).to_string())
}

/// Whether flipping a row changes anything in this build.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Backing {
    /// A system reads this id today.
    Live,
    /// Steps a value of `config.yaml` for the player ([`Extra`]): the row says
    /// what is in effect, and the box is on while that is above 0.
    Extra(Extra),
    /// No option but the beginner's mark of the own character, see [`MarkRow`].
    Mark,
}

/// One checkbox row.
struct ToggleRow {
    /// `SROptionSet` id, or `None` for a vanilla row whose id we have not
    /// identified.
    id: Option<u16>,
    key: &'static str,
    english: &'static str,
    backing: Backing,
}

/// `Indicate Name Settings`. Ordered by ascending id, which matches the label
/// block's own order (`UIIT_STT_*_SIGN`, textuisystem :854-859). The tooltip
/// block `UIIT_STT_GAME_NAMEVIEW_TTDESC_01..06` lists a *different* order, so
/// the on-screen row order stays UNKNOWN; ids win because they are verifiable.
const NAME_VIEW_ROWS: [ToggleRow; 6] = [
    ToggleRow {
        id: Some(2010),
        key: "UIIT_STT_ONESELF_SIGN",
        english: "Own Name",
        backing: Backing::Live,
    },
    ToggleRow {
        id: Some(2011),
        key: "UIIT_STT_OTHER_CHAR_SIGN",
        english: "Other Name",
        backing: Backing::Live,
    },
    ToggleRow {
        id: Some(2012),
        key: "UIIT_STT_MONSTER_SIGN",
        english: "Monster Name",
        backing: Backing::Live,
    },
    ToggleRow {
        id: Some(2013),
        key: "UIIT_STT_NPC_SIGN",
        english: "NPC Name",
        backing: Backing::Live,
    },
    ToggleRow {
        id: Some(2014),
        key: "UIIT_STT_GUILDVIEW_SIGN",
        english: "Guild Name",
        backing: Backing::Live,
    },
    ToggleRow {
        id: None,
        key: "UIIT_STT_FIRSTSTEP_MARK_SIGN",
        english: "Beginner\u{2019}s Mark",
        backing: Backing::Mark,
    },
];

/// `Game Settings`. The seven labels the vanilla block offers (textuisystem
/// :866-872); five of them have tooltips (`UIIT_STT_GAMESET_TTDESC_01..05`) and
/// two do not, which is why the tooltip count is not the row count.
const GAME_SET_ROWS: [ToggleRow; 9] = [
    ToggleRow {
        id: Some(2021),
        key: "UIIT_STT_QUICKSTATE_OWNER",
        english: "Self Condition",
        backing: Backing::Live,
    },
    ToggleRow {
        id: Some(2022),
        key: "UIIT_STT_QUICKSTATE_COS",
        english: "COS Condition",
        backing: Backing::Live,
    },
    ToggleRow {
        id: Some(2023),
        key: "UIIT_STT_QUICKSTATE_PARTY",
        english: "Party Member Status",
        backing: Backing::Live,
    },
    ToggleRow {
        id: Some(2024),
        key: "UIIT_STT_QUICKSTATE_MONSTER",
        english: "Monster Condition",
        backing: Backing::Live,
    },
    // Not of the label block either: the original's code puts it right before the
    // warnings [F OpenVSRO, e404152d5: CIFOption_Game::OnCreate].
    ToggleRow {
        id: Some(2018),
        key: "UIIT_STT_BLIND_SILK_COS",
        english: "Hide Ability Pets",
        backing: Backing::Live,
    },
    // Two rows of the original, one value here: the overlays of both read
    // `hud.low_vitals_caution_percent`, so either row steps it.
    ToggleRow {
        id: Some(2019),
        key: "UIIT_STT_CAUTION_HP",
        english: "HP Warning",
        backing: Backing::Extra(Extra::CautionPercent),
    },
    ToggleRow {
        id: Some(2020),
        key: "UIIT_STT_CAUTION_MP",
        english: "MP Warning",
        backing: Backing::Extra(Extra::CautionPercent),
    },
    // The warning *tone* has a label and a tooltip but no id in the documented
    // 2001..=2028 range, so it switches a value of `config.yaml` too.
    ToggleRow {
        id: None,
        key: "UIIT_STT_CAUTION_SOUND",
        english: "Warning Sound",
        backing: Backing::Extra(Extra::CautionSound),
    },
    // Not of the label block: the original's code adds it to the pane
    // [F OpenVSRO, e404152d5].
    ToggleRow {
        id: Some(2008),
        key: "UIIT_MSG_SYSTEM_WND_HIDEMSG",
        english: "System UI Autohide",
        backing: Backing::Live,
    },
];

/// The `Community` group (`docs/formats/sroptionset.md:110-113`): the two
/// two "refuse" switches of the Community group.
///
/// Both ids have a real consumer in the original: its 0x3080 petition handler
/// checks 2002 for petition types 2 and 3 and 2003 for type 1, and with the
/// box unchecked opens **no dialog** — it sends a C->S `0x3080` decline right
/// away. So the answer to "does the original hide the request or refuse it?"
/// is **refuse it, immediately**; the asker is never left waiting. Both checks
/// sit directly behind the type dispatch, ahead of every state test, so the
/// switch applies unconditionally (also mid-exchange). The reader is
/// `hud/petition.rs::auto_refusal`.
///
/// **2004 `PersonalMsgCheckbox` is deliberately not a row here.** Its slot is
/// dead *in the original*: the Setting group's writer and reader skip it, and
/// nothing reads it. `UIIT_STT_GET_WHISPER_SIGN` and
/// `UIIT_STT_GAME_OPTION_TTDESC_08` survive as strings for a row v1.188 does
/// not render. Adding it would invent a feature, not clone one.
const COMMUNITY_ROWS: [ToggleRow; 2] = [
    ToggleRow {
        id: Some(2002),
        key: "UIIT_STT_INVITE_PARTY_SIGN",
        english: "Party Invitation",
        backing: Backing::Live,
    },
    ToggleRow {
        id: Some(2003),
        key: "UIIT_STT_REQUEST_EXCHANGE_SIGN",
        english: "Exchange Request",
        backing: Backing::Live,
    },
];

/// The helpers of ours ([`HELPERS`]), each with a row of its own at the end of the lower list,
/// under a header in the list: `ifoption_game.txt` has no room for a third box.
fn helper_rows() -> impl Iterator<Item = ToggleRow> {
    HELPERS
        .iter()
        .zip(Extra::helpers())
        .map(|(helper, extra)| ToggleRow {
            id: None,
            key: extra.key(),
            english: helper.name,
            backing: Backing::Extra(extra),
        })
}

/// How many rows high the lower list is, the header of the helpers among them.
fn lower_row_count() -> usize {
    GAME_SET_ROWS.len() + COMMUNITY_ROWS.len() + 1 + HELPERS.len()
}

/// The pane-local rect of a control of ours beside a section header. openroad-only, so
/// there is no `ifoption_game.txt` line to cite: it fills the empty band to the right of the
/// header and above the viewport, which no other control claims.
fn beside(header: (f32, f32)) -> (f32, f32, f32, f32) {
    (206.0, header.1 - 2.0, 144.0, 16.0)
}

/// A checkbox bound to an `SROptionSet` id.
#[derive(Component, Clone, Copy)]
pub(crate) struct GameToggle {
    id: u16,
    live: bool,
}

/// A row's checkbox state. A missing entry (hand-edited `user_settings.yaml`,
/// or a partial `SROptionSet.dat` import) falls back to the *shipped* value of
/// that id rather than to a blanket "on" — the original ships 2018-2024, 2026
/// and 2028 off (`settings::options::SHIPPED_TOGGLES`).
pub(crate) fn toggle_on(options: &GameOptions, id: u16) -> bool {
    options
        .gameplay
        .toggles
        .get(&id)
        .copied()
        .unwrap_or_else(|| default_toggle(id))
}

/// The three checkbox states, resolved once so the row spawner needs no
/// `AssetServer` inside the child-spawner closures.
struct CheckboxArt {
    off: Handle<Image>,
    on: Handle<Image>,
    disabled: Handle<Image>,
}

/// Build the Setting pane's two sections into an already-positioned pane node.
pub(crate) fn spawn_game_pane(
    pane: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    font: &Handle<Font>,
    ui_strings: &ClientUiStrings,
    options: &GameOptions,
) {
    let art = CheckboxArt {
        off: asset_server.load(CHECKBOX_OFF),
        on: asset_server.load(CHECKBOX_ON),
        disabled: asset_server.load(CHECKBOX_DISABLED),
    };

    // The `Community` rows share the `Game Settings` viewport. Stated
    // deviation (ADR 0009): vanilla files them under a `Community` group that
    // only the 4th-generation window has a surface for, and the classic
    // `ifoption_game.txt` declares exactly two headers and two viewports — a
    // third section here would mean inventing a rect and a header position.
    // The second viewport is a `CIFScrollManager` the original fills at
    // runtime and our stack already overflows it, so appending two rows is
    // inside what the data describes; making them unreachable is not.
    let helpers: Vec<ToggleRow> = helper_rows().collect();
    for (section, (header, pos, viewport, rows, row_count)) in [
        (
            "UIIT_STT_NAMEVIEW",
            NAME_VIEW_HEADER,
            NAME_VIEW_VIEWPORT,
            NAME_VIEW_ROWS.iter().collect::<Vec<&ToggleRow>>(),
            NAME_VIEW_ROWS.len(),
        ),
        (
            "UIIT_STT_GAMESET",
            GAME_SET_HEADER,
            GAME_SET_VIEWPORT,
            GAME_SET_ROWS
                .iter()
                .chain(COMMUNITY_ROWS.iter())
                .collect::<Vec<&ToggleRow>>(),
            lower_row_count(),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let section = section as u8;
        pane.spawn((
            Text::new(
                ui_strings
                    .get_or(header, header_fallback(header))
                    .to_string(),
            ),
            TextFont {
                font: font.clone().into(),
                font_size: FontSize::Px(font_index_px(TEXT_FONT_INDEX)),
                ..default()
            },
            TextColor(HEADER_COLOR),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(pos.0),
                top: Val::Px(pos.1),
                ..default()
            },
            Pickable::IGNORE,
        ));

        // The vanilla control is a CIFScrollManager; the row stack is taller
        // than the viewport (10 rows of 24 in 101 px, i.e. 4.2 rows visible), so
        // it clips *and* scrolls. The rows are laid out in flow rather than
        // absolutely on purpose: bevy derives the scrollable content size from
        // the in-flow children, so an absolutely positioned row stack reports a
        // content height of zero and layout clamps every `ScrollPosition` back
        // to 0. Same top-to-bottom 24 px pitch either way.
        pane.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(viewport.0),
                top: Val::Px(viewport.1),
                width: Val::Px(viewport.2 - SCROLLBAR_W),
                height: Val::Px(viewport.3),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
            RowList {
                section,
                rows: row_count,
                viewport_h: viewport.3,
            },
            ScrollPosition(Vec2::ZERO),
            Pickable::default(),
        ))
        .with_children(|list| {
            for row in rows.iter() {
                spawn_toggle_row(list, font, ui_strings, row, options, &art);
            }
            if section == 1 {
                spawn_helpers_header(list, font);
                for row in &helpers {
                    spawn_toggle_row(list, font, ui_strings, row, options, &art);
                }
            }
        })
        .observe(
            move |mut scroll: On<PointerScroll>,
                  nodes: Query<&ComputedNode>,
                  mut lists: Query<(&RowList, &mut ScrollPosition)>,
                  mut thumbs: Query<(&ScrollThumb, &mut Node)>| {
                let Ok(list) = nodes.get(scroll.entity) else {
                    return;
                };
                let way = wheel_way(scroll.unit, scroll.y, WHEEL_STEP, list);
                scroll_section(section, way, &mut lists, &mut thumbs);
                scroll.propagate(false);
            },
        );

        spawn_scrollbar(pane, asset_server, section, viewport, row_count);
    }

    spawn_import_button(pane, font);
    spawn_reset_places_button(pane, font);
}

/// openroad-only control, stated as a deviation per ADR 0009: the original has
/// no "import" button because it *is* the client that wrote the file. We have a
/// parser for `SROptionSet.dat`, which is otherwise only reachable through an
/// environment variable read once at boot — a migration, but not something a
/// player can try and take back.
///
/// It sits in the Setting pane rather than in the footer because
/// `ifoption.txt:6,25,44,63` declares exactly four footer buttons and their
/// meanings are data; a fifth one there would overwrite the original's layout
/// with an invention. Here it costs one row of empty pane and stays reversible: the
/// click only writes the live options, so Cancel restores the baseline
/// (`settings::edit_session`).
fn spawn_import_button(pane: &mut RelatedSpawnerCommands<ChildOf>, font: &Handle<Font>) {
    spawn_pane_button(
        pane,
        font,
        "Import SROptionSet.dat",
        beside(NAME_VIEW_HEADER),
        format!(
            "openroad only: read the original client's settings from {} \
             (Cancel undoes it).",
            sroptionset_import_path().display()
        ),
    )
    // A message, not a direct write, so the import lands in the same live
    // `GameOptions` every pane edits and `settings::persistence` stays the one
    // place that knows how to read a `.dat`.
    .observe(
        |_: On<Activate>, mut requests: MessageWriter<ImportOriginalSettings>| {
            requests.write(ImportOriginalSettings { path: None });
        },
    );
}

/// openroad only (ADR-0009): the original keeps the places in a file the player would have
/// to delete. Where the windows stand is not among what Cancel takes back, so it says so.
fn spawn_reset_places_button(pane: &mut RelatedSpawnerCommands<ChildOf>, font: &Handle<Font>) {
    spawn_pane_button(
        pane,
        font,
        "Reset window places",
        beside(GAME_SET_HEADER),
        "openroad only: put every window back where it first opened (at once; Cancel does \
         not undo it).",
    )
    .observe(
        |_: On<Activate>, mut requests: MessageWriter<ResetWindowPlaces>| {
            requests.write(ResetWindowPlaces);
        },
    );
}

/// A button of ours in the pane. The original has none here and so no textuisystem key:
/// label and help are openroad's own.
fn spawn_pane_button<'a>(
    pane: &'a mut RelatedSpawnerCommands<ChildOf>,
    font: &Handle<Font>,
    label: &'static str,
    rect: (f32, f32, f32, f32),
    help: impl Into<String>,
) -> EntityCommands<'a> {
    let mut entity = pane.spawn((
        Name::from(format!("Options Setting Button {label}")),
        Button,
        Hovered::default(),
        Text::new(label),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(font_index_px(TEXT_FONT_INDEX)),
            ..default()
        },
        // Not `LABEL_INERT`: in this pane that grey means
        // "rendered but nothing reads it" (see the constant), and this button
        // works.
        TextColor(LABEL_COLOR),
        abs(rect),
        Pickable::default(),
    ));
    attach_tooltip(&mut entity, help);
    entity
}

fn header_fallback(key: &str) -> &'static str {
    if key == "UIIT_STT_NAMEVIEW" {
        "Indicate Name Settings"
    } else {
        "Game Settings"
    }
}

/// One of the pane's two `CIFScrollManager` lists, carrying what its scroll
/// maths needs: which section it is (0 = Indicate Name, 1 = Game Settings), how
/// many rows it holds, and the authored viewport height. Kept on the node
/// instead of read from `ComputedNode` so the arrow and thumb observers work on
/// the same numbers the tests do.
#[derive(Component, Clone, Copy)]
struct RowList {
    section: u8,
    rows: usize,
    viewport_h: f32,
}

/// The `ifverticalscroll.txt` thumb of one section's bar.
#[derive(Component, Clone, Copy)]
struct ScrollThumb {
    section: u8,
}

/// How far a section can scroll: the row stack minus what the viewport shows.
fn max_scroll(rows: usize, viewport_h: f32) -> f32 {
    (rows as f32 * ROW_H - viewport_h).max(0.0)
}

fn clamp_scroll(offset: f32, rows: usize, viewport_h: f32) -> f32 {
    offset.clamp(0.0, max_scroll(rows, viewport_h))
}

/// Is row `index` **fully** inside the viewport at scroll `offset`? Fully, not
/// partly: a row whose checkbox is half cut off is not a reachable control.
/// Test-only — bevy does the clamping at runtime, but this pane's reachability
/// claim is arithmetic over `ROW_H` and the authored viewport, so it is
/// checkable without a layout pass.
#[cfg(test)]
fn row_is_visible(index: usize, offset: f32, viewport_h: f32) -> bool {
    let top = index as f32 * ROW_H;
    top >= offset - f32::EPSILON && top + ROW_H <= offset + viewport_h + f32::EPSILON
}

/// The smallest scroll offset that brings row `index` fully into view — the
/// answer to "can a player get to this row at all", in one number. Test-only,
/// same reason as [`row_is_visible`].
#[cfg(test)]
fn offset_revealing_row(index: usize, rows: usize, viewport_h: f32) -> f32 {
    let bottom = (index + 1) as f32 * ROW_H;
    clamp_scroll(bottom - viewport_h, rows, viewport_h)
}

/// Thumb height and top, pane-local to the bar column: the track is the
/// viewport minus the two 16 px arrows, the thumb covers the visible fraction
/// of the content (never smaller than one arrow, so it stays grabbable), and it
/// sits at the same fraction of the track as the list is through its scroll.
fn thumb_geometry(rows: usize, viewport_h: f32, offset: f32) -> (f32, f32) {
    let content = (rows as f32 * ROW_H).max(viewport_h);
    let track = (viewport_h - 2.0 * SCROLL_ARROW).max(SCROLL_ARROW);
    let height = (track * viewport_h / content).clamp(SCROLL_ARROW, track);
    let max = max_scroll(rows, viewport_h);
    let fraction = if max > 0.0 {
        (offset / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (height, SCROLL_ARROW + fraction * (track - height))
}

/// Move one section's list and keep its thumb in step. Both inputs (wheel,
/// arrow) and the drag path go through here, so there is one clamp.
fn scroll_section(
    section: u8,
    delta: f32,
    lists: &mut Query<(&RowList, &mut ScrollPosition)>,
    thumbs: &mut Query<(&ScrollThumb, &mut Node)>,
) {
    for (list, mut pos) in lists.iter_mut() {
        if list.section != section {
            continue;
        }
        let next = clamp_scroll(pos.y + delta, list.rows, list.viewport_h);
        pos.y = next;
        let (height, top) = thumb_geometry(list.rows, list.viewport_h, next);
        for (thumb, mut node) in thumbs.iter_mut() {
            if thumb.section == section {
                node.height = Val::Px(height);
                node.top = Val::Px(top);
            }
        }
    }
}

/// The section's `CIFVerticalScroll`: up arrow, thumb, down arrow in a 16 px
/// column at the manager's right edge. Deviation worth naming: the prototype
/// puts its arrows *outside* the instance rect (`ifverticalscroll.txt` has the
/// up button at y `-16`), which here would push the up arrow onto the section
/// header and the down arrow onto the pane's next block; both arrows therefore
/// sit inside the 101 px column, and the list is 16 px narrower to make room
/// (the row prototype only claims 146 of the 336, so no authored rect moves
/// into the bar).
fn spawn_scrollbar(
    pane: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    section: u8,
    viewport: (f32, f32, f32, f32),
    rows: usize,
) {
    let (thumb_h, thumb_top) = thumb_geometry(rows, viewport.3, 0.0);
    let left = viewport.0 + viewport.2 - SCROLLBAR_W;
    pane.spawn((
        abs((left, viewport.1, SCROLLBAR_W, viewport.3)),
        Pickable::default(),
    ))
    .with_children(|bar| {
        for (art, top, step) in [
            (SCROLL_UP_ART, 0.0, -WHEEL_STEP),
            (SCROLL_DOWN_ART, viewport.3 - SCROLL_ARROW, WHEEL_STEP),
        ] {
            bar.spawn((
                ImageNode {
                    image: asset_server.load(art),
                    ..default()
                },
                abs((0.0, top, SCROLLBAR_W, SCROLL_ARROW)),
                Button,
                Hovered::default(),
                Pickable::default(),
            ))
            .observe(
                move |_activate: On<Activate>,
                      mut lists: Query<(&RowList, &mut ScrollPosition)>,
                      mut thumbs: Query<(&ScrollThumb, &mut Node)>| {
                    scroll_section(section, step, &mut lists, &mut thumbs);
                },
            );
        }

        // The thumb: dragging it maps track px onto scroll px linearly, the
        // same conversion `hud/chat/ui.rs:574` uses for its identical bar.
        bar.spawn((
            ImageNode {
                image: asset_server.load(SCROLL_THUMB_ART),
                ..default()
            },
            abs((0.0, thumb_top, SCROLLBAR_W, thumb_h)),
            ScrollThumb { section },
            Pickable::default(),
        ))
        .observe(
            move |drag: On<PointerDrag>,
                  mut lists: Query<(&RowList, &mut ScrollPosition)>,
                  mut thumbs: Query<(&ScrollThumb, &mut Node)>,
                  screen: sro_ui::screen::UiScreen| {
                let track = (viewport.3 - 2.0 * SCROLL_ARROW).max(SCROLL_ARROW);
                let (thumb_h, _) = thumb_geometry(rows, viewport.3, 0.0);
                let travel = (track - thumb_h).max(1.0);
                let delta = screen.ui(drag.delta).y / travel * max_scroll(rows, viewport.3);
                scroll_section(section, delta, &mut lists, &mut thumbs);
            },
        );
    });
}

/// A row in the flow of a list: see the scroll comment in [`spawn_game_pane`] for why it is not
/// placed absolutely.
fn row_node() -> Node {
    Node {
        width: Val::Percent(100.0),
        height: Val::Px(ROW_H),
        min_height: Val::Px(ROW_H),
        flex_shrink: 0.0,
        ..default()
    }
}

fn spawn_helpers_header(list: &mut RelatedSpawnerCommands<ChildOf>, font: &Handle<Font>) {
    list.spawn((row_node(), Pickable::IGNORE)).with_child((
        Text::new("Helpers"),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(font_index_px(TEXT_FONT_INDEX)),
            ..default()
        },
        TextColor(HEADER_COLOR),
        abs(ROW_LABEL_DRAWN),
        Pickable::IGNORE,
    ));
}

fn spawn_toggle_row(
    list: &mut RelatedSpawnerCommands<ChildOf>,
    font: &Handle<Font>,
    ui_strings: &ClientUiStrings,
    row: &ToggleRow,
    options: &GameOptions,
    art: &CheckboxArt,
) {
    let live_id = match (row.backing, row.id) {
        (Backing::Live, Some(id)) => Some(id),
        _ => None,
    };
    let live = live_id.is_some();
    let extra = match row.backing {
        Backing::Extra(extra) => Some(extra),
        _ => None,
    };
    let color = if live || extra.is_some() {
        LABEL_COLOR
    } else {
        LABEL_INERT
    };

    // The hit target is the whole row, not the 16x16 box: vanilla's checkbox is
    // under the WCAG 2.2 AA minimum, and widening only the click area changes no
    // vanilla geometry. `options_video.rs`
    // rows work the same way. The row carries its own `GameToggle` so the
    // observer can read the id off the entity it fired on; the box keeps a copy
    // because `refresh_game_toggles` repaints by `(&GameToggle, &mut ImageNode)`,
    // which only ever matches the box.
    let mut entity = list.spawn(row_node());
    if let Some(id) = live_id {
        entity.insert((
            GameToggle { id, live: true },
            Button,
            Hovered::default(),
            Pickable::default(),
        ));
        entity.observe(on_toggle_activate);
    } else if row.backing == Backing::Mark {
        entity.insert((
            MarkRow::default(),
            Button,
            Hovered::default(),
            Pickable::default(),
        ));
        entity.observe(on_click);
    } else if let Some(extra) = extra {
        entity.insert((
            GameExtra(extra),
            Button,
            Hovered::default(),
            Pickable::default(),
        ));
        entity.observe(on_extra_activate);
    } else {
        entity.insert(Pickable::IGNORE);
    }
    // `UIIT_STT_GAMESET_TTDESC_*` (see `ROW_TOOLTIPS`).
    if let Some(help) = row_tooltip(ui_strings, row.key) {
        attach_tooltip(&mut entity, help);
    }
    if let Some(Extra::Helper(n)) = extra {
        attach_tooltip(&mut entity, HELPERS[n].help);
    }

    entity.with_children(|slot| {
        slot.spawn((
            Text::new(ui_strings.get_or(row.key, row.english).to_string()),
            TextFont {
                font: font.clone().into(),
                font_size: FontSize::Px(font_index_px(TEXT_FONT_INDEX)),
                ..default()
            },
            TextColor(color),
            abs(ROW_LABEL_DRAWN),
            Pickable::IGNORE,
        ));

        if let Some(extra) = extra {
            spawn_extra_cells(slot, font, art, extra);
            return;
        }

        // The prototype's second static column (`ROW_MARK`).
        spawn_state_column(slot, font, ui_strings, live_id, options);

        let Some(id) = row.id else {
            // No id means nothing to store; draw the disabled box and stop.
            slot.spawn((
                ImageNode {
                    image: art.disabled.clone(),
                    ..default()
                },
                abs(ROW_CHECKBOX_DRAWN),
                Pickable::IGNORE,
            ));
            return;
        };

        let image = if !live {
            art.disabled.clone()
        } else if toggle_on(options, id) {
            art.on.clone()
        } else {
            art.off.clone()
        };
        // Always `IGNORE`: the click belongs to the row, and the box must not
        // swallow it.
        slot.spawn((
            GameToggle { id, live },
            ImageNode { image, ..default() },
            abs(ROW_CHECKBOX_DRAWN),
            Pickable::IGNORE,
        ));
    });
}

/// The second static column of a row whose toggle a system actually reads.
/// Carries the id so [`refresh_game_toggles`] can repaint it next to the box.
#[derive(Component)]
pub(crate) struct StateColumn {
    // `pub(crate)` because it appears in the signature of the `pub(crate)`
    // system `refresh_game_toggles`, and a private type there makes the whole
    // system tuple in `options_window.rs` fail to compile in the test profile.
    id: u16,
}

/// `On` / `Off` for one toggle, from the original's own two keys.
pub(super) fn state_text(ui_strings: &ClientUiStrings, on: bool) -> String {
    if on {
        ui_strings
            .get_or(STATE_ON_KEY, STATE_ON_FALLBACK)
            .to_string()
    } else {
        ui_strings
            .get_or(STATE_OFF_KEY, STATE_OFF_FALLBACK)
            .to_string()
    }
}

/// Fill `GDR_GAME_OPTION_SLOT_STA2` (`ROW_MARK`): the state word for a row with
/// a live consumer, a dash for one without. See [`STATE_ON_KEY`] for why this
/// column carries the state at all.
fn spawn_state_column(
    slot: &mut RelatedSpawnerCommands<ChildOf>,
    font: &Handle<Font>,
    ui_strings: &ClientUiStrings,
    live_id: Option<u16>,
    options: &GameOptions,
) {
    let (text, color) = match live_id {
        Some(id) => (state_text(ui_strings, toggle_on(options, id)), LABEL_COLOR),
        None => (STATE_INERT_MARK.to_string(), LABEL_INERT),
    };
    let mut entity = slot.spawn((
        Text::new(text),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(font_index_px(TEXT_FONT_INDEX)),
            ..default()
        },
        TextColor(color),
        abs(ROW_MARK_DRAWN),
        Pickable::IGNORE,
    ));
    if let Some(id) = live_id {
        entity.insert(StateColumn { id });
    }
}

fn abs(rect: (f32, f32, f32, f32)) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(rect.0),
        top: Val::Px(rect.1),
        width: Val::Px(rect.2),
        height: Val::Px(rect.3),
        ..default()
    }
}

/// Flip the row's id in `GameOptions`; persistence picks the change up on its
/// own (`settings::persistence::save_on_change`).
fn on_toggle_activate(
    activate: On<Activate>,
    toggles: Query<&GameToggle>,
    mut options: ResMut<GameOptions>,
) {
    let Ok(toggle) = toggles.get(activate.entity) else {
        return;
    };
    if !toggle.live {
        return;
    }
    let next = !toggle_on(&options, toggle.id);
    options.gameplay.toggles.insert(toggle.id, next);
}

/// Repaint the boxes when the options change from anywhere (this pane, a load
/// of `user_settings.yaml`, or a future `SROptionSet.dat` import).
pub(crate) fn refresh_game_toggles(
    options: Res<GameOptions>,
    asset_server: Res<AssetServer>,
    tables: Res<Tables>,
    mut boxes: Query<(&GameToggle, &mut ImageNode)>,
    mut states: Query<(&StateColumn, &mut Text)>,
) {
    let ui_strings = &tables.ui_strings;
    if !options.is_changed() {
        return;
    }
    for (toggle, mut image) in &mut boxes {
        if !toggle.live {
            continue;
        }
        let art = if toggle_on(&options, toggle.id) {
            CHECKBOX_ON
        } else {
            CHECKBOX_OFF
        };
        image.image = asset_server.load(art);
    }
    // The second column says the same thing in words (`STATE_ON_KEY`), so it
    // has to move with the box — including when the change came from a load or
    // an import rather than from a click here.
    for (column, mut text) in &mut states {
        let next = state_text(&ui_strings, toggle_on(&options, column.id));
        if text.0 != next {
            text.0 = next;
        }
    }
}

// ---------------------------------------------------------------------------
// Rows that step a value of `config.yaml`
//
// The state text and the box of such a row are no toggle of the options: they
// show what is in effect (`Extra::get`), whoever put it there. A click saves the
// next step (`Extra::step`), and `settings::extras::apply_extras` lays it over
// the config on the next frame.
// ---------------------------------------------------------------------------

/// On the row, its state text and its box, so one system finds all three.
#[derive(Component, Clone, Copy)]
pub(crate) struct GameExtra(Extra);

/// The state text and the box of an [`Extra`] row. Both start empty:
/// [`refresh_game_extras`] reads the value in effect, which the spawner cannot.
fn spawn_extra_cells(
    slot: &mut RelatedSpawnerCommands<ChildOf>,
    font: &Handle<Font>,
    art: &CheckboxArt,
    extra: Extra,
) {
    slot.spawn((
        GameExtra(extra),
        Text::new(String::new()),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(font_index_px(TEXT_FONT_INDEX)),
            ..default()
        },
        TextColor(LABEL_COLOR),
        abs(ROW_MARK_DRAWN),
        Pickable::IGNORE,
    ));
    slot.spawn((
        GameExtra(extra),
        ImageNode {
            image: art.off.clone(),
            ..default()
        },
        abs(ROW_CHECKBOX_DRAWN),
        Pickable::IGNORE,
    ));
}

/// The original's word for off, else the number with its unit; a switch says
/// its word for on as well.
fn extra_text(ui_strings: &ClientUiStrings, extra: Extra, value: f32) -> String {
    if value > 0.0 && !extra.is_switch() {
        format!("{value:.0}{}", extra.unit())
    } else {
        state_text(ui_strings, value > 0.0)
    }
}

fn on_extra_activate(
    activate: On<Activate>,
    rows: Query<&GameExtra>,
    config: Res<ClientConfig>,
    mut options: ResMut<GameOptions>,
) {
    if let Ok(row) = rows.get(activate.entity) {
        row.0.step(&mut options, &config);
    }
}

/// The Default button of this tab takes back the choices of these rows too. They
/// are kept in `extras`, outside the `gameplay` group the button replaces, so
/// they would stand otherwise.
pub(crate) fn reset_extras(options: &mut GameOptions) {
    for row in NAME_VIEW_ROWS
        .iter()
        .chain(GAME_SET_ROWS.iter())
        .chain(COMMUNITY_ROWS.iter())
    {
        if let Backing::Extra(extra) = row.backing {
            options.extras.remove(extra.key());
        }
    }
    for extra in Extra::helpers() {
        options.extras.remove(extra.key());
    }
}

/// Repaints the rows of [`Extra`]s from the value in effect. Every frame and
/// compare-first, like the Video pane's config rows: the value moves under the
/// window when Cancel or Default takes a choice back, and a row that has just
/// been spawned has no text yet.
pub(crate) fn refresh_game_extras(
    config: Res<ClientConfig>,
    asset_server: Res<AssetServer>,
    tables: Res<Tables>,
    mut boxes: Query<(&GameExtra, &mut ImageNode)>,
    mut states: Query<(&GameExtra, &mut Text)>,
) {
    for (row, mut image) in &mut boxes {
        let art = if row.0.get(&config) > 0.0 {
            CHECKBOX_ON
        } else {
            CHECKBOX_OFF
        };
        let wanted: Handle<Image> = asset_server.load(art);
        if image.image != wanted {
            image.image = wanted;
        }
    }
    for (row, mut text) in &mut states {
        let wanted = extra_text(&tables.ui_strings, row.0, row.0.get(&config));
        if text.0 != wanted {
            text.0 = wanted;
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use sro_ui::tooltip::TooltipSource;

    /// The five `UIIT_STT_GAMESET_TTDESC_*` strings (:985-989) belong to
    /// five *specific* rows, and the block is not in row order. Every wired key
    /// must name a row this pane renders, no key twice, no row twice — and the
    /// two rows the original leaves without help must stay without it, because
    /// filling them in would mean showing another row's text.
    #[test]
    fn the_wired_tooltips_are_the_five_the_original_ships() {
        let strings = ClientUiStrings::default();
        for (row_key, key, _) in ROW_TOOLTIPS {
            let number = key
                .strip_prefix("UIIT_STT_GAMESET_TTDESC_")
                .unwrap_or_else(|| panic!("{key} is not from the GAMESET_TTDESC block"))
                .parse::<u8>()
                .expect("the suffix is a two-digit number");
            assert!((1..=5).contains(&number), "{key} is outside :985-989");
            assert!(
                NAME_VIEW_ROWS
                    .iter()
                    .chain(GAME_SET_ROWS.iter())
                    .any(|row| row.key == row_key),
                "{row_key} is not a row of this pane"
            );
        }

        // The Community pair is helped from the *other* block, `_06`/`_07`,
        // whose strings name the switch they belong to outright.
        for (row_key, key, _) in COMMUNITY_TOOLTIPS {
            assert!(
                key.starts_with("UIIT_STT_GAME_OPTION_TTDESC_"),
                "{key} is not from the GAME_OPTION_TTDESC block"
            );
            assert!(
                COMMUNITY_ROWS.iter().any(|row| row.key == row_key),
                "{row_key} is not a Community row"
            );
        }
        // `_08` names 2004, which this pane deliberately does not render.
        assert!(!COMMUNITY_TOOLTIPS
            .iter()
            .any(|(_, key, _)| *key == "UIIT_STT_GAME_OPTION_TTDESC_08"));

        let with_help: Vec<&str> = GAME_SET_ROWS
            .iter()
            .filter(|row| row_tooltip(&strings, row.key).is_some())
            .map(|row| row.key)
            .collect();
        assert_eq!(with_help.len(), 5, "{with_help:?}");
        // Self Condition and Monster Condition have no tooltip in the data.
        assert!(row_tooltip(&strings, "UIIT_STT_QUICKSTATE_OWNER").is_none());
        assert!(row_tooltip(&strings, "UIIT_STT_QUICKSTATE_MONSTER").is_none());
        // ...and the NAMEVIEW section is deliberately unwired (order unknown).
        for row in NAME_VIEW_ROWS.iter() {
            assert!(
                row_tooltip(&strings, row.key).is_none(),
                "{} got help from a block whose order is unproven",
                row.key
            );
        }
    }

    /// Every row that claims a backing must be one an actual system reads, and
    /// every row an actual system reads must claim it. The five readers of the
    /// rows drawn here are `hud/quick_state.rs` (2021..=2024),
    /// `hud/nameplates.rs:88-92` (2010..=2014), `hud/system_message/ui.rs`
    /// (2008), `unseen.rs` (2018) and `hud/petition.rs::auto_refusal`
    /// (2002/2003). Moving a row in
    /// or out of this list has to be a deliberate edit here, in both
    /// directions.
    #[test]
    fn the_live_rows_are_exactly_the_ids_a_system_reads() {
        let live: Vec<Option<u16>> = NAME_VIEW_ROWS
            .iter()
            .chain(GAME_SET_ROWS.iter())
            .chain(COMMUNITY_ROWS.iter())
            .filter(|r| r.backing == Backing::Live)
            .map(|r| r.id)
            .collect();
        assert_eq!(
            live,
            vec![
                Some(2010),
                Some(2011),
                Some(2012),
                Some(2013),
                Some(2014),
                Some(2021),
                Some(2022),
                Some(2023),
                Some(2024),
                Some(2018),
                Some(2008),
                Some(2002),
                Some(2003),
            ]
        );
    }

    /// The two Community ids exist here **because**
    /// `hud/petition.rs` reads them. If that reader ever loses an id, this
    /// fails rather than leaving a drawn switch that does nothing.
    #[test]
    fn the_community_rows_are_the_ids_the_petition_path_reads() {
        use crate::plugins::hud::petition::refusal_option;
        use packets::agent::ingame::{
            PETITION_EXCHANGE, PETITION_PARTY_CREATION, PETITION_PARTY_INVITATION,
        };

        let drawn: Vec<u16> = COMMUNITY_ROWS.iter().filter_map(|r| r.id).collect();
        assert_eq!(drawn, vec![2002, 2003]);
        assert_eq!(refusal_option(PETITION_PARTY_CREATION), Some(2002));
        assert_eq!(refusal_option(PETITION_PARTY_INVITATION), Some(2002));
        assert_eq!(refusal_option(PETITION_EXCHANGE), Some(2003));
        // 2004 is dead in the original itself, so no arm may claim it.
        for kind in 0u8..=10 {
            assert_ne!(refusal_option(kind), Some(2004));
        }
    }

    /// The ids are the documented `Setting`-tab ones
    /// (`docs/formats/sroptionset.md:106-133`): all in 2001..=2028, never 2015
    /// (which is Video/Window Mode), and never repeated.
    #[test]
    fn ids_come_from_the_documented_setting_range() {
        let mut seen = Vec::new();
        for row in NAME_VIEW_ROWS
            .iter()
            .chain(GAME_SET_ROWS.iter())
            .chain(COMMUNITY_ROWS.iter())
        {
            if let Some(id) = row.id {
                assert!(
                    (2001..=2028).contains(&id),
                    "{id} outside the Setting range"
                );
                assert_ne!(id, 2015, "2015 is the Video tab's window-mode id");
                assert!(!seen.contains(&id), "duplicate id {id}");
                seen.push(id);
            }
        }
        assert_eq!(seen.len(), 15);
    }

    /// Vanilla's classic pane is two sections of six and seven rows — the row
    /// count is the label block's, not the tooltip block's (five tooltips
    /// against seven labels). The other two
    /// are the hiding of the grab pets and the autohide of the system messages.
    #[test]
    fn section_row_counts_match_the_label_blocks() {
        assert_eq!(NAME_VIEW_ROWS.len(), 6);
        assert_eq!(GAME_SET_ROWS.len(), 9);
        // The Community pair is ours to place, not a vanilla block of this
        // pane — kept separate so the two counts above stay checkable.
        assert_eq!(COMMUNITY_ROWS.len(), 2);
    }

    /// The openroad-only controls must not sit on top of anything the
    /// data placed: `ifoption_game.txt` puts the headers at x 13 and both
    /// scroll viewports at y 46..147 / 189..290, so the band above each
    /// viewport, right of the header, is the only free space in the pane.
    #[test]
    fn our_buttons_stay_out_of_every_rect() {
        let above = NAME_VIEW_VIEWPORT.1 + NAME_VIEW_VIEWPORT.3;
        for (above, header, below) in [
            (0.0, NAME_VIEW_HEADER, NAME_VIEW_VIEWPORT),
            (above, GAME_SET_HEADER, GAME_SET_VIEWPORT),
        ] {
            let (x, y, w, h) = beside(header);
            assert!(y >= above && y + h <= below.1, "between the viewports");
            assert!(x > header.0 + 100.0, "and right of the section header");
            // Inside the pane (`ifoption.txt:82` GDR_OPTION_WND_GAME 11,62,364,313).
            assert!(x + w <= 364.0);
        }
    }

    /// The second static column (`ifgameoptionslot.txt:25`, rect
    /// `93,8,31,16`) carries the state word, and the two strings must be the
    /// original's own keys rather than invented English — if the table ever
    /// loses them, the fallback is still `On`/`Off` and nothing silently
    /// becomes blank.
    #[test]
    fn the_state_column_uses_the_originals_on_off_keys() {
        let strings = ClientUiStrings::default();
        assert_eq!(state_text(&strings, true), STATE_ON_FALLBACK);
        assert_eq!(state_text(&strings, false), STATE_OFF_FALLBACK);
        assert_ne!(state_text(&strings, true), state_text(&strings, false));
        assert!(STATE_ON_KEY.starts_with("UIIT_STT_"));
        assert!(STATE_OFF_KEY.starts_with("UIIT_STT_"));
        // The column must stay inside the slot's own 31px and clear of the
        // checkbox at x 130 (both from the prototype).
        assert!(ROW_MARK.0 + ROW_MARK.2 <= ROW_CHECKBOX.0);
        assert!(ROW_LABEL.0 + ROW_LABEL.2 <= ROW_MARK.0);
    }

    /// A row stack taller than its 101px viewport is why vanilla uses a
    /// scroll manager; keep that true so the clip/scroll stays justified.
    #[test]
    fn game_set_rows_overflow_the_vanilla_viewport() {
        assert!(GAME_SET_ROWS.len() as f32 * ROW_H > GAME_SET_VIEWPORT.3);
    }

    /// **The reachability proof.** Eleven rows in a 101 px viewport means rows
    /// 5..11 — both Community switches among them — are drawn and then clipped
    /// away, so finding an id in the row table proves nothing. This test is
    /// about *geometry after scrolling* instead.
    #[test]
    fn the_community_switches_are_reachable_by_scrolling() {
        let rows = GAME_SET_ROWS.len() + COMMUNITY_ROWS.len();
        let viewport_h = GAME_SET_VIEWPORT.3;
        // Premise: they are out of view at rest. If this ever stops being true
        // the pane got shorter or taller and the rest of the test is moot.
        let visible_at_rest = (0..rows)
            .filter(|i| row_is_visible(*i, 0.0, viewport_h))
            .count();
        assert_eq!(visible_at_rest, 4, "101 px / 24 px = 4 whole rows");
        for (offset, row) in COMMUNITY_ROWS.iter().enumerate() {
            let index = GAME_SET_ROWS.len() + offset;
            assert!(
                !row_is_visible(index, 0.0, viewport_h),
                "{} is below the fold at rest, that is the defect",
                row.key
            );
            // ...and the scroll range actually reaches it.
            let needed = offset_revealing_row(index, rows, viewport_h);
            assert!(
                needed <= max_scroll(rows, viewport_h),
                "{} lies past the end of the scroll range",
                row.key
            );
            assert!(
                row_is_visible(index, needed, viewport_h),
                "{} is still not fully visible at its own offset",
                row.key
            );
            // The last row must be reachable by scrolling to the very end,
            // which is where an arrow-click or wheel run lands.
            assert!(row_is_visible(
                index,
                clamp_scroll(f32::MAX, rows, viewport_h),
                viewport_h
            ));
        }
        // Every row of both sections is reachable, not just the new pair.
        for (section_rows, count) in [(NAME_VIEW_ROWS.len(), 6), (rows, 11)] {
            assert_eq!(section_rows, count);
            for index in 0..section_rows {
                let offset = offset_revealing_row(index, section_rows, viewport_h);
                assert!(row_is_visible(index, offset, viewport_h), "row {index}");
            }
        }

        // The upper box has the same shape: six rows in the same 101 px, so
        // `Guild Name` (2014, a live nameplate id) and `Beginner's Mark` are
        // only reachable by scrolling too.
        let name_rows = NAME_VIEW_ROWS.len();
        for key in ["UIIT_STT_GUILDVIEW_SIGN", "UIIT_STT_FIRSTSTEP_MARK_SIGN"] {
            let index = NAME_VIEW_ROWS
                .iter()
                .position(|row| row.key == key)
                .unwrap_or_else(|| panic!("{key} is a row of the upper box"));
            assert!(
                !row_is_visible(index, 0.0, viewport_h),
                "{key} is below the fold at rest"
            );
            assert!(row_is_visible(
                index,
                offset_revealing_row(index, name_rows, viewport_h),
                viewport_h
            ));
            assert!(row_is_visible(
                index,
                clamp_scroll(f32::MAX, name_rows, viewport_h),
                viewport_h
            ));
        }
    }

    /// Wheel and arrow both move exactly one row and both clamp; a scroll that
    /// ran past the ends would either hide the first row or leave blank space
    /// under the last one.
    #[test]
    fn one_notch_is_one_row_and_the_range_is_closed() {
        let rows = GAME_SET_ROWS.len() + COMMUNITY_ROWS.len();
        let h = GAME_SET_VIEWPORT.3;
        assert_eq!(WHEEL_STEP, ROW_H);
        assert_eq!(clamp_scroll(-WHEEL_STEP, rows, h), 0.0);
        assert_eq!(clamp_scroll(WHEEL_STEP, rows, h), ROW_H);
        assert_eq!(max_scroll(rows, h), rows as f32 * ROW_H - h);
        // The last notch to the end of the list is cut short.
        let notches = (max_scroll(rows, h) / WHEEL_STEP).ceil() as usize;
        let mut offset = 0.0;
        for _ in 0..notches {
            offset = clamp_scroll(offset + WHEEL_STEP, rows, h);
        }
        assert_eq!(offset, max_scroll(rows, h));
        // A section that fits needs no scrolling and offers none.
        assert_eq!(max_scroll(4, h), 0.0);
    }

    /// The bar the player grabs: thumb inside the track, never smaller than an
    /// arrow, at the top when the list is at the top and flush with the track's
    /// end when it is at the bottom.
    #[test]
    fn the_thumb_tracks_the_scroll_without_leaving_the_track() {
        let rows = GAME_SET_ROWS.len() + COMMUNITY_ROWS.len();
        let h = GAME_SET_VIEWPORT.3;
        let track = h - 2.0 * SCROLL_ARROW;
        let (height, top) = thumb_geometry(rows, h, 0.0);
        assert!(height >= SCROLL_ARROW && height <= track);
        assert_eq!(top, SCROLL_ARROW, "at rest the thumb sits under the arrow");
        let (bottom_h, bottom_top) = thumb_geometry(rows, h, max_scroll(rows, h));
        assert_eq!(
            bottom_h, height,
            "the thumb does not resize while scrolling"
        );
        assert!((bottom_top + bottom_h - (SCROLL_ARROW + track)).abs() < 0.01);
        // Half the range is half the travel.
        let (_, mid) = thumb_geometry(rows, h, max_scroll(rows, h) / 2.0);
        assert!((mid - (SCROLL_ARROW + (track - height) / 2.0)).abs() < 0.01);
        // A list that cannot scroll shows a full-track thumb at the top.
        let (full_h, full_top) = thumb_geometry(4, h, 0.0);
        assert_eq!(full_h, track);
        assert_eq!(full_top, SCROLL_ARROW);
    }

    /// The scroll input exists as *input*, not only as a clipped node: the list
    /// carries a wheel observer and the bar carries two arrow buttons and a
    /// draggable thumb. Textual assertion over the spawner for the same reason
    /// `hud/context_menu.rs`'s consumer test is one — nothing else in a unit
    /// test can see an observer.
    #[test]
    fn the_scroll_manager_has_all_three_inputs_the_original_has() {
        // Split on the test module, not on `#[cfg(test)]`: the file carries
        // test-only helpers above it (`WIDEST_LABEL_PX`).
        let source = include_str!("options_game.rs")
            .split("mod test {")
            .next()
            .expect("the file has a non-test part");
        assert!(
            source.contains("On<PointerScroll>"),
            "the row list has no wheel observer"
        );
        assert!(
            source.contains("On<PointerDrag>"),
            "the thumb is decoration unless it can be dragged"
        );
        assert!(
            source.matches("scroll_section(").count() >= 4,
            "wheel, both arrows and the drag all go through the one clamp"
        );
        assert!(
            source.contains("Overflow::scroll_y()"),
            "the viewport still has to clip"
        );
        // The rows must stay in flow: an absolutely positioned stack reports a
        // zero content height and layout clamps every scroll back to 0.
        let row_node = source
            .split("let mut entity = list.spawn(Node {")
            .nth(1)
            .expect("the row spawner is still here")
            .split("});")
            .next()
            .expect("its node literal is still a block");
        assert!(
            !row_node.contains("PositionType::Absolute"),
            "the row stack went back to absolute positioning; scrolling is dead"
        );
    }

    /// The labels must not wrap: the slot's static is 16 px high inside a 24 px
    /// row, so a second line lands on the row below. `Monster Name`, `Self
    /// Condition`, `COS Condition`, `Party Member Status` and `Monster
    /// Condition` are the labels at risk.
    #[test]
    fn the_label_column_is_wide_enough_that_no_label_wraps() {
        assert!(
            ROW_LABEL_W >= WIDEST_LABEL_PX,
            "{ROW_LABEL_W} px cannot hold a {WIDEST_LABEL_PX} px label on one line"
        );
        assert!(
            ROW_LABEL.2 < WIDEST_LABEL_PX,
            "the authored 70 px is the defect"
        );
        // The columns keep the authored gaps and stay inside the manager's
        // usable width (viewport minus the 16 px CIFVerticalScroll).
        assert_eq!(ROW_LABEL_DRAWN.0, ROW_LABEL.0);
        assert_eq!(ROW_LABEL_DRAWN.3, ROW_LABEL.3);
        assert_eq!(ROW_MARK_DRAWN.0 - ROW_MARK.0, ROW_RIGHT_SHIFT);
        assert_eq!(ROW_CHECKBOX_DRAWN.0 - ROW_CHECKBOX.0, ROW_RIGHT_SHIFT);
        assert_eq!(
            ROW_MARK_DRAWN.0 - (ROW_LABEL_DRAWN.0 + ROW_LABEL_DRAWN.2),
            9.0
        );
        assert_eq!(
            ROW_CHECKBOX_DRAWN.0 - (ROW_MARK_DRAWN.0 + ROW_MARK_DRAWN.2),
            ROW_CHECKBOX.0 - (ROW_MARK.0 + ROW_MARK.2)
        );
        assert_eq!(
            ROW_CHECKBOX_DRAWN.0 + ROW_CHECKBOX_DRAWN.2,
            GAME_SET_VIEWPORT.2 - SCROLLBAR_W
        );
    }

    /// The rows that step a config value: the two warnings step the same one,
    /// the single level the overlays of HP and of MP read, and the tone beside
    /// them has no id and switches what the beep reads.
    #[test]
    fn the_warnings_and_their_tone_step_what_their_readers_read() {
        let stepped: Vec<(Option<u16>, Extra)> = GAME_SET_ROWS
            .iter()
            .filter_map(|row| match row.backing {
                Backing::Extra(extra) => Some((row.id, extra)),
                _ => None,
            })
            .collect();
        assert_eq!(
            stepped,
            vec![
                (Some(2019), Extra::CautionPercent),
                (Some(2020), Extra::CautionPercent),
                (None, Extra::CautionSound),
            ]
        );
    }

    /// The state column says the original's word for off, else the number; a
    /// switch says its word for on, not "1".
    #[test]
    fn an_extra_row_says_off_or_the_number() {
        let strings = ClientUiStrings::default();
        let extra = Extra::CautionPercent;
        assert_eq!(
            extra_text(&strings, extra, 0.0),
            state_text(&strings, false)
        );
        assert_eq!(extra_text(&strings, extra, 30.0), "30%");
        let tone = Extra::CautionSound;
        assert_eq!(extra_text(&strings, tone, 1.0), state_text(&strings, true));
        assert_eq!(extra_text(&strings, tone, 0.0), state_text(&strings, false));
    }

    /// The lower list scrolls by a count of its rows: a row more than counted could not be
    /// reached. Each helper has one, with its help.
    #[test]
    fn each_helper_has_a_row_that_the_list_scrolls_to() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .add_systems(
                Startup,
                |mut commands: Commands, assets: Res<AssetServer>| {
                    commands.spawn(Node::default()).with_children(|pane| {
                        let (strings, options) =
                            (ClientUiStrings::default(), GameOptions::default());
                        spawn_game_pane(pane, &assets, &Handle::default(), &strings, &options);
                    });
                },
            );
        app.update();
        let world = app.world_mut();
        let mut lists = world.query::<(&RowList, &Children)>();
        for (list, rows) in lists.iter(world) {
            assert_eq!(rows.len(), list.rows, "section {}", list.section);
        }
        let mut rows = world.query_filtered::<(&GameExtra, &TooltipSource), With<Button>>();
        let helped = |extra: Extra| rows.iter(world).filter(|(row, _)| row.0 == extra).count();
        let helped: Vec<usize> = Extra::helpers().map(helped).collect();
        assert_eq!(helped, vec![1; HELPERS.len()]);
    }
}
