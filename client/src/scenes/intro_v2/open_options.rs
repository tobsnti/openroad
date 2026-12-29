//! `OPENROAD_OPEN=options` opens the options window on the first login
//! screen. The launcher's Option button starts the client this way, so the
//! launcher has no options page of its own: the client's window is the one
//! way to all options.

use bevy::prelude::*;

use crate::plugins::options_window::spawn_options_window;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;

/// Once per run: coming back to the login screen (logout, Cancel) leaves it
/// closed.
pub fn open_options_once(
    mut done: Local<bool>,
    cameras: Query<Entity, With<Camera2d>>,
    asset_server: Res<AssetServer>,
    tables: Res<Tables>,
    options: Res<GameOptions>,
    mut commands: Commands,
) {
    if std::mem::replace(&mut *done, true)
        || std::env::var("OPENROAD_OPEN").ok().as_deref() != Some("options")
    {
        return;
    }
    let Some(camera) = cameras.iter().next() else {
        warn!("options window: no 2d camera to target");
        return;
    };
    spawn_options_window(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &options,
        camera,
    );
}
