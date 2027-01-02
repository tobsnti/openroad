use bevy::asset::{Asset, Handle};
use bevy::image::Image;
use bevy::math::{Vec2, Vec3};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::StandardMaterial;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::plugins::texani::SecondTexture;

// Idea: TexAni resources (waterfalls, dungeon canal water — every .bsr with
// a TexAni mod, see `SroResource::texani_mods`) continuously scroll their
// material UVs. The original client applies a D3D texture-transform matrix
// scaled by time each frame; in all observed data the matrix is a pure UV
// translation, so this extension keeps the full standard PBR pipeline and
// swaps the fragment shader for one that offsets the UVs by
// `uv_speed * globals.time` before sampling — shader-clock driven, so a
// single shared material animates every instance with zero per-frame CPU
// or bind-group churn (unlike mutating `StandardMaterial::uv_transform`).
//
// Some of them carry a second texture over the first, which scrolls by itself: it covers part of
// the lit colour and leaves the alpha alone.
pub type SroUvScrollMaterial = ExtendedMaterial<StandardMaterial, UvScrollExtension>;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub struct UvScrollExtension {
    #[uniform(100)]
    pub settings: UvScrollSettings,
    #[texture(101)]
    #[sampler(102)]
    pub second_texture: Option<Handle<Image>>,
}

impl UvScrollExtension {
    pub fn new(uv_speed: Vec2, second: Option<&SecondTexture>) -> Self {
        Self {
            settings: UvScrollSettings {
                uv_speed,
                second_uv_speed: second.map_or(Vec2::ZERO, |second| second.uv_speed),
                second_weight: second.map_or(0.0, |second| second.weight.unwrap_or(BY_ITS_ALPHA)),
                ..Default::default()
            },
            second_texture: second.map(|second| second.image.clone()),
        }
    }
}

/// `second_weight` of a texture that covers as much as its own alpha says.
const BY_ITS_ALPHA: f32 = -1.0;

/// Std140 layout, field order must match the `UvScrollSettings` struct in
/// `sro_uv_scroll.wesl`.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct UvScrollSettings {
    /// UV scroll speed in uv/sec, from the TexAni matrix translation
    /// (negative V = the texture flows down the mesh).
    pub uv_speed: Vec2,
    pub second_uv_speed: Vec2,
    /// The share of the colour the second texture covers; 0 without one, [`BY_ITS_ALPHA`].
    pub second_weight: f32,
    pub _padding: Vec3,
}

impl MaterialExtension for UvScrollExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/sro_uv_scroll.wesl".into()
    }
}
