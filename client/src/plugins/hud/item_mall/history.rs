//! The window that tells when the account got silk, `silksearch.2dt`: the player picks how far back,
//! and the server lists it (0x711A) [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::ui::ScrollPosition;
use bevy::ui_widgets::Activate;
use packets::agent::mall::{SilkHistoryEntry, SilkHistoryRequest};
use sro_layout::tree::LayoutNode;

use super::draw::Drawing;
use super::model::ItemMallState;
use crate::net::out::NetOut;
use crate::plugins::hud::combo_box::{spawn_combo_box, ComboBox};
use crate::plugins::hud::consignment::ui::button;
use crate::plugins::hud::file_window::FileWindows;
use crate::plugins::hud::layout::rect_of;
use crate::plugins::net::silk::SilkHistory;
use crate::plugins::textdata::plain_text;

const LAYOUT: &str = "media://res_ui/silksearch.2dt";
/// What the frame of the window leaves of the 462 x 527 in the file.
const CONTENT_SIZE: (f32, f32) = (438.0, 475.0);

/// The rows have this name in the file, and one is so far below the other.
const ROW: &str = "CNIFSilkRecieveListSlot";
const PITCH: i32 = 23;

// The numbers of the other controls in the file.
const PERIOD: i32 = 10;
const ASK: i32 = 12;
const BAR: i32 = 67;
const STATUS: i32 = 194;
const ABOUT: i32 = 400;
const TOTAL: i32 = 401;

// And those of the cells of a row.
const NUMBER: i32 = 25;
const AMOUNT: i32 = 26;
const DATE: i32 = 27;

/// How far back the player can ask, in the order the server counts them, from 1.
const PERIODS: [&str; 4] = [
    "UIIT_CTL_SILK_INQUIRY_ONEDAY",
    "UIIT_CTL_SILK_INQUIRY_WEEK",
    "UIIT_CTL_SILK_INQUIRY_MONTH",
    "UIIT_CTL_SILK_INQUIRY_THREE_MONTH",
];

/// The account's own silk. The original has a window for its gift silk too, and never opens it.
const LIST: u8 = 1;

#[derive(Resource, Default, PartialEq)]
pub struct Inquiry {
    pub open: bool,
    /// Whether the player has asked since the window opened.
    asked: bool,
}

#[derive(Component)]
pub struct HistoryWindow;

/// The field for how far back.
#[derive(Component)]
struct Period;

/// The rows go in here, each like this one of the file, and never fewer than the file has.
#[derive(Component)]
pub struct Grants {
    row: LayoutNode,
    fewest: usize,
}

#[derive(Component)]
pub enum Line {
    Status,
    Total,
}

/// The window is there until the player closes it or the mall. It opens with an empty list.
pub fn sync_window(
    mall: Res<ItemMallState>,
    mut inquiry: ResMut<Inquiry>,
    mut history: ResMut<SilkHistory>,
    windows: Query<Entity, With<HistoryWindow>>,
    mut files: FileWindows,
    with: Drawing,
    out: NetOut,
) {
    if !(mall.open && inquiry.open) {
        for window in &windows {
            files.commands.entity(window).despawn();
        }
        if inquiry.asked && history.0.is_none() {
            let period = SilkHistoryRequest::CANCEL;
            out.send(SilkHistoryRequest { list: LIST, period });
        }
        inquiry.set_if_neq(default());
        return;
    }
    if !windows.is_empty() {
        return;
    }
    let title = ("UIIT_STT_SILKMALL_BUY_LIST", "Buying list");
    let opened = files.open(HistoryWindow, LAYOUT, CONTENT_SIZE, title, on_close);
    let Some((window, parts)) = opened else {
        return;
    };
    history.0 = None;
    let (rows, others): (Vec<_>, Vec<_>) = parts.iter().partition(|part| part.name == ROW);
    let mut bar = None;
    for part in others {
        if part.id == BAR {
            bar = Some(rect_of(part));
            continue;
        }
        let (control, text) = files.spawn(part, window);
        let mut control = files.commands.entity(control);
        match (part.id, text) {
            (ASK, _) => {
                control.insert(button()).observe(on_ask);
            }
            (PERIOD, _) => {
                let control = control.insert(Period).id();
                let (_, _, width, height) = rect_of(part);
                let (commands, server) = (&mut files.commands, &files.asset_server);
                spawn_combo_box(commands, server, with.font(), control, (width, height));
                let entries = PERIODS.map(|key| with.word(key)).to_vec();
                let field = ComboBox { entries, chosen: 0 };
                commands.entity(control).insert(field);
            }
            (STATUS, Some(text)) => {
                files.commands.entity(text).insert(Line::Status);
            }
            (TOTAL, Some(text)) => {
                files.commands.entity(text).insert(Line::Total);
            }
            (ABOUT, Some(text)) => {
                let about = plain_text(&with.word("UIIT_STT_SILK_INQUIRY_MONTH_SILK"));
                files.commands.entity(text).insert(Text(about));
            }
            _ => {}
        }
    }
    let (Some(row), Some(bar)) = (rows.first(), bar) else {
        error_once!("{LAYOUT}: there is no list in it");
        return;
    };
    let (x, y, width, _) = rect_of(row);
    let fewest = rows.len();
    let place = (x, y, width, (fewest as i32 * PITCH) as f32);
    let row = LayoutNode::clone(row);
    files.spawn_list(place, bar, PITCH as f32, Grants { row, fewest }, window);
}

fn on_close(_: On<Activate>, mut inquiry: ResMut<Inquiry>) {
    inquiry.open = false;
}

fn on_ask(
    _: On<Activate>,
    periods: Query<&ComboBox, With<Period>>,
    mut inquiry: ResMut<Inquiry>,
    mut history: ResMut<SilkHistory>,
    out: NetOut,
) {
    let Ok(period) = periods.single() else {
        return;
    };
    history.0 = None;
    inquiry.asked = true;
    let period = period.chosen as u8 + 1;
    out.send(SilkHistoryRequest { list: LIST, period });
}

/// Builds the rows anew when the player has asked, and when the answer is there.
pub fn write_list(
    inquiry: Res<Inquiry>,
    history: Res<SilkHistory>,
    lists: Query<(Entity, Ref<Grants>)>,
    mut lines: Query<(&Line, &mut Text)>,
    mut files: FileWindows,
    with: Drawing,
) {
    let Ok((list, pattern)) = lists.single() else {
        return;
    };
    if !(inquiry.is_changed() || history.is_changed() || pattern.is_added()) {
        return;
    }
    let grants = history.0.as_ref().map(|answer| answer.entries.as_slice());
    let status = match grants {
        None if inquiry.asked => with.word("UIIT_MSG_SILK_INQUIRY_WAIT"),
        Some([]) => with.word("UIIT_MSG_SILK_INQUIRY_NOT_INQUIRY"),
        _ => String::new(),
    };
    let grants = grants.unwrap_or_default();
    let total: u64 = grants.iter().map(|grant| u64::from(grant.amount)).sum();
    for (line, mut text) in &mut lines {
        text.0 = match line {
            Line::Status => status.clone(),
            Line::Total => format!("{total}{}", with.word("UIIT_STT_ROLL_OF_CLOTH")),
        };
    }
    let mut list_now = files.commands.entity(list);
    list_now.despawn_related::<Children>();
    list_now.insert(ScrollPosition::default());
    for at in 0..grants.len().max(pattern.fewest) {
        let mut plate = pattern.row.clone();
        (plate.rect.x, plate.rect.y) = (0, at as i32 * PITCH);
        let (row, _) = files.spawn(&plate, list);
        for part in &plate.children {
            let (_, text) = files.spawn(part, row);
            let words = grants.get(at).and_then(|grant| words(part.id, at, grant));
            if let (Some(text), Some(words)) = (text, words) {
                files.commands.entity(text).insert(Text(words));
            }
        }
    }
}

/// What a cell says of the grant with this place in the list.
fn words(cell: i32, place: usize, grant: &SilkHistoryEntry) -> Option<String> {
    let at = grant.at;
    match cell {
        NUMBER => Some(format!("{:03}", place + 1)),
        AMOUNT => Some(grant.amount.to_string()),
        DATE => {
            let (year, month, day) = (at.year(), at.month(), at.day());
            let (hour, minute) = (at.hour(), at.minute());
            Some(format!("{year}/{month:02}/{day:02} {hour:02}:{minute:02}"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::ingame::ServerTime;

    use super::*;
    use crate::plugins::hud::game_window::outer_size;

    #[test]
    fn the_window_is_as_large_as_in_the_file() {
        assert_eq!(outer_size(CONTENT_SIZE), (462.0, 527.0));
    }

    #[test]
    fn a_row_tells_when_silk_came() {
        // 2026-08-10 11:29
        let packed = 26 | 8 << 6 | 10 << 10 | 11 << 15 | 29 << 20;
        let grant = SilkHistoryEntry {
            amount: 500,
            at: ServerTime { packed },
        };
        let row = [NUMBER, AMOUNT, DATE].map(|cell| words(cell, 0, &grant).unwrap());
        assert_eq!(row, ["001", "500", "2026/08/10 11:29"]);
    }
}
