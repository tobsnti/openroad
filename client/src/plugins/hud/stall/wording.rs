//! The box in which the owner words the stall's title and its greeting.
//!
//! It is the game's `MsgBoxInsertMsg`, whose question is the greeting's unless
//! the game sets another one. The window shows the new text once the server has
//! taken it (`owner.rs`); a stall that is on sale keeps its title.

use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use packets::agent::stall::StallUpdateRequest;

use crate::assets::resinfo::interface_text::layout::{MissingRect, WindowResinfo};
use crate::assets::resinfo::interface_text::InterfaceText;
use crate::net::out::NetOut;
use crate::plugins::hud::input_box::{Asked, InputBoxLayout, InputBoxes};
use crate::plugins::hud::modal_dialog::MODAL_BOTTOM;
use crate::plugins::hud::stall::model::StallState;

/// The player's own copy of the original's message-box layouts.
const RESINFO: &str = "media://resinfo/ifmessagebox.txt";
/// How the warning names this box when its rects cannot be read.
const WINDOW: &str = "stall title and greeting";

/// In bytes, for the title and for the greeting [F OpenVSRO, 3fd41c714].
const LONGEST: usize = 64;

/// One of the two texts the owner words, on its button in the window.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StallText {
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

/// The box as the player's file lays it out. The file states no plate: it is
/// as wide as the question and ends below the buttons.
fn layout_in(file: &InterfaceText) -> Result<InputBoxLayout, MissingRect> {
    const LINE: f32 = 14.0;
    let rect = |name: &str| file.rect("MsgBoxInsertMsg", name);
    let question = rect("GDR_MB_INSERT_MSG_TITLE")?;
    let ground = rect("GDR_MB_INSERT_MSG_EDIT_BG")?;
    let confirm = rect("GDR_MB_INSERT_MSG_BTN_OK")?;
    let (x, y, w, h) = ground;
    Ok(InputBoxLayout {
        plate: (
            question.0 + question.2,
            confirm.1 + confirm.3 + MODAL_BOTTOM,
        ),
        question,
        frame: rect("GDR_MB_INSERT_MSG_EDIT_FRAME")?,
        field_ground: ground,
        // **Ours**: one line in the middle of its ground. The file has the field
        // outside its own frame, and the game moves it.
        field: (x + 3.0, y + (h - LINE) / 2.0, w - 6.0, LINE),
        confirm,
        cancel: rect("GDR_MB_INSERT_MSG_BTN_CANC")?,
    })
}

/// Spawns and despawns the box to match [`StallWording`]; it closes with the
/// stall. A box that should be up but is not is tried again each frame: on its
/// first opening the player's file may still be loading.
pub fn sync_wording_box(
    mut wording: ResMut<StallWording>,
    stall: Res<StallState>,
    mut resinfo: WindowResinfo,
    boxes: InputBoxes,
    open: Query<Entity, With<WordingBox>>,
    mut commands: Commands,
) {
    if !stall.open && wording.0.is_some() {
        wording.0 = None;
    }
    if wording.is_changed() {
        for entity in &open {
            commands.entity(entity).despawn();
        }
    } else if !open.is_empty() {
        return;
    }
    let Some(text) = wording.0 else {
        return;
    };
    let Some(layout) = resinfo.read(WINDOW, RESINFO, layout_in) else {
        return;
    };
    let (question, current) = match text {
        StallText::Title => (
            ("UIIT_STT_INSERT_STALL_NAME", "Enter the name of the stall."),
            &stall.title,
        ),
        StallText::Greeting => (
            (
                "UIIT_STT_INSERT_OWNER_MESSAGE",
                "Enter the owner's greeting for the stall.",
            ),
            &stall.greeting,
        ),
    };
    let asked = Asked {
        question,
        text: current,
        longest: LONGEST,
    };
    let root = (WordingBox, Name::from("Stall Wording"));
    if let Some([confirm, cancel]) = boxes.spawn(&mut commands, &layout, asked, root, WordingField)
    {
        commands.entity(confirm).observe(on_confirm);
        commands.entity(cancel).observe(on_cancel);
    }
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
    fields: Query<&EditableText, With<WordingField>>,
    mut wording: ResMut<StallWording>,
    out: NetOut,
) {
    let (Some(text), Ok(field)) = (wording.0, fields.single()) else {
        return;
    };
    let words = field.value().to_string();
    if words.len() > LONGEST || (text == StallText::Title && words.is_empty()) {
        return;
    }
    out.send(match text {
        StallText::Title => StallUpdateRequest::Title { title: words },
        StallText::Greeting => StallUpdateRequest::Note { note: words },
    });
    wording.0 = None;
}

fn on_cancel(_: On<Activate>, mut wording: ResMut<StallWording>) {
    wording.0 = None;
}

#[cfg(test)]
mod test {
    use bevy::ui_widgets::ButtonPlugin;

    use super::*;
    use crate::assets::resinfo::interface_text::InterfaceTextAsset;
    use crate::assets::FontAssets;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::focus::HudDialog;
    use crate::plugins::hud::window_smoke::{click, type_text, typing_app};
    use crate::plugins::textdata::Tables;

    /// The box in the player's `ifmessagebox.txt`, the rects alone.
    fn file() -> InterfaceText {
        let blocks = [
            ("TITLE:CIFStatic", "0,48,420,12"),
            ("EDIT_FRAME:CIFFrame", "9,66,400,28"),
            ("EDIT_BG:CIFNormalTile", "13,70,396,24"),
            ("BTN_OK:CIFButton", "128,104,76,24"),
            ("BTN_CANC:CIFButton", "216,104,76,24"),
        ]
        .map(|(name, rect)| format!("GDR_MB_INSERT_MSG_{name}\n{{\nRect=RECT,\"{rect}\"\n}}\n"));
        let section = format!(
            "Section = MsgBoxInsertMsg,\"0,0,0,0\",\"0\"\n{{\n{}}}",
            blocks.concat()
        );
        InterfaceText::from(section.lines().map(str::to_string).collect::<Vec<_>>())
    }

    #[test]
    fn the_buttons_are_in_the_middle_of_the_plate_and_the_field_is_on_its_ground() {
        let layout = layout_in(&file()).expect("every rect");
        assert_eq!(layout.plate, (420.0, 144.0));
        let (left, right) = (layout.confirm.0, layout.cancel.0 + layout.cancel.2);
        assert_eq!(left, layout.plate.0 - right);
        assert_eq!(layout.field, (16.0, 75.0, 390.0, 14.0));
    }

    /// The owner at the box for `text`, which the stall has worded as `current`.
    fn asked(text: StallText, current: &str) -> (App, std::net::TcpStream) {
        let (connection, peer) = SilkroadConnection::loopback();
        let mut app = typing_app();
        app.add_plugins(ButtonPlugin)
            .init_asset::<Image>()
            .init_asset::<InterfaceTextAsset>()
            .init_resource::<Tables>()
            .insert_resource(FontAssets {
                one: Handle::default(),
                two: Handle::default(),
                three: Handle::default(),
                nine: Handle::default(),
            })
            .insert_resource(StallState {
                open: true,
                owner: true,
                title: current.into(),
                greeting: current.into(),
                ..default()
            })
            .insert_resource(StallWording(Some(text)))
            .add_systems(Update, sync_wording_box);
        app.world_mut().spawn((connection, AgentConnection));
        app.world_mut().spawn(Camera2d);
        app.update();
        // The player's own file is not here.
        let handle = app
            .world()
            .resource::<AssetServer>()
            .get_handle::<InterfaceTextAsset>(RESINFO)
            .expect("the box asks for its file");
        app.world_mut()
            .resource_mut::<Assets<InterfaceTextAsset>>()
            .insert(&handle, file().into())
            .expect("the handle is alive");
        app.update();
        (app, peer)
    }

    /// The box opens with the text the stall has. It stays open on an empty
    /// title and on more than 64 bytes, which 33 letters can be.
    #[test]
    fn the_owner_rewords_the_stall() {
        let umlauts = "\u{e4}".repeat(32);
        let cases: [(StallText, &str, &str, Option<&[u8]>); 5] = [
            (StallText::Title, "Arms", " 2", Some(b"\x07\x06\0Arms 2")),
            (StallText::Greeting, "Hail", "!", Some(b"\x06\x05\0Hail!")),
            (StallText::Greeting, "", "", Some(b"\x06\0\0")),
            (StallText::Title, "", "", None),
            (StallText::Title, &umlauts, "!", None),
        ];
        for (text, current, typed, sent) in cases {
            let (mut app, _peer) = asked(text, current);
            type_text(&mut app, typed);
            let world = app.world_mut();
            let mut boxes = world.query_filtered::<&HudDialog, With<WordingBox>>();
            let confirm = boxes.single(world).expect("the box").confirm_button;

            click(&mut app, confirm);

            let world = app.world_mut();
            let mut connections = world.query::<&SilkroadConnection>();
            let queued = connections.single(world).expect("one").queued();
            let expected = sent.map(|body| (0x70BA, body.to_vec()));
            assert_eq!(queued, Vec::from_iter(expected), "{text:?} {current:?}");
            let stays = boxes.iter(world).count();
            assert_eq!(stays, usize::from(sent.is_none()), "{text:?} {current:?}");
        }
    }
}
