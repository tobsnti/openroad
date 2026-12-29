//! The mail (letter) list page — page 14 of the community shell.
//!
//! Idea: transcribed from the user's own `resinfo/ifletter.txt`, whose
//! `Create` + `LetterList` + `CommandButton` sections *are* the list page
//! (its other three sections are hosts: `LetterWrite` and `LetterRead` for the
//! windows in [`super::letter_sub`], `MultiLetter` for the list in
//! [`super::letter_guild`]). What the page shares with the Friend page is in
//! [`super::page`], and the letters it shows are in [`super::mailbox`].
//!
//! Two absences are load-bearing and deliberate
//! (`docs/re/ui/mail-letter-window.md` §3): v1.188 mail has **no attachment
//! slot and no gold field**, and **no subject/title field**, in either UI
//! generation. Mail is sender + body. Nothing here adds either.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::ingame::ServerTime;
use packets::agent::letter::{LetterReadRequest, MOST_LETTERS};

use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::community::letter_guild::{
    open_guild_letter, spawn_guild_letter, GuildLetter, GuildLetterButton,
};
use crate::plugins::hud::community::mailbox::{Letters, PickedLetter};
use crate::plugins::hud::community::model::{CommunityState, LetterGroup, LetterSubWindow};
use crate::plugins::hud::community::page::{
    bar, bar_art, caption, count_text, image, race_mark, spawn_base, spawn_command, spawn_count,
    spawn_list, text_font, value, HEADER_CAP_RIGHT, HEADER_CAP_RIGHT_DDJ, LIST_RECT, ROW_HEIGHT,
    ROW_PITCH, ROW_WIDTH, VALUE_COLOR,
};
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::textdata::{ClientUiStrings, Tables};

// --- The page, `ifletter.txt`; what the Friend page shares is in `page.rs` ---

/// `GDR_LETTER_LIST_SORT_*_BTN:CIFButton` on `gil_subj_button10.ddj`, whose DDS
/// header measures **156x24** — the heads of the two columns.
const SORT_SENDER: (f32, f32, f32, f32) = (17.0, 21.0, 156.0, 24.0);
const SORT_TIME: (f32, f32, f32, f32) = (173.0, 21.0, 156.0, 24.0);
const SORT_DDJ: &str = "media://interface/guild/gil_subj_button10.ddj";

/// `GDR_LETTER_COMMAND_BUTTON_1..5`, top to bottom, one 29-unit pitch apart.
const COMMAND_YS: [f32; 5] = [55.0, 84.0, 113.0, 142.0, 171.0];
/// The five commands' `Text` keys, in button order 1..5.
const COMMAND_KEYS: [(&str, &str); 5] = [
    ("UIIT_CTL_LETTER_SEND", "Send"),
    ("UIIT_STT_LETTER_READ", "Read"),
    ("UIIT_CTL_LETTER_DELETE", "Delete"),
    ("UIIT_CTL_LETTERERR_GUILD", "Guild"),
    ("UIIT_CTL_LETTERERR_UNION", "Union"),
];

// --- The row prototype, `ifletterslot.txt`, slot-local ----------------------

/// `GDR_LETTER_SLOT_RACE_MARK:CIFStatic` (`:44`), by who wrote the letter.
const SLOT_RACE_MARK: (f32, f32, f32, f32) = (22.0, 4.0, 16.0, 16.0);
/// `GDR_LETTER_SLOT_USERNAME:CIFStatic` (`:25`).
const SLOT_SENDER: (f32, f32, f32, f32) = (43.0, 7.0, 92.0, 14.0);
/// `GDR_LETTER_SLOT_RECEIVE_TIME:CIFStatic` (`:6`).
const SLOT_TIME: (f32, f32, f32, f32) = (162.0, 7.0, 140.0, 15.0);

/// What scrolls; its children are the rows.
#[derive(Component)]
pub struct LetterList;

/// A clickable row of the list, by its letter's place in [`Letters::list`].
#[derive(Component, Clone, Copy)]
pub struct LetterRow(pub u8);

/// One of a row's three `com_bar01_` plate pieces.
#[derive(Component, Clone, Copy)]
pub struct LetterRowBar {
    pub place: u8,
    pub piece: &'static str,
}

/// Lies over the page while a letter is open.
#[derive(Component)]
pub struct LetterCover;

/// The `GDR_LETTER_NUMBER` readout.
#[derive(Component)]
pub struct LetterCountText;

// --- Spawning ---------------------------------------------------------------

/// Fill the Letter page container with the list page.
pub fn spawn_letter_page(
    page: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
    s: f32,
) {
    let font = text_font(fonts, s);
    let image = |rect, path: &str| image(asset_server, rect, s, path.to_string());
    spawn_base(page, asset_server, s);

    // The header strip: the heads of the columns, which sort, and the right cap.
    for (rect, by_sender, key, fallback) in [
        (SORT_SENDER, true, "UIIT_STT_LETTER_SENDER", "From"),
        (SORT_TIME, false, "UIIT_STT_LETTER_ADDTIME", "Received time"),
    ] {
        let text = ui_strings.get_or(key, fallback);
        page.spawn(image(rect, SORT_DDJ))
            .insert((Button, Hovered::default(), Pickable::default()))
            .observe(move |_: On<Activate>, mut letters: ResMut<Letters>| letters.sort(by_sender))
            .with_children(|head| {
                head.spawn(caption(text, &font, VALUE_COLOR, s));
            });
    }
    page.spawn(image(HEADER_CAP_RIGHT, HEADER_CAP_RIGHT_DDJ));

    let label = ui_strings.get_or("UIIT_STT_LETTER", "Msg");
    let count = count_text(0, MOST_LETTERS);
    spawn_count(page, LetterCountText, label, count, &font, s);

    spawn_list(page, asset_server, LIST_RECT, s).insert(LetterList);

    // The command column.
    for (index, (y, (key, fallback))) in COMMAND_YS.iter().zip(COMMAND_KEYS).enumerate() {
        let text = ui_strings.get_or(key, fallback);
        let mut button = spawn_command(page, asset_server, *y, text, &font, s);
        match index {
            0 => button.observe(write_letter),
            1 => button.observe(read_letter),
            2 => button.observe(delete_letter),
            3 => button
                .insert(GuildLetterButton(LetterGroup::Guild))
                .observe(open_guild_letter),
            _ => button
                .insert(GuildLetterButton(LetterGroup::Union))
                .observe(open_guild_letter),
        };
    }
    spawn_guild_letter(page, asset_server, s);

    let whole = Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..default()
    };
    page.spawn((LetterCover, whole, Visibility::Hidden));
}

/// Nothing on the page can be pressed while a letter is open over it. The rest of the screen
/// can [F OpenVSRO, e404152d5].
pub fn cover_letters(
    state: Res<CommunityState>,
    mut covers: Query<&mut Visibility, With<LetterCover>>,
) {
    let cover = match state.letter_sub {
        LetterSubWindow::None => Visibility::Hidden,
        _ => Visibility::Inherited,
    };
    for mut shown in &mut covers {
        shown.set_if_neq(cover);
    }
}

/// `25-12-25 Afternoon 01:47`: the hours after 12 count anew, and the one after
/// midnight is `00` [F OpenVSRO, e404152d5].
fn time_text(sent: ServerTime, ui_strings: &ClientUiStrings) -> String {
    let (half, hour) = match sent.hour() {
        hour @ 0..=12 => (("UIIT_STT_LETTER_FORENOON", "Forenoon"), hour),
        hour => (("UIIT_STT_LETTER_AFTEMOON", "Afternoon"), hour - 12),
    };
    format!(
        "{:02}-{:02}-{:02} {} {hour:02}:{:02}",
        sent.year() % 100,
        sent.month(),
        sent.day(),
        ui_strings.get_or(half.0, half.1),
        sent.minute(),
    )
}

// --- Behavior ---------------------------------------------------------------

/// A press picks the letter, and the second of a double click reads it, as in the
/// original [F OpenVSRO, e404152d5].
fn on_letter_row_press(
    mut press: On<PointerPress>,
    rows: Query<&LetterRow>,
    mut picked: ResMut<PickedLetter>,
    out: NetOut,
) {
    press.propagate(false);
    if press.button != PointerButton::Primary {
        return;
    }
    let Ok(row) = rows.get(press.entity) else {
        return;
    };
    picked.0 = Some(row.0);
    if press.count == 2 {
        out.send(LetterReadRequest { index: row.0 });
    }
}

/// "Send" — opens the window for a new letter.
fn write_letter(
    _: On<Activate>,
    guild_letter: Res<GuildLetter>,
    roster: Res<GuildRoster>,
    mut state: ResMut<CommunityState>,
) {
    state.letter_sub = LetterSubWindow::Write {
        to: guild_letter.receivers(&roster),
        text: String::new(),
    };
}

/// "Read" — asks the server each time, as the original does. The window opens
/// with its answer.
fn read_letter(
    _: On<Activate>,
    picked: Res<PickedLetter>,
    mut guild_letter: ResMut<GuildLetter>,
    out: NetOut,
) {
    guild_letter.0 = None;
    if let Some(index) = picked.0 {
        out.send(LetterReadRequest { index });
    }
}

/// "Delete" — asks first, as the original does. The box sends 0x730A.
fn delete_letter(
    _: On<Activate>,
    picked: Res<PickedLetter>,
    mut guild_letter: ResMut<GuildLetter>,
    mut pending: ResMut<PendingPetition>,
) {
    guild_letter.0 = None;
    if picked.0.is_some() {
        pending.0 = Some(Question::DeleteLetter);
    }
}

/// Push [`Letters`] onto the page. The rows are made anew when it changes, and
/// when only another letter is picked, their plates change their art.
#[allow(clippy::too_many_arguments)]
pub fn update_letter_list(
    letters: Res<Letters>,
    picked: Res<PickedLetter>,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    lists: Query<Entity, With<LetterList>>,
    mut bars: Query<(&LetterRowBar, &mut ImageNode)>,
    mut count: Query<&mut TextSpan, With<LetterCountText>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    if !letters.is_changed() {
        if picked.is_changed() {
            for (bar, mut image) in &mut bars {
                let selected = picked.0 == Some(bar.place);
                image.image = asset_server.load(bar_art(bar.piece, selected));
            }
        }
        return;
    }
    if let Ok(mut text) = count.single_mut() {
        text.0 = count_text(letters.list.len(), MOST_LETTERS);
    }
    let Ok(list) = lists.single() else {
        return;
    };
    let s = hud_scale();
    let font = text_font(&fonts, s);
    let mut list = commands.entity(list);
    list.despawn_related::<Children>().with_children(|list| {
        for (row, (letter, place)) in letters.shown().into_iter().enumerate() {
            let plate = (0.0, row as f32 * ROW_PITCH, ROW_WIDTH, ROW_HEIGHT);
            // An unread letter is bold [F OpenVSRO, e404152d5].
            let weight = match letter.is_read {
                true => FontWeight::NORMAL,
                false => FontWeight::BOLD,
            };
            list.spawn((LetterRow(place), abs_node(plate, s), Pickable::default()))
                .observe(on_letter_row_press)
                .with_children(|row| {
                    let selected = picked.0 == Some(place);
                    for (rect, piece) in bar((0.0, 0.0, plate.2, plate.3)) {
                        let art = image(&asset_server, rect, s, bar_art(piece, selected));
                        row.spawn((LetterRowBar { place, piece }, art));
                    }
                    let mark = race_mark(&tables, letter.char_model).to_string();
                    row.spawn(image(&asset_server, SLOT_RACE_MARK, s, mark));
                    let font = TextFont {
                        weight,
                        ..font.clone()
                    };
                    for (rect, text) in [
                        (SLOT_SENDER, letter.sender.clone()),
                        (SLOT_TIME, time_text(letter.sent, &ui_strings)),
                    ] {
                        row.spawn(value(rect, text, &font, s));
                    }
                });
        }
    });
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::community::letter_sub::LetterSubRoot;
    use crate::plugins::hud::community::model::CommunityPage;
    use crate::plugins::hud::window_smoke::hud_app;

    /// A letter lies over its page alone: the page cannot be pressed, the rest of the
    /// screen can.
    #[test]
    fn an_open_letter_covers_its_page_alone() {
        let mut app = hud_app();
        let mut cover = |letter_sub| {
            *app.world_mut().resource_mut::<CommunityState>() = CommunityState {
                open: true,
                page: CommunityPage::Letter,
                letter_sub,
            };
            app.update();
            let world = app.world_mut();
            let mut covers = world.query_filtered::<&Visibility, With<LetterCover>>();
            *covers.single(world).unwrap()
        };
        assert_eq!(cover(LetterSubWindow::None), Visibility::Hidden);
        let letter = LetterSubWindow::Read {
            sender: "Rina".into(),
            text: "See you at the gate.".into(),
        };
        assert_eq!(cover(letter), Visibility::Inherited);
        let world = app.world_mut();
        let mut roots = world.query_filtered::<&Pickable, With<LetterSubRoot>>();
        assert_eq!(roots.single(world).unwrap(), &Pickable::IGNORE);
    }

    /// The heads of the columns lie side by side up to the strip's cap, and a
    /// row's cells inside its plate.
    #[test]
    fn the_columns_fit() {
        assert_eq!(SORT_SENDER.0 + SORT_SENDER.2, SORT_TIME.0);
        assert_eq!(SORT_TIME.0 + SORT_TIME.2, HEADER_CAP_RIGHT.0);
        for (x, y, w, h) in [SLOT_RACE_MARK, SLOT_SENDER, SLOT_TIME] {
            assert!(x + w <= ROW_WIDTH, "cell {x},{y},{w},{h} overflows width");
            assert!(y + h <= ROW_HEIGHT, "cell {x},{y},{w},{h} overflows height");
        }
    }

    /// The five commands are exactly what `ifletter.txt` declares — no
    /// attachment or subject control exists in the tree, and none is added.
    #[test]
    fn mail_has_no_attachment_or_subject_control() {
        assert_eq!(COMMAND_KEYS.len(), 5);
        for (key, _) in COMMAND_KEYS {
            assert!(
                !key.contains("ITEM") && !key.contains("GOLD") && !key.contains("TITLE"),
                "{key} looks like an attachment/subject control"
            );
        }
    }

    /// `GDR_LETTER_COMMAND_BUTTON_1..5` sit on a 29-unit pitch from y=55.
    #[test]
    fn command_buttons_keep_the_vanilla_pitch() {
        assert_eq!(COMMAND_YS, [55.0, 84.0, 113.0, 142.0, 171.0]);
        for pair in COMMAND_YS.windows(2) {
            assert_eq!(pair[1] - pair[0], 29.0);
        }
    }

    #[test]
    fn a_letter_tells_its_time_in_two_halves_of_a_day() {
        let sent = |hour: u32, minute: u32| ServerTime {
            packed: 25 | (12 << 6) | (25 << 10) | (hour << 15) | (minute << 20),
        };
        let told = |sent| time_text(sent, &ClientUiStrings::default());
        assert_eq!(told(sent(0, 7)), "25-12-25 Forenoon 00:07");
        assert_eq!(told(sent(12, 59)), "25-12-25 Forenoon 12:59");
        assert_eq!(told(sent(13, 47)), "25-12-25 Afternoon 01:47");
    }
}
