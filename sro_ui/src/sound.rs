//! The one sound path of the windows (KONZEPT/06 §6.2.7): `sro_ui` says which
//! row of `effectsound.txt` a UI event sounds with, the client plays it.
//!
//! Idea: `sro_ui` does not know the client, so it writes [`UiSound`] with the
//! row's handle and the client's one player (`audio_events::play`, object `UI`)
//! turns it into a file and a volume. The layout data names no sound for a
//! control (no resinfo block has a sound key), so a click takes the row of the
//! button family. Opening and closing a window already sound through the
//! client's window order, which sees the windows of the window service too.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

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

/// The message, and the click of every button: `Activate` is the widget's
/// release inside an enabled button.
pub struct UiSoundPlugin;

impl Plugin for UiSoundPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<UiSound>().add_observer(click_sound);
    }
}

fn click_sound(activate: On<Activate>, mut sounds: MessageWriter<UiSound>) {
    sounds.write(UiSound {
        handle: BUTTON_CLICK,
        source: activate.entity,
    });
}

#[cfg(test)]
mod test {
    use std::collections::HashMap;

    use sro_layout::preprocess::Defines;
    use sro_layout::tree::read_resinfo;
    use sro_textdata::effectsound::{EffectSoundTable, SoundAddress};

    use super::*;

    /// PLAN M3.2h: a layout's button, activated, asks for the button
    /// family's row, and the address it names is a row of the table.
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
        world.trigger(Activate { entity: button });

        let heard: Vec<UiSound> = world.resource_mut::<Messages<UiSound>>().drain().collect();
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
