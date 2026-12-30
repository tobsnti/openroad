//! Whole-app start test: every plugin `main` registers, no window, no GPU.
//!
//! With this test `make ci` starts the app headless, but without game data
//! and without a login: a system that takes a resource nobody registered
//! (Bevy's parameter validation panics the schedule) or a bundle with a
//! component twice fails here instead of reaching a player unseen. This
//! builds the engine's own plugins without winit and with a renderer that has
//! no backend, adds [`add_client_plugins`] (the same call `main` makes) and
//! ticks the schedule. What it cannot reach: `SroAssetPlugin` needs the user's
//! PK2 archives, so nothing here loads game data and the scenes stay at the
//! loading step; `window_smoke` covers the HUD windows in `GameWorld`.

use bevy::app::PluginGroup;
use bevy::ecs::error::FallbackErrorHandler;
use bevy::log::LogPlugin;
use bevy::prelude::*;
use bevy::render::settings::WgpuSettings;
use bevy::render::RenderPlugin;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;

use crate::add_client_plugins;
use crate::plugins::config::division::DivisionInfo;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::window_smoke::panic_naming_the_system;

const TICKS: u32 = 30;

#[test]
fn app_starts_headless() {
    let mut config = ClientConfig::from_file(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../config.example")
            .to_str()
            .expect("the example path is utf-8"),
    )
    .expect("config.example.yaml matches ClientConfig");
    config.hud.hud_scale = 0.0;
    let (dev_tools, diagnostics) = (config.dev_tools, config.diagnostics_enabled());

    let mut app = App::new();
    app.insert_resource(FallbackErrorHandler(panic_naming_the_system))
        .insert_resource(config.graphics.to_material_defaults())
        .insert_resource(config)
        .insert_resource(DivisionInfo::default())
        .add_plugins(
            DefaultPlugins
                .build()
                .disable::<WinitPlugin>()
                .disable::<bevy::gilrs::GilrsPlugin>()
                .disable::<LogPlugin>()
                .set(AssetPlugin {
                    watch_for_changes_override: Some(false),
                    ..default()
                })
                .set(RenderPlugin {
                    render_creation: WgpuSettings {
                        backends: None,
                        ..default()
                    }
                    .into(),
                    ..default()
                })
                .set(WindowPlugin {
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                }),
        );
    add_client_plugins(&mut app, dev_tools, diagnostics);

    app.finish();
    app.cleanup();
    for _ in 0..TICKS {
        app.update();
    }
}
