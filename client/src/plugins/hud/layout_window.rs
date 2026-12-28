//! The windows that a layout of `resinfo` draws, in the frame that all windows share: what
//! [`file_window`](super::file_window) is for a `.2dt`.

use bevy::ecs::system::IntoObserverSystem;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::assets::FontAssets;
use crate::plugins::hud::game_window::{spawn_game_window_with, GameWindowStyle, WindowGeometry};
use crate::plugins::hud::scale;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// On the root of such a window: where its controls go, and the scale of its frame. What is added
/// to an open window takes the same scale, whatever the setting says by then.
#[derive(Component, Clone, Copy)]
pub struct LayoutWindow {
    pub content: Entity,
    pub scale: f32,
}

/// An empty window in the middle of the screen. `size` is that of the whole window, as
/// `ginterface.txt` has it, and the controls count from its corner.
#[track_caller]
pub fn open_layout_window<M>(
    commands: &mut Commands,
    (asset_server, fonts, tables): (&AssetServer, &FontAssets, &Tables),
    camera: Entity,
    window: impl Component,
    size: (f32, f32),
    (key, english): (&str, &str),
    on_close: impl IntoObserverSystem<Activate, (), M>,
) -> LayoutWindow {
    let scale = scale::hud_scale();
    let frame = spawn_game_window_with(
        commands,
        asset_server,
        fonts,
        camera,
        tables.ui_strings.get_or(key, english),
        WindowGeometry {
            outer: size,
            content_at: (0.0, 0.0),
        },
        None,
        (0.0, 0.0),
        scale,
        GameWindowStyle::default(),
    );
    let layout = LayoutWindow {
        content: frame.content,
        scale,
    };
    commands.entity(frame.root).insert((
        window,
        layout,
        Stand::Middle,
        DespawnOnExit(SceneState::GameWorld),
    ));
    commands
        .entity(frame.expect_close_button())
        .observe(on_close);
    layout
}
