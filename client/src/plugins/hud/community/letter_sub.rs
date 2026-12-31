//! The mail read + write sub-windows — `ifletterread.txt` / `ifletterwrite.txt`.
//!
//! Idea: `ifletter.txt`'s `LetterRead` and `LetterWrite` sections declare
//! nothing but a **host**: `GDR_LETTER_READ:CIFLetterRead` (id 55) and
//! `GDR_LETTER_WRITE:CIFLetterWrite` (id 51), both `Rect="0,0,439,271"` with
//! `DDJ="interface\messagebox\msgbox2_window_"`. That DDJ is the shared modal
//! plate ([`crate::plugins::hud::modal_dialog`]), so these are dialogs over
//! the community shell rather than pages inside it — and their contents live
//! in their own trees, `resinfo/ifletterread.txt` (236 ln) and
//! `ifletterwrite.txt` (217 ln), whose rects are plate-local and are
//! transcribed verbatim below.
//!
//! Both trees are the same skeleton: a one-line header field and a body box,
//! each a `com_bg_tile_*` fill behind a `com_blacksquare_` plate, plus three
//! (read) / two (write) `com_button.ddj` buttons on one 88-unit pitch at
//! y=234. Read is SENDER + CONTENTS + Reply/Delete/Close; write is RECEIVER +
//! CONTENTS + Send/Cancel.
//!
//! **No subject and no attachment slot** exist in either tree — v1.188 mail is
//! sender + body (`docs/re/ui/mail-letter-window.md` §3, §9). Nothing here adds
//! either.
//!
//! **Stated deviations (ADR 0009).** A letter that the client itself does not send
//! stays in its window. The original closes it when the receiver is an alias, and
//! the text is gone. A long letter scrolls by the mouse wheel, without a scroll
//! bar. `"`, `'` and `;` go out as they were typed, where the original makes blanks
//! of them. And "Cancel" can be pressed while "Send" has to wait.

use std::time::Duration;

use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::input_focus::{AutoFocus, FocusCause, InputFocus};
use bevy::picking::events::PointerScroll;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::{InteractionDisabled, Overflow, ScrollPosition, UiTargetCamera};
use bevy::ui_widgets::{Activate, Button, TextInput};

use packets::agent::letter::{letter_group, LetterGroupRequest, LetterSendRequest, LONGEST_LETTER};

use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::error_text::{Refusal, Shown, LETTER_NOT_SENT};
use crate::plugins::hud::community::letter_guild::GuildLetter;
use crate::plugins::hud::community::model::{
    CommunityPage, CommunityState, LetterGroup, LetterSubWindow, Receivers,
};
use crate::plugins::hud::community::page::{
    caption, label_static, set_locked, text_font, ROW_PITCH,
};
use crate::plugins::hud::focus::{EnterConsumed, FocusKeys, HudWindow};
use crate::plugins::hud::game_window::{abs_node, spawn_blacksquare, tiles, BLACKSQUARE_PIECE};
use crate::plugins::hud::layer;
use crate::plugins::hud::modal_dialog::spawn_modal_frame;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::scroll_bar::{turn_wheel, Lists};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;

// --- Layout constants (resinfo/ifletterread.txt + ifletterwrite.txt) --------

/// Host rect of both sub-windows (`ifletter.txt` `GDR_LETTER_READ` id 55 and
/// `GDR_LETTER_WRITE` id 51, both `Rect="0,0,439,271"`).
const PLATE_SIZE: (f32, f32) = (439.0, 271.0);

/// `GDR_LETTER_*_BG_1:CIFNormalTile` — the header field's tiled backing.
const HEADER_BG_RECT: (f32, f32, f32, f32) = (16.0, 40.0, 407.0, 59.0);
/// `GDR_LETTER_*_BG_2:CIFNormalTile` — the button strip's tiled backing.
const BUTTONS_BG_RECT: (f32, f32, f32, f32) = (16.0, 224.0, 407.0, 31.0);
/// `GDR_LETTER_*_BG_3` and `_BG_4:CIFNormalTile` — the two inner fields.
const NAME_BG_RECT: (f32, f32, f32, f32) = (98.0, 58.0, 247.0, 17.0);
const BODY_BG_RECT: (f32, f32, f32, f32) = (19.0, 103.0, 402.0, 117.0);
const BG_TILE_B: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";
const BG_TILE_E: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
/// The title, which only the later tree of the same window names:
/// `cumunity_note.2dt`, record 53 in 800, plate-local.
const TITLE_RECT: (f32, f32, f32, f32) = (154.0, 10.0, 120.0, 16.0);
/// `GDR_LETTER_READ_SENDER_STA` / `GDR_LETTER_WRITE_RECEIVER_STA:CIFStatic`,
/// the field caption — the same rect in both trees.
const CAPTION_RECT: (f32, f32, f32, f32) = (31.0, 60.0, 59.0, 15.0);
/// `GDR_LETTER_READ_SENDER:CIFStatic` (`110,60,170,15`) and
/// `GDR_LETTER_WRITE_RECEIVER:CIFEdit` (`110,56,170,20`) — the write side is
/// an edit box, which is why its rect is the taller of the two.
const SENDER_RECT: (f32, f32, f32, f32) = (110.0, 60.0, 170.0, 15.0);
const RECEIVER_RECT: (f32, f32, f32, f32) = (110.0, 56.0, 170.0, 20.0);
/// `GDR_LETTER_*_CONTENTS:CIFEdit`, byte-identical in both trees.
const CONTENTS_RECT: (f32, f32, f32, f32) = (16.0, 100.0, 408.0, 123.0);
/// Both trees put their buttons on one row at y=234 with an 88-unit pitch:
/// read `94/182/270`, write `140/228`. The blocks carry `Rect` w,h = `0,0`,
/// so the size is the art's: `com_button.ddj` is 76x24 (DDS header — the same
/// measurement #597 makes).
const BUTTON_Y: f32 = 234.0;
const BUTTON_SIZE: (f32, f32) = (76.0, 24.0);
const READ_BUTTON_XS: [f32; 3] = [94.0, 182.0, 270.0];
const WRITE_BUTTON_XS: [f32; 2] = [140.0, 228.0];

/// A character's name has at most this many characters.
const LONGEST_NAME: usize = 12;

const LABEL_COLOR: Color = Color::srgb(0.92, 0.92, 0.92);

/// How long "Send" has to wait after a letter [F OpenVSRO, e404152d5].
const SEND_PAUSE: Duration = Duration::from_secs(5);

/// When "Send" can be pressed again, on the clock of the app.
#[derive(Resource, Default)]
pub struct SendPause(pub Duration);

// --- Markers ----------------------------------------------------------------

/// One of the buttons of either sub-window, named after its `GDR_*` block.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum LetterSubButton {
    /// `GDR_LETTER_READ_REPLY_BTN`.
    Reply,
    /// `GDR_LETTER_READ_DELETE_BTN`.
    Delete,
    /// `GDR_LETTER_READ_CLOSE_BTN`.
    Close,
    /// `GDR_LETTER_WRITE_SEND_BTN`.
    Send,
    /// `GDR_LETTER_WRITE_CANCEL_BTN`.
    Cancel,
}

/// Root of whichever sub-window is currently up.
#[derive(Component)]
pub struct LetterSubRoot;

/// The write window's addressee field (`GDR_LETTER_WRITE_RECEIVER`).
#[derive(Component)]
pub struct LetterReceiverInput;

/// The write window's body field (`GDR_LETTER_WRITE_CONTENTS`).
#[derive(Component)]
pub struct LetterContentsInput;

// --- Spawning ---------------------------------------------------------------

/// `GDR_LETTER_*_BLACKSQUARE_1` and `_2:CIFStretchWnd` — the plate of a field,
/// whose ring in both trees runs just outside the field's tiles.
fn field_plate((x, y, w, h): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let ring = BLACKSQUARE_PIECE;
    (x - ring, y - ring, w + 2.0 * ring, h + 2.0 * ring)
}

/// Spawn / despawn the sub-window when [`CommunityState::letter_sub`] changes.
/// One reactive system rather than two hidden trees: the two windows share a
/// rect and are mutually exclusive in the data, so only one can ever be up.
///
/// The windows belong to their page: it takes them with it rather than leave a
/// modal floating over the game, and brings them back as they were
/// [F OpenVSRO, e404152d5].
pub fn apply_letter_sub_window(
    mut state: ResMut<CommunityState>,
    (existing, receiver, contents): (
        Query<Entity, With<LetterSubRoot>>,
        Query<&EditableText, With<LetterReceiverInput>>,
        Query<&EditableText, With<LetterContentsInput>>,
    ),
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    if !state.is_changed() {
        return;
    }
    // Only this window has to know what is typed in it.
    let window = &mut state.bypass_change_detection().letter_sub;
    keep_typed(window, receiver.single().ok(), contents.single().ok());
    for entity in existing.iter() {
        commands.entity(entity).despawn();
    }
    if !state.shows(CommunityPage::Letter) || state.letter_sub == LetterSubWindow::None {
        return;
    }
    let Ok(camera) = cam_query.single() else {
        warn!("letter sub-window: no 2d camera to attach to");
        return;
    };
    let s = hud_scale();
    let font = text_font(&fonts, s);
    let button_style = ImageButtonStyle {
        normal: asset_server.load("media://interface/ifcommon/com_button.ddj"),
        hover: asset_server.load("media://interface/ifcommon/com_button_focus.ddj"),
        press: asset_server.load("media://interface/ifcommon/com_button_press.ddj"),
        disable: asset_server.load("media://interface/ifcommon/com_button_disable.ddj"),
        ..default()
    };
    let line = |rect: (f32, f32, f32, f32), text: &str| {
        label_static(rect, text.to_string(), LABEL_COLOR, Justify::Left, &font, s)
    };

    let mut close_button = None;
    let root = commands
        .spawn((
            LetterSubRoot,
            Name::from("Letter Sub Window"),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            // The player goes on with the game around the letter.
            Pickable::IGNORE,
            layer::QUESTION,
            UiTargetCamera(camera),
        ))
        .with_children(|screen| {
            screen
                .spawn((
                    TabGroup::modal(),
                    Node {
                        width: Val::Px(PLATE_SIZE.0 * s),
                        height: Val::Px(PLATE_SIZE.1 * s),
                        ..default()
                    },
                    Pickable::default(),
                ))
                .with_children(|plate| {
                    spawn_modal_frame(plate, &asset_server, PLATE_SIZE.0, PLATE_SIZE.1, s);
                    for (rect, art) in [
                        (HEADER_BG_RECT, BG_TILE_B),
                        (BUTTONS_BG_RECT, BG_TILE_B),
                        (NAME_BG_RECT, BG_TILE_E),
                        (BODY_BG_RECT, BG_TILE_E),
                    ] {
                        plate.spawn(tiles(&asset_server, rect, s, art));
                    }
                    for field in [NAME_BG_RECT, BODY_BG_RECT] {
                        spawn_blacksquare(plate, &asset_server, field_plate(field), s);
                    }
                    let (key, fallback) = match state.letter_sub {
                        LetterSubWindow::Read { .. } => ("UIIT_STT_LETTER_READ", "Read msg"),
                        _ => ("UIIT_STT_LETTER_LETTERWRITE", "Write message"),
                    };
                    let title = ui_strings.get_or(key, fallback).to_string();
                    let (color, middle) = (Color::WHITE, Justify::Center);
                    plate.spawn(label_static(TITLE_RECT, title, color, middle, &font, s));

                    match &state.letter_sub {
                        LetterSubWindow::None => {}
                        LetterSubWindow::Read { sender, text } => {
                            let from = ui_strings.get_or("UIIT_STT_LETTER_SENDER", "Sender");
                            plate.spawn(line(CAPTION_RECT, from));
                            plate.spawn(line(SENDER_RECT, sender));
                            spawn_contents(plate, text, &font, s);
                        }
                        LetterSubWindow::Write { to, text } => {
                            let addressee = ui_strings.get_or("UIIT_STT_LETTER_ADDRESEE", "To");
                            plate.spawn(line(CAPTION_RECT, addressee));
                            let no_name = match to {
                                Receivers::One(name) => {
                                    let field = EditableText {
                                        max_characters: Some(LONGEST_NAME),
                                        ..EditableText::new(name)
                                    };
                                    let field = spawn_input(
                                        plate,
                                        LetterReceiverInput,
                                        RECEIVER_RECT,
                                        field,
                                        &font,
                                        s,
                                    );
                                    name.is_empty().then_some(field)
                                }
                                Receivers::Many(group, _) => {
                                    let (key, fallback) = match group {
                                        LetterGroup::Guild => {
                                            ("UIIT_MSG_LETTERERR_GUILD", "Guild member")
                                        }
                                        LetterGroup::Union => {
                                            ("UIIT_MSG_LETTERERR_UNION", "Union guild master")
                                        }
                                    };
                                    let group = ui_strings.get_or(key, fallback);
                                    plate.spawn(line(SENDER_RECT, group));
                                    None
                                }
                            };
                            let text = EditableText {
                                max_characters: Some(LONGEST_LETTER),
                                visible_lines: None,
                                allow_newlines: true,
                                ..EditableText::new(text)
                            };
                            let text = spawn_input(
                                plate,
                                LetterContentsInput,
                                CONTENTS_RECT,
                                text,
                                &font,
                                s,
                            );
                            let first = no_name.unwrap_or(text);
                            plate.commands_mut().entity(first).insert(AutoFocus);
                        }
                    }

                    for (button, x, key, fallback) in buttons(&state.letter_sub) {
                        let mut control = plate.spawn((
                            button,
                            Button,
                            Hovered::default(),
                            abs_node((x, BUTTON_Y, BUTTON_SIZE.0, BUTTON_SIZE.1), s),
                            ImageNode {
                                image: button_style.normal.clone(),
                                image_mode: NodeImageMode::Stretch,
                                ..default()
                            },
                            button_style.clone(),
                        ));
                        control.with_children(|b| {
                            b.spawn(caption(
                                ui_strings.get_or(key, fallback),
                                &font,
                                LABEL_COLOR,
                                s,
                            ));
                        });
                        match button {
                            LetterSubButton::Send => control.observe(send_letter),
                            _ => control.observe(leave_letter_window),
                        };
                        if matches!(button, LetterSubButton::Close | LetterSubButton::Cancel) {
                            close_button = Some(control.id());
                        }
                    }
                });
        })
        .id();
    if let Some(close_button) = close_button {
        commands.entity(root).insert(HudWindow { close_button });
    }
}

/// Puts what stands in the fields into the letter that is being written. One to
/// the guild has no field for the name.
fn keep_typed(
    window: &mut LetterSubWindow,
    receiver: Option<&EditableText>,
    contents: Option<&EditableText>,
) {
    let LetterSubWindow::Write { to, text } = window else {
        return;
    };
    if let (Receivers::One(name), Some(field)) = (to, receiver) {
        *name = field.value().to_string();
    }
    if let Some(field) = contents {
        *text = field.value().to_string();
    }
}

/// What stands in a field keeps off its plate.
fn field_node(rect: (f32, f32, f32, f32), s: f32) -> Node {
    Node {
        padding: UiRect::all(Val::Px(2.0 * s)),
        ..abs_node(rect, s)
    }
}

/// The text of the read window.
fn spawn_contents(plate: &mut ChildSpawnerCommands, text: &str, font: &TextFont, s: f32) {
    plate
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..field_node(CONTENTS_RECT, s)
            },
            ScrollPosition::default(),
        ))
        // A notch of the wheel moves the letter by one row of a list.
        .observe(move |mut wheel: On<PointerScroll>, mut boxes: Lists| {
            turn_wheel(&mut wheel, &mut boxes, ROW_PITCH * s);
        })
        .with_children(|contents| {
            contents.spawn((
                Text::new(text.to_string()),
                font.clone(),
                TextColor(LABEL_COLOR),
                TextLayout::new(Justify::Left, LineBreak::WordOrCharacter),
                Node {
                    flex_shrink: 0.0,
                    ..default()
                },
                Pickable::IGNORE,
            ));
        });
}

/// One editable field of a window in which something is written.
pub(super) fn spawn_input(
    plate: &mut ChildSpawnerCommands,
    marker: impl Component,
    rect: (f32, f32, f32, f32),
    text: EditableText,
    font: &TextFont,
    s: f32,
) -> Entity {
    plate
        .spawn((
            marker,
            TextInput,
            text,
            // Tab goes from field to field, and a click into one keeps the focus.
            TabIndex(0),
            field_node(rect, s),
            font.clone(),
            TextColor(Color::WHITE),
            TextLayout::justify(Justify::Left),
            TextCursorStyle {
                color: Color::WHITE,
                ..default()
            },
        ))
        .id()
}

/// The buttons a sub-window declares, left to right, with their `Text` keys.
fn buttons(window: &LetterSubWindow) -> Vec<(LetterSubButton, f32, &'static str, &'static str)> {
    match window {
        LetterSubWindow::Write { .. } => vec![
            (
                LetterSubButton::Send,
                WRITE_BUTTON_XS[0],
                "UIIT_CTL_LETTER_SEND",
                "Send",
            ),
            (
                LetterSubButton::Cancel,
                WRITE_BUTTON_XS[1],
                "UIIS_CTL_CANCEL",
                "Cancel",
            ),
        ],
        _ => vec![
            (
                LetterSubButton::Reply,
                READ_BUTTON_XS[0],
                "UIIT_CTL_LETTER_REPLYLETTER",
                "Reply",
            ),
            (
                LetterSubButton::Delete,
                READ_BUTTON_XS[1],
                "UIIT_CTL_LETTER_DELETE",
                "Delete",
            ),
            (
                LetterSubButton::Close,
                READ_BUTTON_XS[2],
                "UIIT_CTL_LETTER_WINDOWSCLOSE",
                "Close",
            ),
        ],
    }
}

// --- Behavior ---------------------------------------------------------------

/// Every button but Send leaves its window, whatever comes next.
fn leave_letter_window(
    activate: On<Activate>,
    buttons: Query<&LetterSubButton>,
    mut state: ResMut<CommunityState>,
    mut pending: ResMut<PendingPetition>,
) {
    let window = std::mem::take(&mut state.letter_sub);
    match (buttons.get(activate.entity), window) {
        (Ok(LetterSubButton::Reply), LetterSubWindow::Read { sender, .. }) => {
            state.letter_sub = LetterSubWindow::Write {
                to: Receivers::One(sender),
                text: String::new(),
            };
        }
        (Ok(LetterSubButton::Delete), _) => pending.0 = Some(Question::DeleteLetter),
        _ => {}
    }
}

/// "Send" cannot be pressed before [`SendPause`] is over.
pub fn lock_send(
    pause: Res<SendPause>,
    time: Res<Time>,
    buttons: Query<(Entity, &LetterSubButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let locks = time.elapsed() < pause.0;
    for (button, name, locked) in &buttons {
        if *name == LetterSubButton::Send && locks != locked {
            set_locked(&mut commands, button, locks);
        }
    }
}

/// "Send". The window does not wait for the answer. After a letter to a group its
/// list is open again, with no name ticked [F OpenVSRO, e404152d5].
fn send_letter(
    _: On<Activate>,
    receiver: Query<&EditableText, With<LetterReceiverInput>>,
    contents: Query<&EditableText, With<LetterContentsInput>>,
    (tables, time): (Res<Tables>, Res<Time>),
    (mut log, mut toasts): (ResMut<SystemMessageLog>, MessageWriter<ShowToast>),
    (mut state, mut guild_letter, mut pause): (
        ResMut<CommunityState>,
        ResMut<GuildLetter>,
        ResMut<SendPause>,
    ),
    out: NetOut,
) {
    let mut window = state.letter_sub.clone();
    keep_typed(&mut window, receiver.single().ok(), contents.single().ok());
    let LetterSubWindow::Write { to, text } = window else {
        return;
    };
    if let Some((shown, key, fallback)) = refusal(&to, &text) {
        let said = tables.ui_strings.get_message_or(key, fallback);
        if shown == Shown::Line {
            log.tell(said);
        } else {
            toasts.write(ShowToast::new(ToastKind::Warning, said));
        }
        return;
    }
    match to {
        Receivers::One(receiver) => {
            out.send(LetterSendRequest { receiver, text });
        }
        Receivers::Many(group, receivers) => {
            let kind = match group {
                LetterGroup::Guild => letter_group::GUILD,
                LetterGroup::Union => letter_group::UNION,
            };
            out.send(LetterGroupRequest {
                kind,
                receivers,
                text,
            });
            guild_letter.0 = Some((group, default()));
        }
    }
    pause.0 = time.elapsed() + SEND_PAUSE;
    state.letter_sub = LetterSubWindow::None;
}

/// Why the client does not send a letter: where the original says it, the
/// textuisystem key and the English text (L2753-2754, L3110)
/// [F OpenVSRO, e404152d5]. The last one is the server's own answer: the field
/// counts characters and the server bytes, and by then the text would be gone.
fn refusal(to: &Receivers, text: &str) -> Option<(Shown, &'static str, &'static str)> {
    let name = match to {
        Receivers::One(name) => Some(name),
        Receivers::Many(..) => None,
    };
    if name.is_some_and(|name| name.is_empty()) {
        let key = "UIIT_MSG_LETTERERR_IDWRITE";
        Some((Shown::Notice, key, "Enter the ID"))
    } else if text.is_empty() {
        let key = "UIIT_MSG_LETTERERR_MESSAGEWRITE";
        Some((Shown::Notice, key, "Write the note"))
    } else if name.is_some_and(|name| name.starts_with('*')) {
        let alias = "You cannot send a message to an alias as a target.";
        Some((Shown::Line, "UIIT_MSG_MEMO_NOTUSE_JOB", alias))
    } else if text.len() > LONGEST_LETTER {
        let row = Refusal::Letter(LETTER_NOT_SENT).row()?;
        Some((row.shown, row.key, row.fallback))
    } else {
        None
    }
}

/// Enter goes from the receiver on to the text [F OpenVSRO, e404152d5]. In the
/// text it breaks the line, which the field does itself. Neither press may reach
/// the chat or a question that came up meanwhile.
pub fn handle_letter_enter(
    keys: FocusKeys,
    receivers: Query<(), With<LetterReceiverInput>>,
    contents: Query<Entity, With<LetterContentsInput>>,
    mut focus: ResMut<InputFocus>,
    mut consumed: ResMut<EnterConsumed>,
) {
    let (Some(field), Ok(contents)) = (focus.get(), contents.single()) else {
        return;
    };
    let in_name = receivers.contains(field);
    if !(in_name || field == contents) || !keys.enter() {
        return;
    }
    consumed.claim();
    if in_name {
        focus.set(contents, FocusCause::Navigated);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};

    /// Every transcribed rect stays inside the `0,0,439,271` host both trees
    /// declare — a rect past it would mean a bad transcription.
    #[test]
    fn every_rect_fits_the_authored_host() {
        let mut boxes = vec![
            HEADER_BG_RECT,
            BUTTONS_BG_RECT,
            NAME_BG_RECT,
            BODY_BG_RECT,
            field_plate(NAME_BG_RECT),
            field_plate(BODY_BG_RECT),
            CAPTION_RECT,
            SENDER_RECT,
            RECEIVER_RECT,
            CONTENTS_RECT,
        ];
        for x in READ_BUTTON_XS.iter().chain(WRITE_BUTTON_XS.iter()) {
            boxes.push((*x, BUTTON_Y, BUTTON_SIZE.0, BUTTON_SIZE.1));
        }
        for (x, y, w, h) in boxes {
            assert!(
                x + w <= PLATE_SIZE.0,
                "rect {x},{y},{w},{h} overflows width"
            );
            assert!(
                y + h <= PLATE_SIZE.1,
                "rect {x},{y},{w},{h} overflows height"
            );
        }
    }

    /// Both trees put their buttons on one row with the same 88-unit pitch.
    #[test]
    fn both_button_rows_keep_the_vanilla_pitch() {
        for pair in READ_BUTTON_XS.windows(2) {
            assert_eq!(pair[1] - pair[0], 88.0);
        }
        assert_eq!(WRITE_BUTTON_XS[1] - WRITE_BUTTON_XS[0], 88.0);
        assert_eq!(BUTTON_SIZE, (76.0, 24.0), "com_button.ddj is 76x24");
    }

    fn read_window() -> LetterSubWindow {
        LetterSubWindow::Read {
            sender: "Rina".into(),
            text: "See you at the gate.".into(),
        }
    }

    fn write_window(receiver: &str) -> LetterSubWindow {
        LetterSubWindow::Write {
            to: Receivers::One(receiver.into()),
            text: String::new(),
        }
    }

    fn window_to_many(group: LetterGroup) -> LetterSubWindow {
        LetterSubWindow::Write {
            to: Receivers::Many(group, vec!["Abel".into(), "Rina".into()]),
            text: String::new(),
        }
    }

    /// Each window has the buttons its tree declares, and none of them is for a
    /// subject or an attachment.
    #[test]
    fn each_sub_window_has_the_buttons_of_its_tree() {
        let names = |window| buttons(&window).into_iter().map(|(button, ..)| button);
        assert_eq!(
            names(write_window("")).collect::<Vec<_>>(),
            [LetterSubButton::Send, LetterSubButton::Cancel],
            "ifletterwrite.txt declares exactly Send + Cancel"
        );
        assert_eq!(
            names(read_window()).collect::<Vec<_>>(),
            [
                LetterSubButton::Reply,
                LetterSubButton::Delete,
                LetterSubButton::Close
            ],
            "ifletterread.txt declares exactly Reply + Delete + Close"
        );
    }

    /// The sub-window over the open shell, with a connection to the agent server.
    fn letter_app(window: LetterSubWindow) -> App {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<InputFocus>()
        .init_resource::<EnterConsumed>()
        .init_resource::<PendingPetition>()
        .init_resource::<GuildLetter>()
        .init_resource::<SendPause>()
        .init_resource::<Time>()
        .init_resource::<SystemMessageLog>()
        .add_message::<ShowToast>()
        .init_resource::<crate::plugins::textdata::Tables>()
        .insert_resource(FontAssets {
            one: Handle::default(),
            two: Handle::default(),
            three: Handle::default(),
            nine: Handle::default(),
        })
        .insert_resource(CommunityState {
            open: true,
            page: CommunityPage::Letter,
            letter_sub: window,
        })
        .add_systems(
            Update,
            (handle_letter_enter, apply_letter_sub_window, lock_send).chain(),
        );
        app.world_mut().spawn(Camera2d);
        app.world_mut().spawn((connection, AgentConnection));
        app.update();
        app
    }

    fn window(app: &App) -> &LetterSubWindow {
        &app.world().resource::<CommunityState>().letter_sub
    }

    fn sent(app: &mut App) -> Vec<(u16, Vec<u8>)> {
        let mut connections = app.world_mut().query::<&SilkroadConnection>();
        connections.single(app.world()).unwrap().queued()
    }

    /// One field of the write window and what stands in it.
    fn field<M: Component>(app: &mut App) -> (Entity, String) {
        let mut fields = app
            .world_mut()
            .query_filtered::<(Entity, &EditableText), With<M>>();
        let (entity, text) = fields.single(app.world()).unwrap();
        (entity, text.value().to_string())
    }

    fn fill<M: Component>(app: &mut App, text: &str) {
        let (entity, _) = field::<M>(app);
        app.world_mut()
            .entity_mut(entity)
            .insert(EditableText::new(text));
    }

    /// Presses a button of the window, through the event the mouse sends.
    fn press(app: &mut App, button: LetterSubButton) {
        let mut buttons = app.world_mut().query::<(Entity, &LetterSubButton)>();
        let entity = buttons
            .iter(app.world())
            .find(|(_, other)| **other == button)
            .map(|(entity, _)| entity)
            .expect("the window has the button");
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    /// An answer has its receiver already, so the typing starts with the text; a
    /// new letter starts with the receiver.
    #[test]
    fn the_typing_starts_with_the_first_empty_field() {
        let mut app = letter_app(read_window());
        press(&mut app, LetterSubButton::Reply);
        assert_eq!(field::<LetterReceiverInput>(&mut app).1, "Rina");
        let (contents, _) = field::<LetterContentsInput>(&mut app);
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(contents));

        let mut app = letter_app(write_window(""));
        let (receiver, _) = field::<LetterReceiverInput>(&mut app);
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(receiver));
    }

    /// "Delete" only asks, and the box is not under the letter it asks about.
    #[test]
    fn deleting_the_letter_one_reads_asks_first() {
        let mut app = letter_app(read_window());
        press(&mut app, LetterSubButton::Delete);
        assert!(matches!(
            app.world().resource::<PendingPetition>().0,
            Some(Question::DeleteLetter)
        ));
        assert_eq!(window(&app), &LetterSubWindow::None);
        assert!(sent(&mut app).is_empty());
    }

    /// What the client can tell by itself it says where the original does, and what
    /// was typed stays. Any other letter goes out, and its window with it.
    #[test]
    fn a_letter_goes_out_or_stays_in_its_window() {
        let long: &str = &"é".repeat(LONGEST_LETTER / 2 + 1);
        let alias = "You cannot send a message to an alias as a target.";
        for (receiver, text, shown, said) in [
            ("", "Hi", Shown::Notice, "Enter the ID"),
            ("Rina", "", Shown::Notice, "Write the note"),
            ("*Rina", "Hi", Shown::Line, alias),
            ("Rina", long, Shown::Notice, "Failed to send the note"),
        ] {
            let mut app = letter_app(write_window(""));
            fill::<LetterReceiverInput>(&mut app, receiver);
            fill::<LetterContentsInput>(&mut app, text);
            press(&mut app, LetterSubButton::Send);
            let mut notices = app.world_mut().resource_mut::<Messages<ShowToast>>();
            let notices = notices.drain().map(|notice| (Shown::Notice, notice.text));
            let mut told: Vec<_> = notices.collect();
            let log = app.world().resource::<SystemMessageLog>();
            told.extend(log.iter().map(|line| (Shown::Line, line.text.clone())));
            assert_eq!(told, [(shown, said.to_string())]);
            assert!(sent(&mut app).is_empty(), "{said}");
            assert_eq!(field::<LetterContentsInput>(&mut app).1, text);
        }
        let rina = Receivers::One("Rina".into());
        assert_eq!(refusal(&rina, &"a".repeat(LONGEST_LETTER)), None);

        let mut app = letter_app(write_window("Rina"));
        fill::<LetterContentsInput>(&mut app, "Hi");
        press(&mut app, LetterSubButton::Send);
        assert_eq!(sent(&mut app), [(0x7309, b"\x04\0Rina\x02\0Hi".to_vec())]);
        assert_eq!(window(&app), &LetterSubWindow::None);
    }

    /// A letter to a group is one letter with the names in it, and like any other it
    /// needs a text. After it the group can be ticked anew.
    #[test]
    fn a_letter_to_many_goes_out_once() {
        for (group, kind) in [(LetterGroup::Guild, 1), (LetterGroup::Union, 2)] {
            let mut app = letter_app(window_to_many(group));
            press(&mut app, LetterSubButton::Send);
            assert!(sent(&mut app).is_empty());
            assert_eq!(app.world().resource::<GuildLetter>().0, None);
            fill::<LetterContentsInput>(&mut app, "Hi");
            press(&mut app, LetterSubButton::Send);
            let letter = [&[kind][..], b"\x02\x04\0Abel\x04\0Rina\x02\0Hi"].concat();
            assert_eq!(sent(&mut app), [(0x730C, letter)]);
            assert_eq!(window(&app), &LetterSubWindow::None);
            let list = &app.world().resource::<GuildLetter>().0;
            assert_eq!(list, &Some((group, default())));
        }
    }

    /// "Send" waits for five seconds after a letter, in whichever window it stands.
    #[test]
    fn the_next_letter_has_to_wait() {
        let mut app = letter_app(write_window("Rina"));
        let locked = |app: &mut App| {
            let mut buttons = app
                .world_mut()
                .query::<(&LetterSubButton, Has<InteractionDisabled>)>();
            let mut buttons = buttons.iter(app.world());
            let send = buttons.find(|(name, _)| **name == LetterSubButton::Send);
            send.unwrap().1
        };
        assert!(!locked(&mut app));
        fill::<LetterContentsInput>(&mut app, "Hi");
        press(&mut app, LetterSubButton::Send);
        app.world_mut().resource_mut::<CommunityState>().letter_sub = write_window("Devi");
        for (wait, locks) in [(0, true), (4, true), (1, false)] {
            let wait = Duration::from_secs(wait);
            app.world_mut().resource_mut::<Time>().advance_by(wait);
            app.update();
            assert_eq!(locked(&mut app), locks);
        }
    }

    /// The window goes with its page and comes back with it, and what was typed
    /// is still there.
    #[test]
    fn a_letter_waits_while_its_page_is_away() {
        let ways: [fn(&mut CommunityState); 2] = [
            |state| state.open = false,
            |state| state.page = CommunityPage::Friend,
        ];
        for leave in ways {
            for open in [write_window(""), window_to_many(LetterGroup::Guild)] {
                let names_one = open == write_window("");
                let mut app = letter_app(open);
                if names_one {
                    fill::<LetterReceiverInput>(&mut app, "Rina");
                }
                fill::<LetterContentsInput>(&mut app, "Hi");
                leave(&mut app.world_mut().resource_mut::<CommunityState>());
                app.update();
                let mut roots = app.world_mut().query::<&LetterSubRoot>();
                assert_eq!(roots.iter(app.world()).count(), 0);
                let mut state = app.world_mut().resource_mut::<CommunityState>();
                state.open = true;
                state.page = CommunityPage::Letter;
                app.update();
                if names_one {
                    assert_eq!(field::<LetterReceiverInput>(&mut app).1, "Rina");
                }
                assert_eq!(field::<LetterContentsInput>(&mut app).1, "Hi");
            }
        }
    }

    /// Enter goes from the receiver to the text and stays there. The chat gets
    /// neither press, and it gets the one that no field has.
    #[test]
    fn an_enter_in_a_letter_is_not_for_the_chat() {
        let enter = |app: &mut App| {
            let mut keys = ButtonInput::default();
            keys.press(KeyCode::Enter);
            app.insert_resource(keys)
                .insert_resource(EnterConsumed(false))
                .update();
            app.world().resource::<EnterConsumed>().0
        };
        for open in [write_window(""), window_to_many(LetterGroup::Guild)] {
            let mut app = letter_app(open);
            let (contents, _) = field::<LetterContentsInput>(&mut app);
            for _ in 0..2 {
                assert!(enter(&mut app));
                assert_eq!(app.world().resource::<InputFocus>().get(), Some(contents));
            }
            app.world_mut().resource_mut::<InputFocus>().clear();
            assert!(!enter(&mut app));
        }
    }

    /// Escape presses the button that `HudWindow` names.
    #[test]
    fn escape_closes_either_window() {
        for open in [read_window(), write_window("Rina")] {
            let mut app = letter_app(open);
            let mut roots = app.world_mut().query::<&HudWindow>();
            let entity = roots.single(app.world()).unwrap().close_button;
            app.world_mut().trigger(Activate { entity });
            app.update();
            assert_eq!(window(&app), &LetterSubWindow::None);
            assert!(app.world().resource::<PendingPetition>().0.is_none());
            assert_eq!(roots.iter(app.world()).count(), 0);
        }
    }
}
