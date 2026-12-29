//! The box in which the owner words the stall's title and its greeting.
//!
//! It is the game's `MsgBoxInsertMsg`. A stall opens with the title confirmed in
//! it. The window shows a later text once the server has taken it (`owner.rs`);
//! a stall that is on sale keeps its title.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use packets::agent::stall::StallUpdateRequest;

use crate::assets::resinfo::interface_text::Value;
use crate::net::out::NetOut;
use crate::plugins::hud::message_box::{change, MessageBoxes};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::stall::model::StallState;
use crate::plugins::hud::stall::owner::{default_stall_title, OpenStallCommand};

const SECTION: &str = "MsgBoxInsertMsg";

// The controls of the section, by their `ID`.
const QUESTION: i32 = 10;
const FIELD_FRAME: i32 = 11;
const FIELD_GROUND: i32 = 12;
const FIELD: i32 = 15;
const OK: i32 = 205;
const CANCEL: i32 = 206;
const SHOWN: [i32; 6] = [QUESTION, FIELD_FRAME, FIELD_GROUND, FIELD, OK, CANCEL];

/// The box as it asks for one of the texts.
struct Question {
    words: (&'static str, &'static str),
    size: (f32, f32),
    /// In characters.
    longest: usize,
    /// The controls that do not lie where the file has them.
    moved: &'static [(i32, [i32; 4])],
}

// The game moves the controls itself [F OpenVSRO, e404152d5: `CIFStall`].
const TITLE: Question = Question {
    words: ("UIIT_STT_INSERT_STALL_NAME", "Enter the name of the stall."),
    size: (280.0, 144.0),
    longest: 40,
    moved: &[
        (QUESTION, [27, 47, 225, 14]),
        (FIELD_FRAME, [11, 68, 257, 25]),
        (FIELD_GROUND, [15, 72, 249, 17]),
        (FIELD, [18, 70, 243, 20]),
        (OK, [55, 104, 76, 24]),
        (CANCEL, [143, 104, 76, 24]),
    ],
};
const GREETING: Question = Question {
    words: (
        "UIIT_STT_INSERT_OWNER_MESSAGE",
        "Enter the owner's greeting for the stall.",
    ),
    size: (420.0, 144.0),
    longest: 64,
    moved: &[
        (FIELD_GROUND, [13, 70, 392, 20]),
        (FIELD, [16, 68, 386, 20]),
    ],
};

/// In bytes, for the title and for the greeting [F OpenVSRO, 3fd41c714]. A
/// letter can take more than one.
const LONGEST: usize = 64;

/// `[%s]'s stall.`, with the owner's name in it.
const DEFAULT_TITLE: (&str, &str) = ("UIIT_STT_STALL_DEFAULT_TITLE", "[%s]'s stall.");

/// The texts the owner words. The two of an open stall are on their buttons in
/// the window.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StallText {
    /// The title of a stall that is not open yet.
    Opening,
    Title,
    Greeting,
}

/// The text the box asks for, while it is open.
#[derive(Resource, Default, Debug)]
pub struct StallWording(pub Option<StallText>);

#[derive(Component)]
pub struct WordingBox;

#[derive(Component)]
struct WordingField;

/// Spawns and despawns the box to match [`StallWording`]; it goes with the stall
/// whose text it asks for. A box that should be up but is not is tried again
/// each frame: on its first opening the player's file may still be loading.
pub fn sync_wording_box(
    mut wording: ResMut<StallWording>,
    stall: Res<StallState>,
    vitals: Res<PlayerVitals>,
    open: Query<Entity, With<WordingBox>>,
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
) {
    if wording
        .0
        .is_some_and(|text| (text == StallText::Opening) == stall.owner)
    {
        wording.0 = None;
    }
    if wording.is_changed() {
        for entity in &open {
            boxes.commands.entity(entity).despawn();
        }
    } else if !open.is_empty() {
        return;
    }
    let Some(text) = wording.0 else {
        return;
    };
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    let (question, current) = match text {
        StallText::Opening => {
            let title = default_stall_title(&boxes.word(DEFAULT_TITLE), &vitals.name);
            (TITLE, title)
        }
        StallText::Title => (TITLE, stall.title.clone()),
        StallText::Greeting => (GREETING, stall.greeting.clone()),
    };
    let root = (WordingBox, Name::from("Stall Wording"));
    let title = ("UIIT_STT_INPUT_BOX", "Input window");
    let Some(asked) = boxes.open(root, question.size, title) else {
        return;
    };

    for &(id, [x, y, width, height]) in question.moved {
        let place = Value::Rect {
            x,
            y,
            width,
            height,
        };
        change(&mut controls, id, "Rect", place);
    }
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    let words = boxes.word(question.words);
    boxes.write(&drawn, QUESTION, words);
    let [line, ok, cancel] = [FIELD, OK, CANCEL].map(|id| drawn.by_id[&id]);
    boxes.button(ok, "ifcommon/com_button").observe(on_confirm);
    boxes
        .button(cancel, "ifcommon/com_button")
        .observe(on_cancel);
    boxes.answers(&asked, ok, cancel);
    let mut field = boxes.field(line, &current, question.longest, Justify::Left);
    let field = field.insert(WordingField).id();
    focus.set(field, FocusCause::Navigated);
}

pub fn on_text_button(
    activate: On<Activate>,
    buttons: Query<&StallText>,
    mut wording: ResMut<StallWording>,
) {
    if let Ok(text) = buttons.get(activate.entity) {
        wording.0 = Some(*text);
    }
}

/// A text the server would not take leaves the box open.
fn on_confirm(
    _: On<Activate>,
    fields: Query<(Entity, &EditableText), With<WordingField>>,
    mut wording: ResMut<StallWording>,
    mut openings: MessageWriter<OpenStallCommand>,
    out: NetOut,
    mut focus: ResMut<InputFocus>,
) {
    let (Some(text), Ok((field, typed))) = (wording.0, fields.single()) else {
        return;
    };
    let words = typed.value().to_string();
    if words.len() > LONGEST || (words.is_empty() && text != StallText::Greeting) {
        // The click on the button took the keys away from the field.
        focus.set(field, FocusCause::Navigated);
        return;
    }
    match text {
        StallText::Opening => {
            openings.write(OpenStallCommand { title: Some(words) });
        }
        StallText::Title => {
            out.send(StallUpdateRequest::Title { title: words });
        }
        StallText::Greeting => {
            out.send(StallUpdateRequest::Note { note: words });
        }
    }
    wording.0 = None;
}

fn on_cancel(_: On<Activate>, mut wording: ResMut<StallWording>) {
    wording.0 = None;
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::error_text::Refusal;
    use crate::plugins::hud::alchemy::model::AlchemyState;
    use crate::plugins::hud::focus::HudDialog;
    use crate::plugins::hud::message_box::testing::{box_app, file_comes};
    use crate::plugins::hud::stall::owner::{on_open_stall_command, RequestedStallTitle};
    use crate::plugins::hud::toast::ShowToast;

    /// The box opens with the text the stall has, or with the name of the
    /// player for a stall that is yet to open. On an empty title and on
    /// more than 64 bytes, which 33 letters can be, it stays open, and what is
    /// typed goes into the field again.
    #[test]
    fn the_owner_words_the_stall() {
        let umlauts = "\u{e4}".repeat(32) + "!";
        let cases: [(StallText, &str, Option<(u16, &[u8])>); 7] = [
            (StallText::Opening, "Arms", Some((0x70B1, b"\x04\0Arms"))),
            (
                StallText::Title,
                "Arms 2",
                Some((0x70BA, b"\x07\x06\0Arms 2")),
            ),
            (
                StallText::Greeting,
                "Hail!",
                Some((0x70BA, b"\x06\x05\0Hail!")),
            ),
            (StallText::Greeting, "", Some((0x70BA, b"\x06\0\0"))),
            (StallText::Opening, "", None),
            (StallText::Title, "", None),
            (StallText::Title, &umlauts, None),
        ];
        for (text, words, sent) in cases {
            let case = format!("{text:?} {words:?}");
            let (connection, _peer) = SilkroadConnection::loopback();
            let mut app = box_app();
            app.init_resource::<StallWording>()
                .init_resource::<StallState>()
                .init_resource::<RequestedStallTitle>()
                .init_resource::<AlchemyState>()
                .insert_resource(PlayerVitals {
                    name: "Bo".into(),
                    ..default()
                })
                .add_message::<OpenStallCommand>()
                .add_message::<Refusal>()
                .add_message::<ShowToast>()
                .add_systems(Update, (on_open_stall_command, sync_wording_box).chain());
            let world = app.world_mut();
            world.spawn((connection, AgentConnection));
            let current = match text {
                StallText::Opening => "[Bo]'s stall.",
                StallText::Title => "Arms",
                StallText::Greeting => "Hail",
            };
            if text == StallText::Opening {
                world.write_message(OpenStallCommand { title: None });
            } else {
                world.insert_resource(StallWording(Some(text)));
                world.insert_resource(StallState {
                    open: true,
                    owner: true,
                    title: "Arms".into(),
                    greeting: "Hail".into(),
                    ..default()
                });
            }
            app.update();
            file_comes(&mut app, SECTION, SHOWN);

            let world = app.world_mut();
            let mut fields =
                world.query_filtered::<(Entity, &mut EditableText), With<WordingField>>();
            let (field, mut typed) = fields.single_mut(world).expect("one field");
            assert_eq!(typed.value().to_string(), current, "{case}");
            *typed = EditableText::new(words);
            assert_eq!(world.resource::<InputFocus>().get(), Some(field));
            let mut boxes = world.query::<&HudDialog>();
            let entity = boxes.single(world).expect("one box").confirm_button;
            world.resource_mut::<InputFocus>().clear();
            world.trigger(Activate { entity });
            app.update();

            let world = app.world_mut();
            let keys = world.resource::<InputFocus>().get();
            assert_eq!(keys, sent.is_none().then_some(field), "{case}");
            let mut servers = world.query::<&SilkroadConnection>();
            let queued = servers.single(world).expect("one server").queued();
            let expected = sent.map(|(opcode, body)| (opcode, body.to_vec()));
            assert_eq!(queued, Vec::from_iter(expected), "{case}");
            let open = boxes.iter(world).count();
            assert_eq!(open, usize::from(sent.is_none()), "{case}");
        }
    }
}
