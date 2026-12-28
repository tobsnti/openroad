//! The one sound path of the windows (KONZEPT/06 §6.2.7): `sro_ui` says which
//! row of `effectsound.txt` a UI event sounds with, the client plays it.
//!
//! Idea: `sro_ui` does not know the client, so it writes [`UiSound`] with the
//! row's handle and the client's one player (`audio_events::play`, object `UI`)
//! turns it into a file and a volume. The layout data names no sound for a
//! control (no resinfo block has a sound key), so a click takes the row of the
//! button family. Opening and closing a window already sound through the
//! client's window order, which sees the windows of the window service too.
//!
//! The click belongs to a press of the button, not to every `Activate`: a
//! shortcut raises `Activate` on a button as well (Escape on a window's (X),
//! Enter on a dialog's OK, `focus`), and the original closes or confirms then
//! without pressing the button, so without its click [F OpenVSRO, e404152d5:
//! `CIFButton`, `CGInterface::HandleEscape`, `CIFMessageBox::HandleMessageBoxKey`].
//! So the click listens to the player's input where `bevy_ui_widgets`' button
//! turns it into `Activate`, under the button's own conditions.

use bevy::input::keyboard::KeyboardInput;
use bevy::input::ButtonState;
use bevy::input_focus::FocusedInput;
use bevy::picking::events::PointerClick;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed};
use bevy::ui_widgets::Button;

/// The object column of the UI rows of `effectsound.txt`.
pub const UI_OBJECT: &str = "UI";

/// The handle of the button family's row, `UI / SND_BUTTON_CLICK` (two rows,
/// one of which the client picks).
pub const BUTTON_CLICK: &str = "SND_BUTTON_CLICK";

/// A UI event's sound: the handle of a `UI` row of `effectsound.txt`, and the
/// control that raised it.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiSound {
    pub handle: &'static str,
    pub source: Entity,
}

/// The message, and the click of every button the player presses.
pub struct UiSoundPlugin;

impl Plugin for UiSoundPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<UiSound>()
            .add_observer(click_on_release)
            .add_observer(click_on_key);
    }
}

/// Released inside a pressed, enabled button (`bevy_ui_widgets` 0.20.1,
/// `button.rs:60-76`), the original's click.
fn click_on_release(
    click: On<PointerClick>,
    buttons: Query<(Has<Pressed>, Has<InteractionDisabled>), With<Button>>,
    mut sounds: MessageWriter<UiSound>,
) {
    let Ok((pressed, disabled)) = buttons.get(click.entity) else {
        return;
    };
    if pressed && !disabled {
        sounds.write(UiSound {
            handle: BUTTON_CLICK,
            source: click.entity,
        });
    }
}

/// Enter or Space on the focused, enabled button (`button.rs:39-58`). A
/// deliberate deviation: the same press does not depend on the input device.
fn click_on_key(
    key: On<FocusedInput<KeyboardInput>>,
    buttons: Query<Has<InteractionDisabled>, With<Button>>,
    mut sounds: MessageWriter<UiSound>,
) {
    let input = &key.input;
    let press = input.state == ButtonState::Pressed && !input.repeat;
    let activates = press && matches!(input.key_code, KeyCode::Enter | KeyCode::Space);
    let Ok(disabled) = buttons.get(key.focused_entity) else {
        return;
    };
    if activates && !disabled {
        sounds.write(UiSound {
            handle: BUTTON_CLICK,
            source: key.focused_entity,
        });
    }
}

#[cfg(test)]
mod test {
    use std::collections::HashMap;
    use std::time::Duration;

    use bevy::camera::{ImageRenderTarget, NormalizedRenderTarget};
    use bevy::input::keyboard::Key;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::Pointer;
    use bevy::picking::pointer::{Location, PointerButton, PointerId};
    use bevy::ui_widgets::Activate;
    use bevy::window::Window;
    use sro_layout::preprocess::Defines;
    use sro_layout::tree::read_resinfo;
    use sro_textdata::effectsound::{EffectSoundTable, SoundAddress};

    use super::*;

    fn sounds(world: &mut World) -> Vec<UiSound> {
        world.resource_mut::<Messages<UiSound>>().drain().collect()
    }

    /// The mouse button released inside `button`, as picking reports it.
    fn release_inside(world: &mut World, button: Entity) {
        let target = NormalizedRenderTarget::Image(ImageRenderTarget {
            handle: Handle::default(),
            scale_factor: 1.0,
        });
        let location = Location {
            target,
            position: Vec2::ZERO,
        };
        world.trigger(PointerClick {
            entity: button,
            pointer: Pointer::new(PointerId::Mouse, location),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            duration: Duration::from_millis(10),
            count: 1,
        });
    }

    /// PLAN M3.2h: a layout's button, pressed and released inside, asks for
    /// the button family's row, and the address it names is a row of the table.
    #[test]
    fn a_button_click_asks_for_the_button_row() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .add_plugins(UiSoundPlugin);
        let text = "Interface Text\nSection = Create,\"0,0,100,40\",\"0\"\n{\n\
                    GDR_OK:CIFButton\n{\nRect=RECT,\"10,10,44,20\"\n}\n}\n";
        let doc = read_resinfo("ifx.txt", text.as_bytes(), &Defines::default()).unwrap();
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let parent = world.spawn(Node::default()).id();
        let strings: HashMap<String, String> = HashMap::new();
        let (button, _) = crate::layout::spawn_node(
            &mut world.commands(),
            &server,
            &strings,
            &TextFont::default(),
            &doc.windows[0].root[0],
            parent,
            1.0,
        );
        world.flush();
        world.entity_mut(button).insert(Pressed);
        release_inside(world, button);

        let heard = sounds(world);
        assert_eq!(
            heard,
            [UiSound {
                handle: BUTTON_CLICK,
                source: button
            }]
        );
        // the two button rows of the data, as the client's table reads them
        let table = EffectSoundTable::parse(concat!(
            "\tUI\tSND_BUTTON_CLICK\t-\t-\t-\t-\t0\tui\\\tuibutton_a.wav\t80\tclick#1\t\r\n",
            "\tUI\tSND_BUTTON_CLICK\t-\t-\t-\t-\t0\tui\\\tuibutton_b.wav\t80\tclick#2\t\r\n",
        ))
        .unwrap();
        let address = SoundAddress::new(UI_OBJECT, heard[0].handle);
        assert_eq!(table.sounds(&address).len(), 2);
    }

    /// The `Activate` of a shortcut (Escape on the (X), Enter on the OK)
    /// presses no button and makes no click; Enter on the focused button is a
    /// press and clicks.
    #[test]
    fn a_shortcut_makes_no_click_and_enter_on_the_focused_button_does() {
        let mut app = App::new();
        app.add_plugins(UiSoundPlugin);
        let world = app.world_mut();
        let window = world.spawn(Window::default()).id();
        let button = world.spawn((Button, ChildOf(window))).id();
        world.trigger(Activate { entity: button });
        assert!(sounds(world).is_empty(), "a shortcut");

        let enter = KeyboardInput {
            key_code: KeyCode::Enter,
            logical_key: Key::Enter,
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window,
        };
        world.trigger(FocusedInput::new(button, enter, window));
        assert_eq!(sounds(world).len(), 1, "Enter on the focused button");
    }

    /// The handle against the player's table: the copy the client loads has
    /// the button family's two rows, among 32 UI rows (the copy under
    /// `resinfo/` has 26, the number of the plan; it lacks the set-item,
    /// socket and item-break rows).
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p sro_ui sound -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn the_button_row_is_in_the_players_table() {
        use std::path::PathBuf;

        use sro_textdata::decode_textdata;

        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        // the copy the client loads
        let path = media.join("server_dep/silkroad/textdata/effectsound.txt");
        let text = decode_textdata(&std::fs::read(path).unwrap());
        let table = EffectSoundTable::parse(&text).unwrap();
        let rows = table.sounds(&SoundAddress::new(UI_OBJECT, BUTTON_CLICK));
        println!("{UI_OBJECT}/{BUTTON_CLICK}: {rows:?}");
        assert_eq!(rows.len(), 2);
        let ui_rows = text
            .lines()
            .filter(|line| !line.starts_with("//"))
            .filter(|line| line.split('\t').nth(1) == Some(UI_OBJECT))
            .count();
        assert_eq!(ui_rows, 32);
    }
}
