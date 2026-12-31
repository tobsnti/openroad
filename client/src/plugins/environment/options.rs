//! The Video pane's "Shadow Detail" row (`SROptionSet` id 1 /
//! `UIIT_STT_SHADOW_DETAIL`), wired to the Sun's shadow maps.
//!
//! Idea: the row already steps `graphics.shadows.enabled`
//! (`options_video::config_row`), and that key is read exactly once — when
//! `map::setup_lighting` spawns the Sun (`map/mod.rs`:
//! `render_mode.casts_shadows() && shadows.enabled`). So the row was saved
//! and honoured on the next launch while doing nothing in the running client,
//! which is why it carried a "restart" note. This follows the key into the
//! live light instead, the same shape `effects::apply_effect_quality` uses to
//! follow `graphics.effect_quality`. The pane's own data path stays the single
//! source of truth: nothing here re-reads the option bank.
//!
//! Scope, stated rather than hidden: the default `vanilla` mode draws no
//! shadow maps ([`RenderMode::casts_shadows`]). The
//! original's row has three steps: no shadow, shadows simplified to circles,
//! and detailed ones (`UIIT_STT_NONE`, `_CIRCLE` and `_DETAIL`, explained by
//! `UIIT_STT_VIDIO_TTDESC_04` in `textuisystem.txt`). Ours are the same three
//! as `graphics.shadows.circle` and `enabled` (`options_video::config_row_step`);
//! this follows `enabled`, the Detail step. In vanilla Detail changes nothing,
//! and the pane says so through `Requirement::PbrLighting` rather than letting
//! the step claim an effect.
//!
//! The hybrid mode has its shadow maps outside only: they darken the baked
//! ground and buildings, and the rooms of a dungeon have neither. Without the
//! maps the circles lie under the characters there, as in vanilla.
//!
//! The write happens only while the config is changed, which is what keeps it
//! off the render-debug panel's toes: that panel owns the same field while it
//! is open (`dev::render_debug`, `enable_shadows`), and an ungated apply would
//! stamp the option back over it every frame.
//!
//! [`RenderMode::casts_shadows`]: crate::plugins::config::graphics::RenderMode::casts_shadows

use bevy::prelude::*;

use crate::plugins::config::graphics::RenderMode;
use crate::plugins::config::ClientConfig;
use crate::plugins::dungeon::ActiveDungeon;

use super::{EnvironmentSettings, Sun};

/// Follows `graphics.shadows.enabled`, and in the hybrid mode the way into a
/// dungeon and out of it, into the Sun's shadow maps.
pub fn apply_shadow_detail_option(
    config: Res<ClientConfig>,
    settings: Res<EnvironmentSettings>,
    dungeon: Option<Res<ActiveDungeon>>,
    mut sun: Query<&mut DirectionalLight, With<Sun>>,
) {
    let inside = settings.mode == RenderMode::Hybrid && dungeon.is_some();
    let wanted = settings.mode.casts_shadows() && config.graphics.shadows.enabled && !inside;
    for mut light in sun.iter_mut() {
        // Guarded write: an unconditional one dirties the light on every
        // config change, including the ones for unrelated keys.
        if light.shadow_maps_enabled != wanted {
            light.shadow_maps_enabled = wanted;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped file, as everywhere else in the tree: `ClientConfig` has no
    /// `Default`, and the example is the only config whose values are reviewed.
    fn test_config() -> ClientConfig {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../config.example")
            .to_str()
            .expect("the example path is utf-8")
            .to_string();
        ClientConfig::from_file(&path).expect("config.example.yaml matches ClientConfig")
    }

    fn app_with_sun(mode: RenderMode) -> (App, Entity) {
        let mut app = App::new();
        app.insert_resource(test_config())
            .insert_resource(EnvironmentSettings { mode, ..default() })
            .add_systems(Update, apply_shadow_detail_option);
        let light = DirectionalLight {
            shadow_maps_enabled: mode.casts_shadows(),
            ..default()
        };
        let sun = app.world_mut().spawn((Sun, light)).id();
        (app, sun)
    }

    fn shadows(app: &App, sun: Entity) -> bool {
        app.world()
            .get::<DirectionalLight>(sun)
            .expect("the Sun keeps its light")
            .shadow_maps_enabled
    }

    fn set_enabled(app: &mut App, enabled: bool) {
        app.world_mut()
            .resource_mut::<ClientConfig>()
            .graphics
            .shadows
            .enabled = enabled;
    }

    /// The wiring as a behaviour test: the config key must reach the live
    /// light, both ways, without a restart.
    #[test]
    fn the_key_reaches_the_live_sun_both_ways() {
        let (mut app, sun) = app_with_sun(RenderMode::Pbr);
        set_enabled(&mut app, false);
        app.update();
        assert!(!shadows(&app, sun));

        set_enabled(&mut app, true);
        app.update();
        assert!(shadows(&app, sun));
    }

    /// The control that keeps the claim honest: vanilla has no shadow pass, and
    /// the row must not start one.
    #[test]
    fn the_vanilla_sun_never_casts() {
        let (mut app, sun) = app_with_sun(RenderMode::Vanilla);
        set_enabled(&mut app, true);
        app.update();
        assert!(!shadows(&app, sun));
    }

    #[test]
    fn the_hybrid_sun_casts_outside_only() {
        let (mut app, sun) = app_with_sun(RenderMode::Hybrid);
        set_enabled(&mut app, true);
        let root = app.world_mut().spawn_empty().id();
        app.insert_resource(ActiveDungeon {
            region_id: 0,
            root,
            dof: Handle::default(),
            current_block: None,
        });
        app.update();
        assert!(!shadows(&app, sun));

        app.world_mut().remove_resource::<ActiveDungeon>();
        app.update();
        assert!(shadows(&app, sun));
    }
}
