use bevy::asset::{Asset, Handle};
use bevy::image::Image;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::StandardMaterial;
use bevy::reflect::TypePath;
use bevy::render::render_resource::AsBindGroup;
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

/// A part of a building in the light of the hour (`plugins::environment::daylight`): its texture
/// times its light picture times the light that falls on the side it faces. Bevy's `Lightmap`
/// has the light in the picture alone, the same at every hour and on every side.
pub type SroDaylightMaterial = ExtendedMaterial<StandardMaterial, DaylightExtension>;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct DaylightExtension {
    /// Lies over the part by its second texture coordinates.
    #[texture(100)]
    #[sampler(101)]
    pub light_picture: Handle<Image>,
    /// One buffer for all parts, so that a new hour rebuilds none of their materials.
    #[storage(102, read_only, visibility(fragment))]
    pub daylight: Handle<ShaderBuffer>,
    /// The ground's snow tile, laid over what faces up while snow lies
    /// (`plugins::environment::snow_cover`); Bevy's white fallback until snow first settles.
    #[texture(103)]
    #[sampler(104)]
    pub snow_tile: Option<Handle<Image>>,
}

impl MaterialExtension for DaylightExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/sro_daylight.wesl".into()
    }
}
