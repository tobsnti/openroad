//! The Guild page — page 10 of the Community window (`GDR_COMMUNITY_GUILD`).
//!
//! Idea: the head of the page and its notice are transcribed from the user's own
//! `resinfo/ifguild.txt`: §Create (the page chrome, which declares frame #25),
//! §GuildInfo (the header block, `ifguild.txt:65-353`) and the notice strip
//! (§NotifySubBox). Every rect const carries the `ifguild.txt:NNN` line it came from,
//! so no number here was chosen. The members, the buttons beside them and the table of
//! their rights are read from the trees: see `members.rs` and `rights.rs`. Those two and
//! the text of the notice have one place: see [`GuildPane`].
//!
//! Rects are page-local: the six community pages all share
//! `ifcommunity.txt`'s `13,61,451,320`, and `community/ui.rs` already spawns
//! that container — exactly the frame `letter.rs` draws into.
//!
//! One thing the original leaves us to decide, stated rather than silently done
//! (`docs/re/ui/hud-guild-window.md` §3.10 / §9-U4):
//!
//! * **The two art overflows.** `gil_windo01.ddj` is 588x108 at x=6 (right
//!   edge 594) and `gil_bar01.ddj` is 376x28 at x=120 (right edge 496), both
//!   past the 451-wide page. Both were re-authored for the 588-px 4th-gen
//!   pane and the shipped classic tree still points at them. Whether the
//!   original clips or overdraws is `[U]` (§9-U4 — it needs a decompile or a
//!   screenshot), so we **clip at the page's right edge**: the art is drawn at
//!   its native size inside a clipping node, which keeps the bitmap 1:1 (no
//!   squash) and keeps the page from painting over the Community frame.

use std::collections::BTreeMap;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use packets::agent::guild::{GuildData, GuildMember};

use crate::assets::FontAssets;
use crate::plugins::hud::community::members::MembersHost;
use crate::plugins::hud::community::page::{
    label_static, race_mark, spawn_long_text, spawn_window_button, text_font,
};
use crate::plugins::hud::community::rights::RightsHost;
use crate::plugins::hud::game_window::{abs_node, spawn_blacksquare, text_line, tiles};
use crate::plugins::hud::gauge::{gauge_art_node, gauge_crop_node, gauge_fill_width};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::guild::level::GuildLevel;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::textdata::{ClientUiStrings, Tables};

// --- §Create — page chrome, `ifguild.txt:4-63` (3 controls) -----------------

/// `GDR_GUILD_INFO_WND:CIFStatic` (`ifguild.txt:6`, Rect `6,4,0,0`) — art-sized
/// from `gil_windo01.ddj`, measured **588x108**. `6 + 588 = 594 > 451`, so it
/// overflows the page by 143 px; see the module doc for the clip decision.
const INFO_WND_POS: (f32, f32) = (6.0, 4.0);
const INFO_WND_ART: (f32, f32) = (588.0, 108.0);
const INFO_WND_DDJ: &str = "media://interface/guild/gil_windo01.ddj";
/// `GDR_GUILD_FRAME:CIFFrame` (`ifguild.txt:25`, Rect `6,103,440,211`).
const FRAME_RECT: (f32, f32, f32, f32) = (6.0, 103.0, 440.0, 211.0);
const FRAME_PIECE: f32 = 16.0;
const FRAME_DIR: &str = "media://interface/frame/frameg01_wnd_";
/// `GDR_GUILD_BG:CIFStatic` (`ifguild.txt:44`, Rect `27,105,403,58`) — the
/// tile behind the notice strip.
const BG_RECT: (f32, f32, f32, f32) = (27.0, 105.0, 403.0, 58.0);
const BG_TILE_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";

/// The page rect every community page shares (`ifcommunity.txt`), used as the
/// clip boundary for the two overflowing statics.
const PAGE_SIZE: (f32, f32) = (451.0, 320.0);

// --- §GuildInfo — header block, `ifguild.txt:65-353` (15 controls) ----------

/// `GDR_GUILD_INFO_GUILD_MARK` (`:219`, Rect `144,16,0,0`) — art-sized
/// `gil_mark01.ddj`, measured 16x16. It is this mark for every guild: the original draws a
/// guild's own crest beside its name and on the map only `[F OpenVSRO, e404152d5: CNIFGuildWnd]`.
const MARK_POS: (f32, f32) = (144.0, 16.0);
const MARK_SIZE: (f32, f32) = (16.0, 16.0);
const MARK_DDJ: &str = "media://interface/guild/gil_mark01.ddj";
/// `GDR_GUILD_INFO_GUILD_NAME` (`:200`, Rect `166,18,80,14`, HAlign 0).
const NAME_RECT: (f32, f32, f32, f32) = (166.0, 18.0, 80.0, 14.0);
/// `GDR_GUILD_INFO_STA_GUILD_LEVEL` (`:295`, Rect `381,18,34,15`, HAlign 0,
/// FontColor `255,255,217,83`, Text `UIO_CHARINFO_STT_LEVEL`).
const LEVEL_LABEL_RECT: (f32, f32, f32, f32) = (381.0, 18.0, 34.0, 15.0);
/// `GDR_GUILD_INFO_GUILD_LEVEL` (`:181`, Rect `419,18,17,15`, HAlign 0).
const LEVEL_RECT: (f32, f32, f32, f32) = (419.0, 18.0, 17.0, 15.0);
/// `GDR_GUILD_INFO_STA_GUILD_LEADER` (`:276`, Rect `28,51,84,14`, HAlign 0,
/// FontColor `255,239,218,164`, Text `UIIT_STT_GUILD_LEADER`).
const LEADER_LABEL_RECT: (f32, f32, f32, f32) = (28.0, 51.0, 84.0, 14.0);
/// `GDR_GUILD_INFO_GUILD_LEADER_RACE` (`:162`, Rect `90,49,16,16`): the mark of the master's race,
/// see [`LeaderRace`]. The file names the Chinese one.
const LEADER_RACE_RECT: (f32, f32, f32, f32) = (90.0, 49.0, 16.0, 16.0);
const LEADER_RACE_DDJ: &str = "media://interface/ifcommon/com_kindred_china16.ddj";
/// `GDR_GUILD_INFO_GUILD_LEADER` (`:143`, Rect `112,51,110,14`, HAlign 0).
const LEADER_RECT: (f32, f32, f32, f32) = (112.0, 51.0, 110.0, 14.0);
/// `GDR_GUILD_INFO_STA_GUILDSMAN_NUM` (`:257`, Rect `261,51,67,14`, **HAlign
/// 2**, FontColor `255,239,218,164`, Text `UIIT_STT_GUILDSMAN_NUM`).
const MEMBER_LABEL_RECT: (f32, f32, f32, f32) = (261.0, 51.0, 67.0, 14.0);
/// `GDR_GUILD_INFO_GUILD_MEMBER_NUM` (`:124`, Rect `339,51,67,14`, **HAlign 2**).
const MEMBER_NUM_RECT: (f32, f32, f32, f32) = (339.0, 51.0, 67.0, 14.0);
/// `GDR_GUILD_INFO_BAR_BOARD` (`:333`, Rect `120,67,0,0`) — art-sized
/// `gil_bar01.ddj`, measured **376x28**. `120 + 376 = 496 > 451`: overflows by
/// 45 px, clipped like `INFO_WND` above (module doc).
const BAR_BOARD_POS: (f32, f32) = (120.0, 67.0);
const BAR_BOARD_ART: (f32, f32) = (376.0, 28.0);
const BAR_BOARD_DDJ: &str = "media://interface/guild/gil_bar01.ddj";
/// `GDR_GUILD_INFO_STA_GUILD_POINT_GP` (`:238`, Rect `28,75,89,14`, HAlign 0,
/// FontColor `255,239,218,164`, Text `UIIT_STT_GUILD_POINT`).
const GP_LABEL_RECT: (f32, f32, f32, f32) = (28.0, 75.0, 89.0, 14.0);
/// `GDR_GUILD_INFO_GP_GAUGE:CIFGauge` (`:314`, Rect `128,76,0,0`) — art-sized
/// `gil_point.ddj`, measured 144x8 (R5G6B5, no alpha channel).
const GP_GAUGE_POS: (f32, f32) = (128.0, 76.0);
const GP_GAUGE_ART: (f32, f32) = (144.0, 8.0);
const GP_GAUGE_DDJ: &str = "media://interface/guild/gil_point.ddj";
/// `GDR_GUILD_INFO_GUILD_POINT_PERCENT` (`:105`, Rect `168,75,64,14`, HAlign 1).
const GP_PERCENT_RECT: (f32, f32, f32, f32) = (168.0, 75.0, 64.0, 14.0);
/// `GDR_GUILD_INFO_GUILD_POINT_GP` (`:86`, Rect `276,75,129,14`, HAlign 1).
const GP_VALUE_RECT: (f32, f32, f32, f32) = (276.0, 75.0, 129.0, 14.0);
/// `GDR_GUILD_INFO_GUILD_POINT_BTN:CIFButton` (`:67`, Rect `410,72,0,0`) —
/// art-sized `com_donation_button.ddj`, measured 16x16. It opens the box of
/// `super::guild_points`.
const GP_BUTTON_POS: (f32, f32) = (410.0, 72.0);
const GP_BUTTON_SIZE: (f32, f32) = (16.0, 16.0);
const GP_BUTTON_DDJ: &str = "media://interface/ifcommon/com_donation_button.ddj";

/// `FontColor=255,255,255,255` — the seven runtime statics.
const VALUE_COLOR: Color = Color::srgb(1.0, 1.0, 1.0);
/// `FontColor=255,239,218,164` — leader / member-count / GP labels.
const LABEL_COLOR: Color = Color::srgb(239.0 / 255.0, 218.0 / 255.0, 164.0 / 255.0);
/// `FontColor=255,255,217,83` — the "Level" label alone (`:300`).
const LEVEL_LABEL_COLOR: Color = Color::srgb(1.0, 217.0 / 255.0, 83.0 / 255.0);

/// What stands in place of the guild's name for a player without one. The page shows all the same,
/// and its other fields are empty [F OpenVSRO, e404152d5: CNIFGuildWnd].
const NO_GUILD: (&str, &str) = ("UIIT_STT_NO_GUILD", "<No guild>");
/// What stands in place of the notice's title for a guild without a notice.
const NO_NOTICE: (&str, &str) = ("UIIT_MSG_GUILD_COMMON_NOTEXIST", "You have no notes.");

/// The mark of the master's race. It shows with a guild only.
#[derive(Component)]
pub struct LeaderRace;

/// The seven `Text=""` statics of §GuildInfo, i.e. the ones the record fills.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuildInfoField {
    Name,
    Level,
    Leader,
    MemberCount,
    GpPercent,
    GpValue,
}

/// The GP gauge's crop node — the only node the fill width is written to
/// (`hud/gauge.rs`).
#[derive(Component)]
pub struct GuildGpFill;

fn master(data: &GuildData) -> Option<&GuildMember> {
    data.members.iter().find(|member| member.is_master())
}

/// The text a field shows for the given record (`None` = guildless).
fn field_text(
    field: GuildInfoField,
    data: Option<&GuildData>,
    ui_strings: &ClientUiStrings,
) -> String {
    let Some(data) = data else {
        return match field {
            GuildInfoField::Name => ui_strings.get_or(NO_GUILD.0, NO_GUILD.1).to_string(),
            _ => String::new(),
        };
    };
    match field {
        GuildInfoField::Name => data.name.clone(),
        GuildInfoField::Level => data.level.to_string(),
        GuildInfoField::Leader => master(data).map_or_else(String::new, |it| it.name.clone()),
        GuildInfoField::MemberCount => {
            let room = GuildLevel::of(data.level).map_or(0, |level| level.members);
            format!("{} / {room}", data.members.len())
        }
        GuildInfoField::GpPercent => format!("{}%", (gp_ratio(data) * 100.0) as u32),
        GuildInfoField::GpValue => format!("{} / {}", data.guild_points, gp_needed(data)),
    }
}

/// The points the guild's next level costs. Where there is none, the original
/// shows 0 as well [F OpenVSRO, e404152d5].
fn gp_needed(data: &GuildData) -> u32 {
    let next = GuildLevel::of(data.level).and_then(|level| level.next.as_ref());
    next.map_or(0, |price| price.points)
}

/// The points the guild has, of those its next level costs. It can have more.
fn gp_ratio(data: &GuildData) -> f32 {
    match gp_needed(data) {
        0 => 0.0,
        needed => data.guild_points as f32 / needed as f32,
    }
}

// --- §NotifySubBox — the notice strip, `ifguild.txt:354-414` (3) ------------

/// `GDR_GUILD_NOTIFY_SUBJECT_STATIC` (`:365`, `24,117,53,14`, FontColor
/// `255,239,218,164`, Text `UIIT_STT_GUILD_COMMON_KNOW`).
const NOTICE_LABEL_RECT: (f32, f32, f32, f32) = (24.0, 117.0, 53.0, 14.0);
/// `GDR_GUILD_NOTIFY_SUBJECT:CIFSelectableArea` (`:403`, `15,110,428,28`) —
/// the click target that opens the read pane. `CIFSelectableArea` occurs
/// **twice** in the whole 247-file resinfo corpus (here and in
/// `ifapprenticeship.txt`), so it is a real class, not a typo: an invisible
/// hit area over the strip, which is why it draws no art.
const NOTICE_SUBJECT_RECT: (f32, f32, f32, f32) = (15.0, 110.0, 428.0, 28.0);
/// Where the subject text itself is drawn inside that area. **Ours**: the
/// `CIFSelectableArea` carries no text rect of its own, so the subject is laid
/// out just right of the label, on the label's own baseline.
const NOTICE_SUBJECT_TEXT_RECT: (f32, f32, f32, f32) = (82.0, 117.0, 330.0, 14.0);
/// `GDR_GUILD_NOTIFY_EDIT_BTN:CIFButton` (`:384`, `417,111,0,0`) — art-sized
/// `stl_edit_button.ddj`, measured 24x24. It opens the window of `notice_write.rs`.
const NOTICE_EDIT_BTN: (f32, f32, f32, f32) = (417.0, 111.0, 24.0, 24.0);
const NOTICE_EDIT_BTN_DDJ: &str = "media://interface/stall/stl_edit_button.ddj";

// --- §NotifyContents — the read pane, `ifguild.txt:732-753` + its child -----

/// `GDR_GUILD_NOTIFY_CONTENTS:CIFGuildNotifyContents` (`:743`, `6,138,440,177`)
/// — the host. It is **co-anchored at y=138** with `§MemberView`'s plate
/// (`14,138,333,166`) and `§GrantPower`'s (`14,138,423,143`): the shared rect
/// *is* the client's "if", so exactly one of the three may be visible. This
/// host is spawned hidden and shown by clicking the subject strip; it is wider
/// and taller than the roster plate it covers (asserted in the tests).
const NOTICE_PANE_RECT: (f32, f32, f32, f32) = (6.0, 138.0, 440.0, 177.0);

/// `ifguildnotifycontents.txt`, host-relative (6 controls).
/// `GDR_GUILD_NOTIFY_CON_BLACKSQUARE:CIFStretchWnd` (`:110`, `15,15,410,125`).
const NOTICE_PLATE_RECT: (f32, f32, f32, f32) = (15.0, 15.0, 410.0, 125.0);
/// `_BG_02:CIFStatic` (`:72`, `19,19,402,117`) — `com_bg_tile_e.ddj`.
const NOTICE_BG02_RECT: (f32, f32, f32, f32) = (19.0, 19.0, 402.0, 117.0);
const NOTICE_BG02_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
/// `_TEXT:CIFTextBox` (`:15`, `27,27,371,101`) — the notice body.
const NOTICE_TEXT_RECT: (f32, f32, f32, f32) = (27.0, 27.0, 371.0, 101.0);
/// `_SCROLL:CIFVerticalScroll` (`:34`, `406,32,16,75`): the bar beside it.
const NOTICE_SCROLL_RECT: (f32, f32, f32, f32) = (406.0, 32.0, 16.0, 75.0);
/// `_BG_01:CIFNormalTile` (`:91`, `16,140,408,21`) — `com_bg_tile_b.ddj`.
const NOTICE_BG01_RECT: (f32, f32, f32, f32) = (16.0, 140.0, 408.0, 21.0);
/// `_BUTTON:CIFButton` (`:53`, `182,145,0,0`), Text `UIIS_CTL_CONFIRM`. It
/// closes the pane, which is the only thing a read pane's OK can do.
const NOTICE_OK_AT: (f32, f32) = (182.0, 145.0);

/// Which of its three panes the lower half of the page shows. The original gives
/// them one place, and only one of them stands there.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub enum GuildPane {
    /// The members and the buttons beside them.
    #[default]
    Members,
    /// The text of the notice.
    Notice,
    /// The rights of the members, with those that the master changed and has not sent
    /// yet, by the numbers of their members.
    Rights(BTreeMap<u32, u32>),
}

/// The read pane's host node.
#[derive(Component)]
pub struct GuildNoticePane;

/// The strip's subject text (the notice **title**) and the pane's body text.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuildNoticeField {
    /// `GuildData::notice` — the title half of `GuildNoticeEditRequest`.
    Subject,
    /// `GuildData::message` — the body half.
    Body,
}

fn notice_text(
    field: GuildNoticeField,
    data: Option<&GuildData>,
    ui_strings: &ClientUiStrings,
) -> String {
    let Some(data) = data else {
        return String::new();
    };
    match field {
        GuildNoticeField::Subject if data.notice.is_empty() => {
            ui_strings.get_or(NO_NOTICE.0, NO_NOTICE.1).to_string()
        }
        GuildNoticeField::Subject => data.notice.clone(),
        GuildNoticeField::Body => data.message.clone(),
    }
}

/// Clicking the subject strip opens the read pane.
fn on_notice_subject(_: On<Activate>, mut pane: ResMut<GuildPane>) {
    *pane = GuildPane::Notice;
}

/// The pane's Confirm closes it — a read pane has nothing else to confirm.
fn on_notice_confirm(_: On<Activate>, mut pane: ResMut<GuildPane>) {
    *pane = GuildPane::Members;
}

/// Mirror [`GuildPane`] onto the read pane, and push the record's notice strings onto
/// the two texts. Without a guild there is nothing to read and nobody to give rights.
pub fn update_guild_notice(
    roster: Res<GuildRoster>,
    tables: Res<Tables>,
    mut pane: ResMut<GuildPane>,
    mut panes: Query<&mut Node, With<GuildNoticePane>>,
    mut fields: Query<(&GuildNoticeField, &mut Text)>,
) {
    if roster.is_changed() && roster.data.is_none() {
        pane.set_if_neq(GuildPane::Members);
    }
    if pane.is_changed() {
        for mut node in panes.iter_mut() {
            node.display = match *pane {
                GuildPane::Notice => Display::Flex,
                _ => Display::None,
            };
        }
    }
    if !roster.is_changed() {
        return;
    }
    for (field, mut text) in fields.iter_mut() {
        let next = notice_text(*field, roster.data.as_ref(), &tables.ui_strings);
        if text.0 != next {
            text.0 = next;
        }
    }
}

/// Fill the Guild page container with its head and its notice, and leave a place for the
/// members and one for their rights.
pub fn spawn_guild_page(
    page: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
    s: f32,
) {
    let font = text_font(fonts, s);
    let art = |rect: (f32, f32, f32, f32), path: String| {
        (
            abs_node(rect, s),
            ImageNode {
                image: asset_server.load(path),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
        )
    };
    let image = |rect, path| (art(rect, path), Pickable::IGNORE);

    // --- §Create -----------------------------------------------------------

    // GDR_GUILD_INFO_WND — clipped at the page's right edge (module doc).
    let (ix, iy) = INFO_WND_POS;
    page.spawn((
        Node {
            overflow: Overflow::clip(),
            ..abs_node(
                (ix, iy, clipped_width(ix, INFO_WND_ART.0), INFO_WND_ART.1),
                s,
            )
        },
        Pickable::IGNORE,
    ))
    .with_children(|clip| {
        clip.spawn(image(
            (0.0, 0.0, INFO_WND_ART.0, INFO_WND_ART.1),
            INFO_WND_DDJ.to_string(),
        ));
    });

    // GDR_GUILD_BG — the tiled plate under the notice strip.
    page.spawn(tiles(asset_server, BG_RECT, s, BG_TILE_DDJ));

    // GDR_GUILD_FRAME — the frameg01_wnd_ ring around the body.
    let (fx, fy, fw, fh) = FRAME_RECT;
    for ((x, y, w, h), piece) in ring(fw, fh, FRAME_PIECE) {
        page.spawn(image(
            (fx + x, fy + y, w, h),
            format!("{FRAME_DIR}{piece}.ddj"),
        ));
    }

    // --- §GuildInfo --------------------------------------------------------

    // GDR_GUILD_INFO_BAR_BOARD — clipped exactly like INFO_WND.
    let (bx, by) = BAR_BOARD_POS;
    page.spawn((
        Node {
            overflow: Overflow::clip(),
            ..abs_node(
                (bx, by, clipped_width(bx, BAR_BOARD_ART.0), BAR_BOARD_ART.1),
                s,
            )
        },
        Pickable::IGNORE,
    ))
    .with_children(|clip| {
        clip.spawn(image(
            (0.0, 0.0, BAR_BOARD_ART.0, BAR_BOARD_ART.1),
            BAR_BOARD_DDJ.to_string(),
        ));
    });

    // The three plain art statics.
    page.spawn(image(
        (MARK_POS.0, MARK_POS.1, MARK_SIZE.0, MARK_SIZE.1),
        MARK_DDJ.to_string(),
    ));
    page.spawn((
        LeaderRace,
        Visibility::Hidden,
        image(LEADER_RACE_RECT, LEADER_RACE_DDJ.to_string()),
    ));
    let (gp_x, gp_y) = GP_BUTTON_POS;
    page.spawn((
        art(
            (gp_x, gp_y, GP_BUTTON_SIZE.0, GP_BUTTON_SIZE.1),
            GP_BUTTON_DDJ.to_string(),
        ),
        Button,
        Hovered::default(),
    ))
    .observe(super::guild_points::on_gp_button);

    // GDR_GUILD_INFO_GP_GAUGE — the shared three-node gauge recipe
    // (`hud/gauge.rs`): track (authored rect) / crop (the fill) / art (native).
    let (gx, gy) = GP_GAUGE_POS;
    page.spawn((
        abs_node((gx, gy, GP_GAUGE_ART.0, GP_GAUGE_ART.1), s),
        Pickable::IGNORE,
    ))
    .with_children(|track| {
        track
            .spawn((
                GuildGpFill,
                gauge_crop_node(
                    gauge_fill_width(0.0, GP_GAUGE_ART.0 * s),
                    GP_GAUGE_ART.1 * s,
                ),
                Pickable::IGNORE,
            ))
            .with_children(|crop| {
                crop.spawn((
                    gauge_art_node(GP_GAUGE_ART.0 * s, GP_GAUGE_ART.1 * s),
                    ImageNode {
                        image: asset_server.load(GP_GAUGE_DDJ),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    Pickable::IGNORE,
                ));
            });
    });

    // The four fixed labels.
    for (rect, key, fallback, color, justify) in [
        (
            LEVEL_LABEL_RECT,
            "UIO_CHARINFO_STT_LEVEL",
            "Level",
            LEVEL_LABEL_COLOR,
            Justify::Left,
        ),
        (
            LEADER_LABEL_RECT,
            "UIIT_STT_GUILD_LEADER",
            "Guild master",
            LABEL_COLOR,
            Justify::Left,
        ),
        (
            MEMBER_LABEL_RECT,
            "UIIT_STT_GUILDSMAN_NUM",
            "Number",
            LABEL_COLOR,
            Justify::Right,
        ),
        (
            GP_LABEL_RECT,
            "UIIT_STT_GUILD_POINT",
            "Guild point (GP)",
            LABEL_COLOR,
            Justify::Left,
        ),
    ] {
        page.spawn((
            Text::new(ui_strings.get_or(key, fallback).to_string()),
            TextColor(color),
            text_line(fonts, 0, justify, rect),
        ));
    }

    // The six runtime statics, all starting in the guildless empty state.
    for (field, rect, justify) in [
        (GuildInfoField::Name, NAME_RECT, Justify::Left),
        (GuildInfoField::Level, LEVEL_RECT, Justify::Left),
        (GuildInfoField::Leader, LEADER_RECT, Justify::Left),
        (GuildInfoField::MemberCount, MEMBER_NUM_RECT, Justify::Right),
        (GuildInfoField::GpPercent, GP_PERCENT_RECT, Justify::Center),
        (GuildInfoField::GpValue, GP_VALUE_RECT, Justify::Center),
    ] {
        page.spawn((
            field,
            Text::new(field_text(field, None, ui_strings)),
            TextColor(VALUE_COLOR),
            text_line(fonts, 0, justify, rect),
        ));
    }

    let whole = abs_node((0.0, 0.0, PAGE_SIZE.0, PAGE_SIZE.1), s);
    page.spawn((MembersHost, whole.clone(), Pickable::IGNORE));
    page.spawn((RightsHost, whole, Pickable::IGNORE));

    // --- §NotifySubBox ------------------------------------------------------

    page.spawn(label_static(
        NOTICE_LABEL_RECT,
        ui_strings
            .get_or("UIIT_STT_GUILD_COMMON_KNOW", "Notice")
            .to_string(),
        LABEL_COLOR,
        Justify::Left,
        &font,
        s,
    ));
    page.spawn((
        GuildNoticeField::Subject,
        Text::new(String::new()),
        TextColor(VALUE_COLOR),
        text_line(fonts, 0, Justify::Left, NOTICE_SUBJECT_TEXT_RECT),
    ));
    // the invisible CIFSelectableArea over the strip
    page.spawn((
        Button,
        Hovered::default(),
        abs_node(NOTICE_SUBJECT_RECT, s),
        Pickable::default(),
    ))
    .observe(on_notice_subject);
    page.spawn((
        art(NOTICE_EDIT_BTN, NOTICE_EDIT_BTN_DDJ.to_string()),
        Button,
        Hovered::default(),
    ))
    .observe(super::notice_write::on_notice_edit);

    // --- §NotifyContents — the read pane, hidden until the strip is clicked --

    let mut pane_node = abs_node(NOTICE_PANE_RECT, s);
    pane_node.display = Display::None;
    page.spawn((GuildNoticePane, pane_node, Pickable::IGNORE))
        .with_children(|pane| {
            // the plate: flat black + its 4px trim
            pane.spawn((
                abs_node(NOTICE_PLATE_RECT, s),
                BackgroundColor(Color::BLACK),
                Pickable::IGNORE,
            ));
            spawn_blacksquare(pane, asset_server, NOTICE_PLATE_RECT, s);
            for (rect, ddj) in [
                (NOTICE_BG02_RECT, NOTICE_BG02_DDJ),
                (NOTICE_BG01_RECT, BG_TILE_DDJ),
            ] {
                pane.spawn(tiles(asset_server, rect, s, ddj));
            }
            let text = (
                GuildNoticeField::Body,
                Text::default(),
                font.clone(),
                TextColor(VALUE_COLOR),
            );
            let places = (NOTICE_TEXT_RECT, NOTICE_SCROLL_RECT);
            spawn_long_text(pane, asset_server, places, text, s);
            let text = ui_strings.get_or("UIIS_CTL_CONFIRM", "Confirm");
            spawn_window_button(pane, asset_server, NOTICE_OK_AT, text, &font, s)
                .observe(on_notice_confirm);
        });
}

/// Forget the character's guild when leaving the world, and what the page showed of it.
pub fn forget_guild(mut roster: ResMut<GuildRoster>, mut pane: ResMut<GuildPane>) {
    *roster = GuildRoster::default();
    *pane = GuildPane::Members;
}

/// Width of an art-sized static after clipping at the page's right edge.
/// The `[U]` in `hud-guild-window.md` §9-U4 is *how* the original handles the
/// two overflows; clipping is our stated decision, and this is the one place
/// it happens.
fn clipped_width(x: f32, art_w: f32) -> f32 {
    (PAGE_SIZE.0 - x).min(art_w).max(0.0)
}

/// Push `GuildRoster` onto the six runtime statics, the mark of the master's race and the
/// gauge whenever the record moves.
pub fn update_guild_info(
    roster: Res<GuildRoster>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut fields: Query<(&GuildInfoField, &mut Text)>,
    mut gauge: Query<&mut Node, With<GuildGpFill>>,
    mut race: Query<(&mut ImageNode, &mut Visibility), With<LeaderRace>>,
) {
    if !roster.is_changed() {
        return;
    }
    for (field, mut text) in fields.iter_mut() {
        let next = field_text(*field, roster.data.as_ref(), &tables.ui_strings);
        if text.0 != next {
            text.0 = next;
        }
    }
    let filled = roster.data.as_ref().map_or(0.0, gp_ratio);
    for mut fill in &mut gauge {
        fill.width = gauge_fill_width(filled, GP_GAUGE_ART.0 * hud_scale());
    }
    for (mut mark, mut visibility) in &mut race {
        *visibility = match roster.data.as_ref().and_then(master) {
            Some(master) => {
                mark.image = asset_server.load(race_mark(&tables, master.model_id));
                Visibility::Inherited
            }
            None => Visibility::Hidden,
        };
    }
}

/// The 8 pieces of a `*_wnd_` frame ring over a `w x h` box, at `p` px pieces.
fn ring(w: f32, h: f32, p: f32) -> [((f32, f32, f32, f32), &'static str); 8] {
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
pub(crate) mod test {
    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::test_row;
    use crate::plugins::hud::community::page::WINDOW_BTN_SIZE;
    use crate::plugins::textdata::ClientCharacterData;
    use packets::agent::guild::{GUILD_CLASS_MASTER, GUILD_CLASS_MEMBER};

    pub fn member(name: &str, is_master: bool) -> GuildMember {
        GuildMember {
            member_id: 1,
            name: name.to_string(),
            class: match is_master {
                true => GUILD_CLASS_MASTER,
                false => GUILD_CLASS_MEMBER,
            },
            level: 40,
            guild_points: 0,
            permissions: 0,
            contribution: 0,
            war_kills: 0,
            war_deaths: 0,
            nickname: String::new(),
            model_id: 0,
            fortress_position: 0,
            is_offline: false,
        }
    }

    pub fn record() -> GuildData {
        GuildData {
            guild_id: 7,
            name: "Roadmen".to_string(),
            level: 3,
            guild_points: 12_345,
            notice: String::new(),
            message: String::new(),
            crest: 0,
            mercenary_attr: 0,
            member_count: 2,
            members: vec![member("Grunt", false), member("Master", true)],
            elections: vec![],
        }
    }

    /// [`field_text`] and [`notice_text`] for who has no texts of the game.
    fn shown(field: GuildInfoField, data: Option<&GuildData>) -> String {
        field_text(field, data, &ClientUiStrings::default())
    }

    fn notice(field: GuildNoticeField, data: Option<&GuildData>) -> String {
        notice_text(field, data, &ClientUiStrings::default())
    }

    /// Every `ifguildnotifycontents.txt` child is host-relative and fits the
    /// `6,138,440,177` host — the reading that makes the file consistent.
    #[test]
    fn notice_pane_children_are_host_relative_and_fit() {
        for (x, y, w, h) in [
            NOTICE_PLATE_RECT,
            NOTICE_BG02_RECT,
            NOTICE_TEXT_RECT,
            NOTICE_SCROLL_RECT,
            NOTICE_BG01_RECT,
            (
                NOTICE_OK_AT.0,
                NOTICE_OK_AT.1,
                WINDOW_BTN_SIZE.0,
                WINDOW_BTN_SIZE.1,
            ),
        ] {
            assert!(
                x + w <= NOTICE_PANE_RECT.2,
                "child {x},{y},{w},{h} overflows the host width"
            );
            assert!(
                y + h <= NOTICE_PANE_RECT.3,
                "child {x},{y},{w},{h} overflows the host height"
            );
        }
        // the body text sits inside its bg tile, which sits inside the plate
        assert!(NOTICE_TEXT_RECT.0 >= NOTICE_BG02_RECT.0);
        assert!(NOTICE_BG02_RECT.0 >= NOTICE_PLATE_RECT.0);
    }

    /// The strip shows the notice **title** and the pane its **body** — the
    /// same split `GuildNoticeEditRequest { title, message }` writes back.
    #[test]
    fn notice_strip_shows_the_title_and_the_pane_the_body() {
        let mut data = record();
        data.notice = "Server maintenance".to_string();
        data.message = "We move at 20:00.".to_string();
        assert_eq!(
            notice(GuildNoticeField::Subject, Some(&data)),
            "Server maintenance"
        );
        assert_eq!(
            notice(GuildNoticeField::Body, Some(&data)),
            "We move at 20:00."
        );
        // guildless: empty, not a stale notice
        assert_eq!(notice(GuildNoticeField::Subject, None), "");
        assert_eq!(notice(GuildNoticeField::Body, None), "");
        // a guild without a notice says so
        let subject = notice(GuildNoticeField::Subject, Some(&record()));
        assert_eq!(subject, NO_NOTICE.1);
    }

    /// The §NotifySubBox strip's own three rects sit above the pane anchor and
    /// inside the page.
    #[test]
    fn notify_subbox_strip_fits_above_the_pane_anchor() {
        for (x, y, w, h) in [
            NOTICE_LABEL_RECT,
            NOTICE_SUBJECT_RECT,
            NOTICE_SUBJECT_TEXT_RECT,
            NOTICE_EDIT_BTN,
        ] {
            assert!(x + w <= PAGE_SIZE.0, "rect {x},{y},{w},{h} overflows width");
            assert!(y < NOTICE_PANE_RECT.1 + NOTICE_PANE_RECT.3);
        }
        // the subject text starts right of the label and ends before the button
        assert!(NOTICE_SUBJECT_TEXT_RECT.0 >= NOTICE_LABEL_RECT.0 + NOTICE_LABEL_RECT.2);
        assert!(NOTICE_SUBJECT_TEXT_RECT.0 + NOTICE_SUBJECT_TEXT_RECT.2 <= NOTICE_EDIT_BTN.0);
    }

    /// Transcription pin: every §GuildInfo rect is the one `ifguild.txt`
    /// declares, so a later refactor cannot quietly nudge the layout.
    #[test]
    fn guild_info_rects_are_the_ifguild_txt_rects() {
        assert_eq!(INFO_WND_POS, (6.0, 4.0)); // :15
        assert_eq!(FRAME_RECT, (6.0, 103.0, 440.0, 211.0)); // :34
        assert_eq!(BG_RECT, (27.0, 105.0, 403.0, 58.0)); // :53
        assert_eq!(MARK_POS, (144.0, 16.0)); // :228
        assert_eq!(NAME_RECT, (166.0, 18.0, 80.0, 14.0)); // :209
        assert_eq!(LEVEL_LABEL_RECT, (381.0, 18.0, 34.0, 15.0)); // :304
        assert_eq!(LEVEL_RECT, (419.0, 18.0, 17.0, 15.0)); // :190
        assert_eq!(LEADER_LABEL_RECT, (28.0, 51.0, 84.0, 14.0)); // :285
        assert_eq!(LEADER_RACE_RECT, (90.0, 49.0, 16.0, 16.0)); // :171
        assert_eq!(LEADER_RECT, (112.0, 51.0, 110.0, 14.0)); // :152
        assert_eq!(MEMBER_LABEL_RECT, (261.0, 51.0, 67.0, 14.0)); // :266
        assert_eq!(MEMBER_NUM_RECT, (339.0, 51.0, 67.0, 14.0)); // :133
        assert_eq!(BAR_BOARD_POS, (120.0, 67.0)); // :342
        assert_eq!(GP_LABEL_RECT, (28.0, 75.0, 89.0, 14.0)); // :247
        assert_eq!(GP_GAUGE_POS, (128.0, 76.0)); // :323
        assert_eq!(GP_PERCENT_RECT, (168.0, 75.0, 64.0, 14.0)); // :114
        assert_eq!(GP_VALUE_RECT, (276.0, 75.0, 129.0, 14.0)); // :95
        assert_eq!(GP_BUTTON_POS, (410.0, 72.0)); // :76
    }

    /// Exactly two art-sized statics run past the 451x320 page, and both are
    /// the ones §3.10 measured — everything else must fit as authored.
    #[test]
    fn only_the_two_documented_guild_statics_overflow_the_page() {
        let (pw, ph) = PAGE_SIZE;
        for (x, y, w, h) in [
            FRAME_RECT,
            BG_RECT,
            NAME_RECT,
            LEVEL_LABEL_RECT,
            LEVEL_RECT,
            LEADER_LABEL_RECT,
            LEADER_RACE_RECT,
            LEADER_RECT,
            MEMBER_LABEL_RECT,
            MEMBER_NUM_RECT,
            GP_LABEL_RECT,
            GP_PERCENT_RECT,
            GP_VALUE_RECT,
            (MARK_POS.0, MARK_POS.1, MARK_SIZE.0, MARK_SIZE.1),
            (
                GP_GAUGE_POS.0,
                GP_GAUGE_POS.1,
                GP_GAUGE_ART.0,
                GP_GAUGE_ART.1,
            ),
            (
                GP_BUTTON_POS.0,
                GP_BUTTON_POS.1,
                GP_BUTTON_SIZE.0,
                GP_BUTTON_SIZE.1,
            ),
        ] {
            assert!(x + w <= pw, "rect {x},{y},{w},{h} overflows the page width");
            assert!(
                y + h <= ph,
                "rect {x},{y},{w},{h} overflows the page height"
            );
        }
        // The two that do overflow (+143 and +45) are clipped, not clamped
        // away and not squashed: the art keeps its native width inside.
        assert_eq!(INFO_WND_POS.0 + INFO_WND_ART.0, 594.0);
        assert_eq!(BAR_BOARD_POS.0 + BAR_BOARD_ART.0, 496.0);
        assert_eq!(clipped_width(INFO_WND_POS.0, INFO_WND_ART.0), 445.0);
        assert_eq!(clipped_width(BAR_BOARD_POS.0, BAR_BOARD_ART.0), 331.0);
        // A static that fits is never shrunk by the clip helper.
        assert_eq!(clipped_width(MARK_POS.0, MARK_SIZE.0), MARK_SIZE.0);
    }

    /// Without a guild the page says so, and has nothing else to say.
    #[test]
    fn guildless_guild_page_shows_the_empty_state() {
        assert_eq!(shown(GuildInfoField::Name, None), NO_GUILD.1);
        for field in [
            GuildInfoField::Level,
            GuildInfoField::Leader,
            GuildInfoField::MemberCount,
            GuildInfoField::GpPercent,
            GuildInfoField::GpValue,
        ] {
            assert_eq!(shown(field, None), "", "{field:?}");
        }
    }

    /// The mark is that of the master's race, and shows with a guild only.
    #[test]
    fn the_mark_tells_the_race_of_the_master() {
        let mut body = vec![String::from("0"); 105];
        body[2] = "CHAR_EU_MAN_FIGHTER".into();
        let bodies = CharacterData([(14000, test_row(body))].into());
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_resource::<GuildRoster>()
            .insert_resource(Tables {
                character_data: ClientCharacterData::from_table(bodies),
                ..default()
            })
            .add_systems(Update, update_guild_info);
        let mark = (LeaderRace, ImageNode::default(), Visibility::Hidden);
        let mark = app.world_mut().spawn(mark).id();
        for (model, race) in [(Some(14000), "europe"), (Some(1907), "china"), (None, "")] {
            let data = model.map(|model_id| {
                let mut data = record();
                data.members[1].model_id = model_id;
                data
            });
            app.world_mut().resource_mut::<GuildRoster>().data = data;
            app.update();
            let mark = app.world().entity(mark);
            let art = mark.get::<ImageNode>().unwrap().image.path();
            assert!(art.unwrap().to_string().contains(race), "{model:?}");
            let shows = mark.get::<Visibility>() != Some(&Visibility::Hidden);
            assert_eq!(shows, model.is_some());
        }
    }

    /// Name, level and the master's name come from the record, and the members
    /// and the points stand beside what the level has room for and the next costs.
    #[test]
    fn guild_header_binds_the_guild_record() {
        let data = record();
        assert_eq!(shown(GuildInfoField::Name, Some(&data)), "Roadmen");
        assert_eq!(shown(GuildInfoField::Level, Some(&data)), "3");
        assert_eq!(shown(GuildInfoField::Leader, Some(&data)), "Master");
        assert_eq!(shown(GuildInfoField::MemberCount, Some(&data)), "2 / 25");
        assert_eq!(
            shown(GuildInfoField::GpValue, Some(&data)),
            "12345 / 135000"
        );
        assert_eq!(shown(GuildInfoField::GpPercent, Some(&data)), "9%");
    }

    /// A record without a master must not invent one.
    #[test]
    fn guild_leader_falls_back_when_no_member_is_the_master() {
        let mut data = record();
        for m in data.members.iter_mut() {
            m.class = GUILD_CLASS_MEMBER;
        }
        assert_eq!(shown(GuildInfoField::Leader, Some(&data)), "");
    }

    /// A guild can have more points than its next level costs, and the highest
    /// level has no next.
    #[test]
    fn the_gauge_is_full_at_the_price_and_empty_at_the_highest_level() {
        let mut data = record();
        data.guild_points = 202_500;
        assert_eq!(shown(GuildInfoField::GpPercent, Some(&data)), "150%");
        assert_eq!(gauge_fill_width(gp_ratio(&data), 144.0), Val::Px(144.0));

        data.level = 5;
        assert_eq!(shown(GuildInfoField::GpPercent, Some(&data)), "0%");
        assert_eq!(gauge_fill_width(gp_ratio(&data), 144.0), Val::Px(0.0));
    }
}
