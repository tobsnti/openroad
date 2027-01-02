//! Values of `config.yaml` that a row of the options window steps for the player.
//!
//! Idea: `config.yaml` is the author's file and nothing writes it back; the
//! player's own file is `user_settings.yaml` ([`GameOptions`]). A row that steps
//! a config value therefore keeps the player's *choice* in the options, and
//! [`apply_extras`] lays it over [`ClientConfig`] the way `settings::live`
//! describes an `apply_*` system: in `PreUpdate`, on every change of the
//! options, so also on the first frame. No choice leaves the file's own value;
//! a choice taken back (Cancel, Default) puts that value back.
//!
//! The choice is saved under the value's path in `config.yaml`, in the map
//! `extras` at the top of `user_settings.yaml`: rows of any tab may step a value,
//! so it belongs to no tab's group. A key this build does not know, from a build
//! with more rows, is ignored rather than refused.

use std::collections::BTreeMap;

use bevy::prelude::*;

use crate::plugins::config::audio::InBackground;
use crate::plugins::config::graphics::{EdgeSmoothing, FoliageMode, RenderScale};
use crate::plugins::config::input::CameraShake;
use crate::plugins::config::ClientConfig;

use super::options::GameOptions;

/// A helper of ours that the player switches on its own: a yes or no of `config.yaml` that the
/// style decides where nobody has chosen.
pub struct Helper {
    key: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    read: fn(&ClientConfig) -> bool,
    field: fn(&mut ClientConfig) -> &mut bool,
}

/// The key is made of the field's own path, so the two cannot differ.
macro_rules! helper {
    ($group:ident.$field:ident, $name:literal, $help:literal) => {
        Helper {
            key: concat!(stringify!($group), ".", stringify!($field)),
            name: $name,
            help: $help,
            read: |config| config.$group.$field,
            field: |config| &mut config.$group.$field,
        }
    };
}

/// A new helper needs its line here and nothing else to have a row on the Setting tab. The
/// original has none of them, so the words are ours.
pub static HELPERS: [Helper; 18] = [
    helper!(
        hud.low_life_edge,
        "Red edge at low life",
        "The edge of the picture turns red while you have little life left."
    ),
    helper!(
        hud.slot_shows_lack,
        "Mark skills you cannot use",
        "A skill turns blue when you lack the MP for it, and dark when you hold the wrong weapon."
    ),
    helper!(
        hud.last_hit_told,
        "Tell what killed you",
        "The window after a death names the last hit and its damage. Counts from the next death."
    ),
    helper!(
        hud.bag_news,
        "Mark new items",
        "Marks what is new in your bag, and shows in its title how full it is."
    ),
    helper!(
        hud.bag_sort,
        "Sort button",
        "Shows the button in the bag that puts your items in order."
    ),
    helper!(
        hud.item_search,
        "Search field",
        "A field in the bag and the storage finds an item by its name and darkens the rest."
    ),
    helper!(
        hud.item_locks,
        "Lock items",
        "Ctrl and a right click lock an item, so that you cannot sell, drop or dismantle it."
    ),
    helper!(
        chat.idle_fade,
        "Fade the quiet chat",
        "The chat fades while nobody writes. Point at it or press Enter to bring it back."
    ),
    helper!(
        hud.own_mark,
        "Flag on the map",
        "A right click on the world map puts your flag there. Places in the chat can be clicked."
    ),
    helper!(
        hud.item_links,
        "Items in the chat",
        "Shift and a click on an item write its name into the chat. Point at it there to see more."
    ),
    helper!(
        hud.target_percent,
        "Life of the target in percent",
        "Shows how much life your target has left."
    ),
    helper!(
        hud.buff_time,
        "Time left on effects",
        "Shows under each effect how long it still lasts."
    ),
    helper!(
        hud.item_plus,
        "Plus on items",
        "Shows the enhancement level on the picture of an item."
    ),
    helper!(
        hud.gauge_glide,
        "Gliding bars",
        "The life of your target and your party glides to its new value instead of jumping."
    ),
    helper!(
        hud.window_fades,
        "Fading windows",
        "Windows fade in and out instead of popping up."
    ),
    helper!(
        hud.window_snap,
        "Snapping windows",
        "A window you drag snaps to the edges of the others. Hold Shift to place it freely."
    ),
    helper!(
        hud.raise_on_click,
        "Click brings a window forward",
        "A click anywhere in a window puts it in front. Without the tick only its title bar does."
    ),
    helper!(
        graphics.ambient_life,
        "Birds and butterflies",
        "Small animals live around you. They cost a little speed."
    ),
];

/// One `config.yaml` value the options window may step.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Extra {
    /// `hud.low_vitals_caution_percent`: the share of HP or MP under which
    /// the mini-info and the party list warn; 0 is off. The original has
    /// 30 alone [F OpenVSRO, e404152d5].
    CautionPercent,
    /// `hud.low_vitals_caution_sound`: the beep when HP or MP falls to that
    /// level. A switch: its two steps are off and on.
    CautionSound,
    /// `graphics.render_scale`: the 3D view's size against the window. Read as
    /// [`RenderScale::factor`], the scale in effect, so a hand-edited value
    /// outside the range shows where it landed.
    RenderScale,
    /// `graphics.dynamic_resolution.enabled`, kept as 0 or 1: the render scale
    /// follows the frame time between the config's own bounds
    /// (`plugins::dynamic_resolution`). Live.
    DynamicResolution,
    /// `window_settings.fps_limit`: the cap on the frame rate while the window
    /// has focus; 0 is no cap. `plugins::frame_pacing` applies it live.
    FpsLimit,
    /// `graphics.edge_smoothing`, kept as a number: 0 off, 1 fxaa, 2 smaa. Live.
    EdgeSmoothing,
    /// `graphics.picture.brightness`, a factor on the world's picture; 1 is neutral.
    /// Read as the value in effect, like the render scale. Live, as the next two.
    PictureBrightness,
    /// `graphics.picture.contrast`.
    PictureContrast,
    /// `graphics.picture.saturation`.
    PictureSaturation,
    /// `graphics.foliage.mode`, kept as a number: 0 off, 1 native, 2 pack, 3
    /// both.
    FoliageMode,
    /// `graphics.foliage.density`: the multiplier on the authored tuft count.
    FoliageDensity,
    /// `graphics.foliage.view_distance` in world units; 0 never culls.
    FoliageSightRange,
    /// `input.camera_sensitivity`: how far a drag turns the camera, 1 as in the
    /// original.
    CameraSensitivity,
    /// `input.camera_invert_y`, kept as 0 or 1.
    CameraInvertY,
    /// `input.camera_farthest` in world units.
    CameraFarthest,
    /// `input.camera_shake`, kept as a number: 0 off, 1 weak, 2 full.
    CameraShake,
    /// `audio.in_background`, kept as a number: 0 full, 1 quiet, 2 mute.
    SoundInBackground,
    /// `audio.call_sounds`: the sound of a whisper, and calls heard in the
    /// background. A switch.
    CallSounds,
    /// The switch of this place in [`HELPERS`].
    Helper(usize),
}

impl Extra {
    const SINGLE: [Extra; 18] = [
        Extra::CautionPercent,
        Extra::CautionSound,
        Extra::RenderScale,
        Extra::DynamicResolution,
        Extra::FpsLimit,
        Extra::EdgeSmoothing,
        Extra::PictureBrightness,
        Extra::PictureContrast,
        Extra::PictureSaturation,
        Extra::FoliageMode,
        Extra::FoliageDensity,
        Extra::FoliageSightRange,
        Extra::CameraSensitivity,
        Extra::CameraInvertY,
        Extra::CameraFarthest,
        Extra::CameraShake,
        Extra::SoundInBackground,
        Extra::CallSounds,
    ];

    pub fn all() -> impl Iterator<Item = Extra> {
        Self::SINGLE.into_iter().chain(Self::helpers())
    }

    pub fn helpers() -> impl Iterator<Item = Extra> {
        (0..HELPERS.len()).map(Extra::Helper)
    }

    /// The value's path in `config.yaml`, which is also its key in the saved file.
    pub fn key(self) -> &'static str {
        match self {
            Extra::CautionPercent => "hud.low_vitals_caution_percent",
            Extra::CautionSound => "hud.low_vitals_caution_sound",
            Extra::RenderScale => "graphics.render_scale",
            Extra::DynamicResolution => "graphics.dynamic_resolution.enabled",
            Extra::FpsLimit => "window_settings.fps_limit",
            Extra::EdgeSmoothing => "graphics.edge_smoothing",
            Extra::PictureBrightness => "graphics.picture.brightness",
            Extra::PictureContrast => "graphics.picture.contrast",
            Extra::PictureSaturation => "graphics.picture.saturation",
            Extra::FoliageMode => "graphics.foliage.mode",
            Extra::FoliageDensity => "graphics.foliage.density",
            Extra::FoliageSightRange => "graphics.foliage.view_distance",
            Extra::CameraSensitivity => "input.camera_sensitivity",
            Extra::CameraInvertY => "input.camera_invert_y",
            Extra::CameraFarthest => "input.camera_farthest",
            Extra::CameraShake => "input.camera_shake",
            Extra::SoundInBackground => "audio.in_background",
            Extra::CallSounds => "audio.call_sounds",
            Extra::Helper(n) => HELPERS[n].key,
        }
    }

    /// What a click steps through, smallest first.
    pub fn steps(self) -> &'static [f32] {
        match self {
            // tens up to half: above half the warning would light most of the time
            Extra::CautionPercent => &[0.0, 10.0, 20.0, 30.0, 40.0, 50.0],
            Extra::CautionSound => &[0.0, 1.0],
            // 1.0 is the native default and sits in the middle: the two below
            // buy frames, the two above spend them on supersampling
            Extra::RenderScale => &[0.5, 0.75, 1.0, 1.5, 2.0],
            Extra::DynamicResolution => &[0.0, 1.0],
            // the rates displays run at `[U]`: the original has no cap to copy
            Extra::FpsLimit => &[0.0, 30.0, 60.0, 120.0, 144.0, 240.0],
            Extra::EdgeSmoothing => &[0.0, 1.0, 2.0],
            // tenths over the whole range the config allows, neutral in the middle
            Extra::PictureBrightness | Extra::PictureContrast | Extra::PictureSaturation => {
                &[0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.3, 1.4, 1.5]
            }
            Extra::FoliageMode => &[0.0, 1.0, 2.0, 3.0],
            // 1.0 is the authored baseline, so the scale is centred on it
            Extra::FoliageDensity => &[0.5, 1.0, 1.5, 2.0],
            // 300 is the config default and covers the camera's working range
            // (`camera.rs`: 40..400); 0 never culls, which is what shipped
            // before #366 and is kept reachable
            Extra::FoliageSightRange => &[0.0, 150.0, 300.0, 600.0],
            // the original's speed in the middle
            Extra::CameraSensitivity => &[0.5, 0.75, 1.0, 1.5, 2.0],
            Extra::CameraInvertY => &[0.0, 1.0],
            // from the original's end to ours (`config::input`)
            Extra::CameraFarthest => &[150.0, 200.0, 300.0, 400.0],
            Extra::CameraShake | Extra::SoundInBackground => &[0.0, 1.0, 2.0],
            Extra::CallSounds | Extra::Helper(_) => &[0.0, 1.0],
        }
    }

    /// What a row of plain numbers writes after the number; the rows that name
    /// their values in words write none.
    pub fn unit(self) -> &'static str {
        match self {
            Extra::CautionPercent => "%",
            Extra::FpsLimit => " fps",
            Extra::CautionSound
            | Extra::RenderScale
            | Extra::DynamicResolution
            | Extra::EdgeSmoothing
            | Extra::PictureBrightness
            | Extra::PictureContrast
            | Extra::PictureSaturation
            | Extra::FoliageMode
            | Extra::FoliageDensity
            | Extra::FoliageSightRange
            | Extra::CameraSensitivity
            | Extra::CameraInvertY
            | Extra::CameraFarthest
            | Extra::CameraShake
            | Extra::SoundInBackground
            | Extra::CallSounds
            | Extra::Helper(_) => "",
        }
    }

    /// Whether the value is a yes or a no, which a row writes as On or Off
    /// rather than as a number.
    pub fn is_switch(self) -> bool {
        matches!(
            self,
            Extra::CautionSound
                | Extra::DynamicResolution
                | Extra::CameraInvertY
                | Extra::CallSounds
                | Extra::Helper(_)
        )
    }

    /// The value in effect.
    pub fn get(self, config: &ClientConfig) -> f32 {
        match self {
            Extra::CautionPercent => f32::from(config.hud.low_vitals_caution_percent),
            Extra::CautionSound => f32::from(u8::from(config.hud.low_vitals_caution_sound)),
            Extra::RenderScale => config.graphics.render_scale.factor(),
            Extra::DynamicResolution => {
                if config.graphics.dynamic_resolution.enabled {
                    1.0
                } else {
                    0.0
                }
            }
            Extra::FpsLimit => config.window_settings.fps_limit,
            Extra::EdgeSmoothing => match config.graphics.edge_smoothing {
                EdgeSmoothing::Off => 0.0,
                EdgeSmoothing::Fxaa => 1.0,
                EdgeSmoothing::Smaa => 2.0,
            },
            Extra::PictureBrightness => config.graphics.picture.usable().brightness,
            Extra::PictureContrast => config.graphics.picture.usable().contrast,
            Extra::PictureSaturation => config.graphics.picture.usable().saturation,
            Extra::FoliageMode => match config.graphics.foliage.mode {
                FoliageMode::Off => 0.0,
                FoliageMode::Native => 1.0,
                FoliageMode::Pack => 2.0,
                FoliageMode::Both => 3.0,
            },
            Extra::FoliageDensity => config.graphics.foliage.density,
            Extra::FoliageSightRange => config.graphics.foliage.view_distance,
            Extra::CameraSensitivity => config.input.camera_sensitivity,
            Extra::CameraInvertY => f32::from(u8::from(config.input.camera_invert_y)),
            Extra::CameraFarthest => config.input.camera_farthest,
            Extra::CameraShake => match config.input.camera_shake {
                CameraShake::Off => 0.0,
                CameraShake::Weak => 1.0,
                CameraShake::Full => 2.0,
            },
            Extra::SoundInBackground => match config.audio.in_background {
                InBackground::Full => 0.0,
                InBackground::Quiet => 1.0,
                InBackground::Mute => 2.0,
            },
            Extra::CallSounds => f32::from(u8::from(config.audio.call_sounds)),
            Extra::Helper(n) => f32::from(u8::from((HELPERS[n].read)(config))),
        }
    }

    fn set(self, config: &mut ClientConfig, value: f32) {
        match self {
            Extra::CautionPercent => config.hud.low_vitals_caution_percent = value as u8,
            Extra::CautionSound => config.hud.low_vitals_caution_sound = value > 0.0,
            Extra::RenderScale => config.graphics.render_scale = RenderScale(value),
            Extra::DynamicResolution => config.graphics.dynamic_resolution.enabled = value >= 0.5,
            Extra::FpsLimit => config.window_settings.fps_limit = value,
            Extra::EdgeSmoothing => {
                config.graphics.edge_smoothing = match value as usize {
                    0 => EdgeSmoothing::Off,
                    1 => EdgeSmoothing::Fxaa,
                    _ => EdgeSmoothing::Smaa,
                }
            }
            Extra::PictureBrightness => config.graphics.picture.brightness = value,
            Extra::PictureContrast => config.graphics.picture.contrast = value,
            Extra::PictureSaturation => config.graphics.picture.saturation = value,
            Extra::FoliageMode => {
                config.graphics.foliage.mode = match value as usize {
                    0 => FoliageMode::Off,
                    1 => FoliageMode::Native,
                    2 => FoliageMode::Pack,
                    _ => FoliageMode::Both,
                }
            }
            Extra::FoliageDensity => config.graphics.foliage.density = value,
            Extra::FoliageSightRange => config.graphics.foliage.view_distance = value,
            Extra::CameraSensitivity => config.input.camera_sensitivity = value,
            Extra::CameraInvertY => config.input.camera_invert_y = value > 0.0,
            Extra::CameraFarthest => config.input.camera_farthest = value,
            Extra::CameraShake => {
                config.input.camera_shake = match value as usize {
                    0 => CameraShake::Off,
                    1 => CameraShake::Weak,
                    _ => CameraShake::Full,
                }
            }
            Extra::SoundInBackground => {
                config.audio.in_background = match value as usize {
                    0 => InBackground::Full,
                    1 => InBackground::Quiet,
                    _ => InBackground::Mute,
                }
            }
            Extra::CallSounds => config.audio.call_sounds = value > 0.0,
            Extra::Helper(n) => *(HELPERS[n].field)(config) = value > 0.0,
        }
    }

    fn choice(self, options: &GameOptions) -> Option<f32> {
        options.extras.get(self.key()).copied()
    }

    /// The step after `value`: the next larger one, and the first after the
    /// last. A value between two steps (`config.yaml` takes any) goes up to the
    /// step above it.
    pub fn next(self, value: f32) -> f32 {
        let steps = self.steps();
        steps
            .iter()
            .copied()
            .find(|step| *step > value)
            .unwrap_or(steps[0])
    }

    /// A click on the row: save the next step, counted from the value in effect.
    pub fn step(self, options: &mut GameOptions, config: &ClientConfig) {
        let next = self.next(self.get(config));
        options.extras.insert(self.key().to_string(), next);
    }
}

/// Lays the saved choices over `config`. `file` remembers what `config.yaml`
/// said before the first choice, for the day the choice is taken back.
pub fn apply_extras(
    options: Res<GameOptions>,
    mut config: ResMut<ClientConfig>,
    mut file: Local<BTreeMap<&'static str, f32>>,
) {
    for extra in Extra::all() {
        let wanted = match extra.choice(&options) {
            Some(choice) => {
                file.entry(extra.key())
                    .or_insert_with(|| extra.get(&config));
                choice
            }
            None => match file.remove(extra.key()) {
                Some(from_file) => from_file,
                None => continue,
            },
        };
        // read first: a write through `ResMut` marks the config changed, and
        // every change of it re-runs the config's apply systems
        if extra.get(&config) != wanted {
            extra.set(&mut config, wanted);
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::config::preset::{test_discrete_gpu, HostSummary};
    use crate::plugins::config::style::Style;
    use crate::plugins::config::SavedLayers;

    /// `config.example.yaml` through the loader `main()` uses: `ClientConfig` has
    /// no `Default`, and the example is the only config whose values are reviewed.
    fn test_config() -> ClientConfig {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../config.example.yaml")
            .with_extension("");
        ClientConfig::from_file(path.to_str().expect("the example path is utf-8"))
            .expect("config.example.yaml matches ClientConfig")
    }

    fn percent(app: &App) -> u8 {
        app.world()
            .resource::<ClientConfig>()
            .hud
            .low_vitals_caution_percent
    }

    fn tone(app: &App) -> bool {
        app.world()
            .resource::<ClientConfig>()
            .hud
            .low_vitals_caution_sound
    }

    /// A click goes to the next larger step and wraps to off after the last; a
    /// value the file has between two steps is not skipped.
    #[test]
    fn a_click_goes_up_one_step_and_wraps_to_off() {
        let extra = Extra::CautionPercent;
        for pair in extra.steps().windows(2) {
            assert_eq!(extra.next(pair[0]), pair[1]);
        }
        assert_eq!(extra.next(50.0), 0.0);
        assert_eq!(extra.next(25.0), 30.0);
        assert_eq!(extra.next(70.0), 0.0);
    }

    /// The steps rise, which is what [`Extra::next`] counts on, and every one
    /// reads back as written: a row that wrote a step it could not read back
    /// would show another value than the one it chose.
    #[test]
    fn every_step_of_every_extra_reads_back_as_written() {
        for extra in Extra::all() {
            let steps = extra.steps();
            assert!(
                steps.windows(2).all(|pair| pair[0] < pair[1]),
                "{extra:?} does not rise"
            );
            let mut config = test_config();
            for step in steps {
                extra.set(&mut config, *step);
                assert_eq!(extra.get(&config), *step, "{extra:?}");
            }
        }
    }

    /// The click counts from what is in effect, `config.yaml`'s value included,
    /// and saves the step as the player's choice.
    #[test]
    fn a_click_saves_the_step_after_the_value_in_effect() {
        let mut config = test_config();
        config.hud.low_vitals_caution_percent = 25;
        let mut options = GameOptions::default();
        Extra::CautionPercent.step(&mut options, &config);
        assert_eq!(options.extras.get(Extra::CautionPercent.key()), Some(&30.0));
    }

    /// The choice goes over the file's value on the first frame and stays;
    /// taken back, the file's value returns.
    #[test]
    fn a_choice_outranks_the_file_and_taking_it_back_restores_the_file() {
        let mut config = test_config();
        config.hud.low_vitals_caution_percent = 25;
        let mut app = App::new();
        app.insert_resource(GameOptions::default())
            .insert_resource(config)
            .add_systems(Update, apply_extras);
        app.update();
        assert_eq!(percent(&app), 25, "no choice leaves the file alone");

        app.world_mut()
            .resource_mut::<GameOptions>()
            .extras
            .insert(Extra::CautionPercent.key().to_string(), 40.0);
        app.update();
        assert_eq!(percent(&app), 40);

        app.world_mut().resource_mut::<GameOptions>().extras.clear();
        app.update();
        assert_eq!(percent(&app), 25, "Cancel and Default give the file back");
    }

    /// The choice survives the round trip through `user_settings.yaml`, and a
    /// file written before the field existed still reads.
    #[test]
    fn the_choice_is_saved_and_an_older_file_still_reads() {
        let mut options = GameOptions::default();
        options
            .extras
            .insert(Extra::CautionPercent.key().to_string(), 10.0);
        let yaml = serde_yaml::to_string(&options).expect("the options serialize");
        assert!(yaml.contains("\nextras:\n"), "at the top, not under a tab");
        let back: GameOptions = serde_yaml::from_str(&yaml).expect("and read back");
        assert_eq!(back.extras, options.extras);

        let older: GameOptions =
            serde_yaml::from_str("gameplay:\n  toggles: {}\n").expect("an older file reads");
        assert!(older.extras.is_empty());
    }

    /// The warning tone is a switch: a click flips it, and the choice lies over
    /// the file's value like any other and goes back with it.
    #[test]
    fn the_warning_tone_is_a_switch_that_a_click_flips() {
        let extra = Extra::CautionSound;
        assert!(extra.is_switch());
        assert!(!Extra::CautionPercent.is_switch());
        let config = test_config();
        assert_eq!(extra.get(&config), 1.0, "the example has the tone on");
        let mut options = GameOptions::default();
        extra.step(&mut options, &config);
        assert_eq!(options.extras.get(extra.key()), Some(&0.0));

        let mut app = App::new();
        app.insert_resource(options)
            .insert_resource(config)
            .add_systems(Update, apply_extras);
        app.update();
        assert!(!tone(&app));
        app.world_mut().resource_mut::<GameOptions>().extras.clear();
        app.update();
        assert!(tone(&app), "taking the choice back gives the file's value");
    }

    /// The example config with `style`, as a start of the client reads it.
    fn styled(style: Style) -> ClientConfig {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../config.example");
        let saved = SavedLayers {
            style: Some(style),
            ..default()
        };
        let path = path.to_str().expect("the example path is utf-8");
        ClientConfig::from_file_with_preset(
            path,
            test_discrete_gpu,
            HostSummary::UNCONSTRAINED,
            saved,
        )
        .expect("config.example.yaml matches ClientConfig")
    }

    /// Each helper alone: a click turns it over, the saved file brings the choice back, and no
    /// other helper moves. Without a choice it is what the style says, also after a change of
    /// the style.
    #[test]
    fn each_helper_is_saved_alone_and_the_others_follow_the_style() {
        for extra in Extra::helpers() {
            for (chosen_in, started_in) in [
                (Style::Modern, Style::Modern),
                (Style::Original, Style::Modern),
                (Style::Modern, Style::Original),
            ] {
                let before = styled(chosen_in);
                let mut options = GameOptions::default();
                extra.step(&mut options, &before);
                let yaml = serde_yaml::to_string(&options).expect("the options serialize");
                let back: GameOptions = serde_yaml::from_str(&yaml).expect("and read back");

                let mut app = App::new();
                app.insert_resource(back)
                    .insert_resource(styled(started_in))
                    .add_systems(Update, apply_extras);
                app.update();
                let after = app.world().resource::<ClientConfig>();
                let untouched = styled(started_in);
                for other in Extra::helpers() {
                    let wanted = match other == extra {
                        true => 1.0 - extra.get(&before),
                        false => other.get(&untouched),
                    };
                    assert_eq!(
                        other.get(after),
                        wanted,
                        "{} at {}",
                        other.key(),
                        extra.key()
                    );
                }
            }
        }
    }

    #[test]
    fn the_original_has_no_helper_and_no_key_is_there_twice() {
        let original = styled(Style::Original);
        for extra in Extra::helpers() {
            assert_eq!(extra.get(&original), 0.0, "{}", extra.key());
        }
        let keys: std::collections::BTreeSet<_> = Extra::all().map(Extra::key).collect();
        assert_eq!(keys.len(), Extra::all().count());
    }
}
