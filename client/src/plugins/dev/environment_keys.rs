//! The dev keys of the sky: `N` steps the render mode, Shift+M pauses the day,
//! `K`/`L` scrub it. They read bare letters, so they live with the dev tools
//! and run only behind the `dev_tools` gate (`environment::EnvironmentPlugin`).

use bevy::prelude::*;

use crate::plugins::config::graphics::RenderMode;
use crate::plugins::environment::{EnvironmentSettings, TimeOfDay};

pub fn environment_hotkeys(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut settings: ResMut<EnvironmentSettings>,
    mut tod: ResMut<TimeOfDay>,
) {
    if keys.just_pressed(KeyCode::KeyN) {
        settings.mode = match settings.mode {
            RenderMode::Vanilla => RenderMode::Hybrid,
            RenderMode::Hybrid => RenderMode::Pbr,
            RenderMode::Pbr => RenderMode::Vanilla,
        };
    }
    // Shift+M (bare M opens the world map; P steps the env-reflection
    // intensity in dev/lighting.rs)
    if keys.just_pressed(KeyCode::KeyM)
        && (keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight))
    {
        tod.paused = !tod.paused;
    }
    // Scrub at a tenth of a day per second while held.
    let scrub = 0.1 * time.delta_secs();
    if keys.pressed(KeyCode::KeyK) {
        tod.t = (tod.t - scrub).rem_euclid(1.0);
    } else if keys.pressed(KeyCode::KeyL) {
        tod.t = (tod.t + scrub).rem_euclid(1.0);
    }
}
