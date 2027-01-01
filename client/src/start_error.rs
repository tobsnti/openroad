//! What a player sees when the client cannot start: a missing `config.yaml`,
//! a missing archive, a key that does not open it.
//!
//! Idea: these are found before the game's app exists, so they are plain
//! values ([`StartError`]) and [`leave`] shows one in an app of its own: a
//! small window with text and a button, built on Bevy alone. A run nobody
//! watches gets the text and the exit code only.

use std::fmt;
use std::path::PathBuf;

use bevy::input_focus::AutoFocus;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use bevy::window::WindowResolution;

use crate::plugins::config::gpu_probe;
use crate::plugins::config::graphics::GraphicsSettings;

/// Compiled in, because a client started in the wrong folder finds no
/// `assets/`; Bevy's built-in face has no letters beyond ASCII for the path.
const FACE: &[u8] = include_bytes!("../../assets/fonts/Arimo-Variable.ttf");

/// Runs that must end by themselves: nobody is there to press the button.
const UNATTENDED: [&str; 3] = ["NETCHECK", "SCREENSHOT", "OPENROAD_SCREENSHOT"];

/// Why the client cannot start. No field may hold the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartError {
    pub what: String,
    /// The file or folder that was looked for.
    pub looked_in: PathBuf,
    pub help: String,
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}\n\nLooked in:\n{}\n\nWhat to do:\n{}",
            self.what,
            self.looked_in.display(),
            self.help
        )
    }
}

/// Whether this is one of the runs that nobody watches.
pub fn unattended() -> bool {
    UNATTENDED
        .iter()
        .any(|name| std::env::var_os(name).is_some())
}

/// Tells the player and ends the process with exit code 1.
pub fn leave(error: StartError) -> ! {
    eprintln!("OpenRoad cannot start. {error}");
    if !unattended() {
        show(&error);
    }
    std::process::exit(1)
}

fn show(error: &StartError) {
    let gpu_is_gl = gpu_probe::probe().is_some_and(|gpu| gpu.gl);
    let text = error.to_string();
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(crate::render_plugin(
                    &GraphicsSettings::default(),
                    gpu_is_gl,
                ))
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "OpenRoad cannot start".into(),
                        resolution: WindowResolution::new(720, 440),
                        ..default()
                    }),
                    ..default()
                }),
        )
        .add_systems(
            Startup,
            move |mut commands: Commands, mut fonts: ResMut<Assets<Font>>| {
                commands.spawn(Camera2d);
                let face = fonts.add(Font::from_bytes(FACE.to_vec()));
                spawn_message(&mut commands, face, &text);
            },
        )
        .run();
}

fn spawn_message(commands: &mut Commands, face: Handle<Font>, text: &str) {
    let font = |px: f32| TextFont {
        font: face.clone().into(),
        font_size: FontSize::Px(px),
        ..default()
    };
    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                padding: UiRect::all(Val::Px(24.0)),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            },
            BackgroundColor(Color::srgb(0.08, 0.08, 0.10)),
        ))
        .with_children(|page| {
            page.spawn((
                Text::new(text),
                font(16.0),
                TextColor(Color::WHITE),
                // a path has no spaces to break at
                TextLayout::linebreak(LineBreak::WordOrCharacter),
            ));
            page.spawn((
                Button,
                AutoFocus,
                Node {
                    align_self: AlignSelf::End,
                    padding: UiRect::axes(Val::Px(24.0), Val::Px(8.0)),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.25, 0.25, 0.32)),
            ))
            .observe(|_: On<Activate>, mut exit: MessageWriter<AppExit>| {
                exit.write(AppExit::error());
            })
            .with_child((
                Text::new("Close"),
                font(16.0),
                TextColor(Color::WHITE),
                Pickable::IGNORE,
            ));
        });
}
