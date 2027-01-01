//! The player's brightness, contrast and saturation of the world (`graphics.picture`).
//!
//! Bevy's `ColorGrading` works inside each material's shader and only with a tonemapping curve.
//! Ours is `none` by default, and the effect shaders (`sro_effect.wesl` and its instanced twin)
//! never call the curve, so it would miss surfaces. This is one pass over the finished picture of
//! a world camera instead, which treats all of them alike; the windows and the HUD are drawn by
//! the UI camera afterwards and keep their colours.

use bevy::anti_alias::contrast_adaptive_sharpening::cas;
use bevy::core_pipeline::fullscreen_material::{
    FullscreenMaterial, FullscreenMaterialBindGroup, FullscreenMaterialPlugin,
};
use bevy::core_pipeline::Core3dSystems;
use bevy::ecs::schedule::ScheduleConfigs;
use bevy::ecs::system::BoxedSystem;
use bevy::prelude::*;
use bevy::render::extract_component::{ComponentUniforms, ExtractComponent};
use bevy::render::render_resource::{BufferId, ShaderType};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::shader::ShaderRef;

use crate::plugins::config::graphics::PictureSettings;

/// On a camera whose picture the player has changed; a neutral one carries none and so has no
/// pass. Must match the struct of the same name in `picture_controls.wesl`.
#[derive(Component, ExtractComponent, ShaderType, Clone, Copy, Debug, Default, PartialEq)]
#[extract_app(RenderApp)]
pub struct PictureControls {
    brightness: f32,
    contrast: f32,
    saturation: f32,
    /// GL wants uniform structs in multiples of 16 bytes.
    pad: f32,
}

impl PictureControls {
    /// `None` when the settings leave the picture as it is.
    pub fn from_settings(settings: PictureSettings) -> Option<Self> {
        let settings = settings.usable();
        (settings != PictureSettings::default()).then_some(Self {
            brightness: settings.brightness,
            contrast: settings.contrast,
            saturation: settings.saturation,
            pad: 0.0,
        })
    }
}

impl FullscreenMaterial for PictureControls {
    fn fragment_shader() -> ShaderRef {
        "shaders/picture_controls.wesl".into()
    }

    /// Last of the post-processing: behind the tonemapping, the edge smoothing and the
    /// sharpening, which orders itself behind both.
    fn schedule_configs(system: ScheduleConfigs<BoxedSystem>) -> ScheduleConfigs<BoxedSystem> {
        system.in_set(Core3dSystems::PostProcess).after(cas)
    }
}

pub struct PicturePlugin;

impl Plugin for PicturePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FullscreenMaterialPlugin::<PictureControls>::default());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(
                Render,
                drop_stale_bind_groups.in_set(RenderSystems::PrepareResourcesFlush),
            );
        }
    }
}

/// Bevy 0.20.1 rebuilds the pass's bind groups only when the camera's textures change
/// (`fullscreen_material.rs`, `prepare_bind_groups`), but it replaces the shared uniform buffer
/// when one more camera carries the component. The older camera would keep the old buffer, and
/// its new offset may lie past that buffer's end. Dropped here, they are built anew.
fn drop_stale_bind_groups(
    uniforms: Option<Res<ComponentUniforms<PictureControls>>>,
    views: Query<Entity, With<FullscreenMaterialBindGroup<PictureControls>>>,
    mut bound: Local<Option<BufferId>>,
    mut commands: Commands,
) {
    let buffer = uniforms.and_then(|uniforms| uniforms.uniforms().buffer().map(|b| b.id()));
    if *bound == buffer {
        return;
    }
    *bound = buffer;
    for view in &views {
        commands
            .entity(view)
            .remove::<FullscreenMaterialBindGroup<PictureControls>>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_neutral_picture_asks_for_no_pass() {
        let neutral = PictureSettings::default();
        assert_eq!(PictureControls::from_settings(neutral), None);
        let unusable = PictureSettings {
            contrast: f32::NAN,
            ..neutral
        };
        assert_eq!(PictureControls::from_settings(unusable), None);
        let darker = PictureSettings {
            brightness: 0.7,
            ..neutral
        };
        let controls = PictureControls::from_settings(darker).expect("a pass");
        assert_eq!(controls.brightness, 0.7);
        assert_eq!((controls.contrast, controls.saturation), (1.0, 1.0));
    }
}
