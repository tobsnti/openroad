//! Sharp pictures of the interface where they are drawn larger than they are
//! (`hud.sharp_pictures`): on a screen with scale factor 2, or in an enlarged HUD.
//!
//! Idea: Bevy draws every interface picture with one linear sample, which blurs an enlarged
//! one. Its shaders are embedded assets and stay so; no copy is kept here. Once they are
//! loaded, the one call that reads the picture is exchanged for ours, and our functions
//! (`sharp_pictures.wesl`, a Catmull-Rom filter) are appended. Only an enlarged picture pays:
//! 16 texel reads on top of the one sample. Text is drawn 1:1 and stays as it is.

use bevy::asset::AssetEventSystems;
use bevy::prelude::*;
use bevy::shader::{Shader, Source};

use crate::plugins::config::ClientConfig;

const OURS: &str = include_str!("sharp_pictures.wesl");

/// Bevy's shaders that draw pictures: the asset, its call that reads the picture, and ours.
const SHADERS: [(&str, &str, &str); 2] = [
    (
        "embedded://bevy_ui_render/ui.wesl",
        "textureSample(sprite_texture, sprite_sampler, in.uv)",
        "sharp_node_picture(sprite_texture, sprite_sampler, in.uv, in.point, in.size, \
         enabled(in.flags, TEXTURED))",
    ),
    (
        "embedded://bevy_ui_render/ui_texture_slice.wesl",
        "textureSample(sprite_texture, sprite_sampler, atlas_uv)",
        "sharp_slice_picture(sprite_texture, sprite_sampler, atlas_uv, in.atlas_rect, in.repeat)",
    ),
];

pub struct SharpPicturesPlugin;

impl Plugin for SharpPicturesPlugin {
    fn build(&self, app: &mut App) {
        let server = app.world().resource::<AssetServer>();
        let shaders = SHADERS.map(|(path, call, our_call)| PictureShader {
            shader: server.load(path),
            call,
            our_call,
            plain: None,
        });
        app.insert_resource(PictureShaders(shaders)).add_systems(
            PostUpdate,
            // in the frame a shader arrives, so that no pipeline is built with the plain one
            sharpen_as_configured.after(AssetEventSystems).run_if(
                on_message::<AssetEvent<Shader>>
                    .or_else(resource_exists_and_changed::<ClientConfig>),
            ),
        );
    }
}

#[derive(Resource)]
struct PictureShaders([PictureShader; 2]);

struct PictureShader {
    shader: Handle<Shader>,
    call: &'static str,
    our_call: &'static str,
    /// Bevy's own text while ours is in its place.
    plain: Option<Source>,
}

fn sharpen_as_configured(
    config: Res<ClientConfig>,
    mut picture_shaders: ResMut<PictureShaders>,
    mut shaders: ResMut<Assets<Shader>>,
) {
    for ours in &mut picture_shaders.0 {
        if config.hud.sharp_pictures == ours.plain.is_some() {
            continue;
        }
        let Some(mut shader) = shaders.get_mut(&ours.shader) else {
            continue;
        };
        if let Some(plain) = ours.plain.take() {
            shader.source = plain;
        } else if let Some(sharp) = sharpened(shader.source.as_str(), ours.call, ours.our_call) {
            let sharp = Source::Wesl(sharp.into());
            ours.plain = Some(std::mem::replace(&mut shader.source, sharp));
        } else {
            warn_once!("Bevy's interface shaders have changed: the pictures stay soft");
        }
    }
}

/// `source` with our call in the place of `call`, or none if that is not there exactly once.
fn sharpened(source: &str, call: &str, our_call: &str) -> Option<String> {
    let (before, after) = source.split_once(call)?;
    (!after.contains(call)).then(|| format!("{before}{our_call}{after}\n{OURS}"))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::shader::ShaderLoader;
    use bevy::ui_render::ui_texture_slice_pipeline::UiTextureSlicerPlugin;
    use bevy::ui_render::UiRenderPlugin;

    use super::*;

    fn sources(app: &App) -> Option<[String; 2]> {
        let shaders = app.world().resource::<Assets<Shader>>();
        let [node, slice] = &app.world().resource::<PictureShaders>().0;
        let source = |ours: &PictureShader| {
            let shader = shaders.get(&ours.shader)?;
            Some(shader.source.as_str().to_string())
        };
        Some([source(node)?, source(slice)?])
    }

    fn set(app: &mut App, on: bool) {
        let mut config = app.world_mut().resource_mut::<ClientConfig>();
        config.hud.sharp_pictures = on;
        app.update();
    }

    /// With the shaders of the Bevy we build with: each reads its picture in exactly one
    /// place. An update of Bevy that changes this fails here, and not on the screen.
    #[test]
    fn our_filter_goes_into_bevys_shaders_and_out_again() {
        let example = concat!(env!("CARGO_MANIFEST_DIR"), "/../config.example");
        let mut config = ClientConfig::from_file(example).expect("the example is a config");
        config.hud.sharp_pictures = false;
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            bevy::image::ImagePlugin::default(),
        ))
        .init_asset::<bevy::image::TextureAtlasLayout>()
        .init_asset::<Shader>()
        .init_asset_loader::<ShaderLoader>()
        .insert_resource(config)
        // `UiRenderPlugin` adds the slicer itself, but only where there is a renderer
        .add_plugins((UiRenderPlugin, UiTextureSlicerPlugin, SharpPicturesPlugin));
        for _ in 0..1000 {
            app.update();
            if sources(&app).is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let plain = sources(&app).expect("Bevy's shaders load");

        set(&mut app, true);
        let sharp = sources(&app).expect("they stay loaded");
        for (index, (path, call, our_call)) in SHADERS.into_iter().enumerate() {
            assert_eq!(plain[index].matches("textureSample").count(), 1, "{path}");
            assert_eq!(plain[index].matches(call).count(), 1, "{path}");
            assert!(!sharp[index].contains(call), "{path}");
            assert_eq!(sharp[index].matches(our_call).count(), 1, "{path}");
            assert!(sharp[index].ends_with(OURS), "{path}");
        }

        set(&mut app, false);
        assert_eq!(sources(&app).expect("they stay loaded"), plain);
    }
}
