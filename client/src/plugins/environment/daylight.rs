//! The light of the hour on what stands outside and brings a light picture along.
//!
//! The tools of the game baked such a picture for nearly every part of a building: the shadows
//! that fall on it and the lamps next to it. The original lays it over the texture and lights
//! both with two colours of the environment's profile, one on every side and one where the sun
//! falls (`sro_daylight.wesl`). While snow lies (`snow_cover`), what faces up turns towards the
//! ground's snow tile.

use std::collections::HashMap;

use bevy::asset::{AssetEventSystems, RenderAssetUsages};
use bevy::pbr::MaterialPlugin;
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
use bevy::render::storage::ShaderBuffer;
use bevy::render::RenderApp;

use crate::assets::bms::LightPicture;
use crate::assets::bmt::daylight::{DaylightExtension, SroDaylightMaterial};
use crate::assets::m::block_splat_material::TerrainSnowCover;
use crate::assets::m::tile_arrays::TerrainTileArrays;
use crate::assets::tile_layers::tile_array_slot;
use crate::plugins::dungeon::DungeonBlock;
use crate::plugins::texani::UvScrollSpeed;

/// The way to the sun, from the shadows that are baked on the ground: they stay where they are
/// all day, and so does the bright side of a wall. Each of the four lanterns on the square of
/// Jangan (`cj_jang_gaobj01.bsr`, region 25000) throws its shadow 1.16 to the west and 0.30 to
/// the south for a height of 1 (`97/168.t` in Map.pk2). Our west is +x.
const TO_SUN: Vec3 = Vec3::new(-0.743, 0.641, 0.192);

/// Where the Sun stands while it casts beside the baked shadows (`RenderMode::Hybrid`).
pub fn baked_sun() -> Transform {
    Transform::default().looking_to(-TO_SUN, Vec3::Y)
}

/// The light of the hour, in the colour values of the profile. The ground gets its colours too
/// (`write_terrain_daylight`), for the shadows of the characters.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, ExtractResource)]
#[extract_app(RenderApp)]
pub struct Daylight {
    /// On every side.
    pub sky: Vec3,
    /// Where the sun falls straight on a side.
    pub sun: Vec3,
    /// Whether light pictures are shown at all, as on the ground: not under a sun of our own.
    pub baked: bool,
}

impl Daylight {
    /// Sky and sun as the ground's shader reads them (`terrain_params[4]` and `[5]`).
    pub fn colors(&self) -> [[f32; 4]; 2] {
        [self.sky, self.sun].map(|color| color.extend(0.0).to_array())
    }

    /// Must match the struct of the same name in `sro_daylight.wesl`; `snow` is the ground's
    /// [`TerrainSnowCover::amount`].
    fn to_buffer(self, snow: f32) -> ShaderBuffer {
        let baked = if self.baked { 1.0 } else { 0.0 };
        let rows = [
            self.sky.extend(baked),
            self.sun.extend(0.0),
            TO_SUN.extend(0.0),
            Vec4::new(snow, 0.0, 0.0, 0.0),
        ];
        let rows = rows.map(|row| row.to_array()).to_vec();
        ShaderBuffer::new(rows, RenderAssetUsages::RENDER_WORLD)
    }
}

/// What the materials of the parts share.
#[derive(Resource)]
struct DaylightMaterials {
    daylight: Handle<ShaderBuffer>,
    /// The array and layer of the ground's snow tile, once snow has begun to settle
    /// (`share_snow_tile`).
    snow_array: Option<Handle<Image>>,
    snow_layer: u32,
    /// By the texture and the light picture of a part: the same house at another place shares
    /// its materials. The parts alone keep them alive.
    made: HashMap<(AssetId<StandardMaterial>, AssetId<Image>), AssetId<SroDaylightMaterial>>,
}

pub struct DaylightPlugin;

impl Plugin for DaylightPlugin {
    fn build(&self, app: &mut App) {
        let snow_changed = resource_exists_and_changed::<TerrainSnowCover>;
        app.add_plugins(MaterialPlugin::<SroDaylightMaterial>::default())
            .init_resource::<Daylight>()
            .add_systems(Startup, share_daylight)
            .add_systems(
                PostUpdate,
                (
                    share_snow_tile.run_if(snow_changed),
                    light_buildings,
                    write_daylight.run_if(resource_changed::<Daylight>.or_else(snow_changed)),
                )
                    .before(AssetEventSystems),
            );
    }
}

fn share_daylight(mut buffers: ResMut<Assets<ShaderBuffer>>, mut commands: Commands) {
    commands.insert_resource(DaylightMaterials {
        daylight: buffers.add(Daylight::default().to_buffer(0.0)),
        snow_array: None,
        snow_layer: 0,
        made: HashMap::new(),
    });
}

/// Bevy writes a buffer of the same size in place.
fn write_daylight(
    daylight: Res<Daylight>,
    snow: Option<Res<TerrainSnowCover>>,
    shared: Res<DaylightMaterials>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let snow = snow.map_or(0.0, |cover| cover.amount);
    if let Some(mut buffer) = buffers.get_mut(&shared.daylight) {
        *buffer = daylight.to_buffer(snow);
    }
}

/// Gives every part the ground's snow tile once snow begins to settle: only then has
/// `snow_cover` found which tile that is. That happens once a session, so it may rebuild every
/// material. The tile comes out of the arrays the ground draws with, not out of its own asset,
/// which is a single white texel (`assets::ddj`).
fn share_snow_tile(
    cover: Res<TerrainSnowCover>,
    arrays: Option<Res<TerrainTileArrays>>,
    mut shared: ResMut<DaylightMaterials>,
    mut materials: ResMut<Assets<SroDaylightMaterial>>,
) {
    if cover.amount <= 0.0 {
        return;
    }
    let (index, layer) = tile_array_slot(cover.tile);
    let array = arrays.and_then(|arrays| arrays.0.get(index).cloned());
    if array == shared.snow_array && layer == shared.snow_layer {
        return;
    }
    for (_, material) in materials.iter_mut() {
        material.extension.snow_array = array.clone();
        material.extension.snow_layer = layer;
    }
    shared.snow_array = array;
    shared.snow_layer = layer;
}

/// Give a part that brings its light picture the material that shows it, within the frame in
/// which it appears: later, Bevy would first make a pipeline for the plain one. In a dungeon
/// the picture is all the light there is (`dungeon::spawn::light_rooms`).
fn light_buildings(
    parts: Query<
        (Entity, &LightPicture, &MeshMaterial3d<StandardMaterial>),
        (Added<LightPicture>, Without<UvScrollSpeed>),
    >,
    parents: Query<&ChildOf>,
    rooms: Query<(), With<DungeonBlock>>,
    standard: Res<Assets<StandardMaterial>>,
    mut materials: ResMut<Assets<SroDaylightMaterial>>,
    mut shared: ResMut<DaylightMaterials>,
    mut commands: Commands,
) {
    if parts.is_empty() {
        return;
    }
    shared.made.retain(|_, id| materials.contains(*id));
    for (part, picture, plain) in &parts {
        if parents.iter_ancestors(part).any(|it| rooms.contains(it)) {
            continue;
        }
        let key = (plain.id(), picture.0.id());
        let made = shared.made.get(&key);
        let made = made.and_then(|id| materials.get_strong_handle(*id));
        let material = match (made, standard.get(&plain.0)) {
            (Some(made), _) => made,
            (None, Some(base)) => {
                let extension = DaylightExtension {
                    light_picture: picture.0.clone(),
                    daylight: shared.daylight.clone(),
                    snow_array: shared.snow_array.clone(),
                    snow_layer: shared.snow_layer,
                };
                let base = base.clone();
                let new = materials.add(SroDaylightMaterial { base, extension });
                shared.made.insert(key, new.id());
                new
            }
            (None, None) => continue,
        };
        commands
            .entity(part)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(material));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bevy takes a light's back as the way to it.
    #[test]
    fn the_baked_sun_shines_from_where_the_shadows_say() {
        assert!(baked_sun().back().distance(TO_SUN) < 1e-3);
    }

    #[test]
    fn a_part_outside_shows_its_light_picture() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<ShaderBuffer>()
            .init_asset::<StandardMaterial>()
            .init_asset::<SroDaylightMaterial>()
            .add_systems(Startup, share_daylight)
            .add_systems(Update, light_buildings);
        app.update();
        let mut plain = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
        let plain = MeshMaterial3d(plain.add(StandardMaterial::default()));
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        let pictures = [0, 1].map(|_| images.add(Image::default()));
        let picture = |i: usize| LightPicture(pictures[i].clone());

        let world = app.world_mut();
        let room = world.spawn(DungeonBlock { index: 0 }).id();
        let shop = world.spawn((plain.clone(), picture(0))).id();
        let same_shop = world.spawn((plain.clone(), picture(0))).id();
        let other_wall = world.spawn((plain.clone(), picture(1))).id();
        let tree = world.spawn(plain.clone()).id();
        let in_a_room = world.spawn((plain, picture(0), ChildOf(room))).id();
        app.update();

        let world = app.world();
        let daylit = |part| world.get::<MeshMaterial3d<SroDaylightMaterial>>(part);
        let still_plain = |part| {
            world
                .get::<MeshMaterial3d<StandardMaterial>>(part)
                .is_some()
        };
        for part in [shop, same_shop, other_wall] {
            assert!(daylit(part).is_some() && !still_plain(part));
        }
        for part in [tree, in_a_room] {
            assert!(daylit(part).is_none() && still_plain(part));
        }
        assert_eq!(daylit(shop), daylit(same_shop), "one draw call for both");
        assert_ne!(daylit(shop), daylit(other_wall));
        let materials = world.resource::<Assets<SroDaylightMaterial>>();
        let wall = materials.get(&daylit(other_wall).unwrap().0).unwrap();
        assert_eq!(wall.extension.light_picture, pictures[1]);
    }

    #[test]
    fn a_part_gets_the_snow_tile_once_snow_settles() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<ShaderBuffer>()
            .init_asset::<StandardMaterial>()
            .init_asset::<SroDaylightMaterial>()
            .add_systems(Startup, share_daylight)
            .add_systems(Update, (share_snow_tile, light_buildings).chain());
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        let arrays = [0, 1, 2, 3].map(|_| images.add(Image::default()));
        let [picture, other_picture] = [0, 1].map(|_| images.add(Image::default()));
        let world = app.world_mut();
        world.insert_resource(TerrainTileArrays(arrays.clone()));
        world.insert_resource(TerrainSnowCover {
            amount: 0.0,
            tile: 300,
        });
        let mut plain = world.resource_mut::<Assets<StandardMaterial>>();
        let plain = MeshMaterial3d(plain.add(StandardMaterial::default()));
        let early = world.spawn((plain.clone(), LightPicture(picture))).id();
        app.update();

        let tile_of = |app: &App, part| {
            let world = app.world();
            let material = world.get::<MeshMaterial3d<SroDaylightMaterial>>(part);
            let materials = world.resource::<Assets<SroDaylightMaterial>>();
            let material = materials.get(&material.unwrap().0).unwrap();
            let extension = &material.extension;
            (extension.snow_array.clone(), extension.snow_layer)
        };
        assert_eq!(tile_of(&app, early), (None, 0), "no snow yet, no tile");

        app.world_mut().resource_mut::<TerrainSnowCover>().amount = 0.01;
        app.update();
        // tile 300 is layer 44 of the second array
        let snow = (Some(arrays[1].clone()), 44);
        assert_eq!(tile_of(&app, early), snow);
        let late = (plain, LightPicture(other_picture));
        let late = app.world_mut().spawn(late).id();
        app.update();
        assert_eq!(tile_of(&app, late), snow, "made after the snow came");
    }
}

/// The whole way to the screen, on the graphics card: run as in `assets::bmt::bc1_gpu`.
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    use std::time::{Duration, Instant};

    use bevy::camera::{RenderTarget, ScalingMode};
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
    use bevy::render::view::Tonemapping;
    use bevy::window::ExitCondition;
    use bevy::winit::WinitPlugin;

    use super::*;

    const WALLS: usize = 4;
    const BEHIND: [u8; 3] = [255, 0, 255];

    #[derive(Resource, Default)]
    struct Shot(Option<Image>);

    /// The colour in the middle of each wall, as soon as all of them are drawn.
    fn colors(app: &mut App, target: &Handle<Image>) -> [[u8; 3]; WALLS] {
        let start = Instant::now();
        loop {
            for _ in 0..20 {
                app.update();
                std::thread::sleep(Duration::from_millis(5));
            }
            app.world_mut()
                .spawn(Screenshot::image(target.clone()))
                .observe(|event: On<ScreenshotCaptured>, mut shot: ResMut<Shot>| {
                    shot.0 = Some(event.image.clone());
                });
            let shot = loop {
                app.update();
                if let Some(shot) = app.world_mut().resource_mut::<Shot>().0.take() {
                    break shot;
                }
                assert!(start.elapsed() < Duration::from_secs(60), "nothing drawn");
            };
            let data = shot.data.unwrap();
            let colors = std::array::from_fn(|wall| {
                let at = (16 * 32 * WALLS + wall * 32 + 16) * 4;
                [data[at], data[at + 1], data[at + 2]]
            });
            if !colors.contains(&BEHIND) {
                return colors;
            }
        }
    }

    #[test]
    #[ignore = "requires a graphics adapter; run with --ignored --nocapture"]
    fn a_wall_shows_its_texture_times_its_light_picture_times_the_light_of_the_hour() {
        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: format!("{}/../assets", env!("CARGO_MANIFEST_DIR")),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .add_plugins(DaylightPlugin)
        .init_resource::<Shot>();
        app.finish();
        app.cleanup();

        let (texture, picture) = ([230, 180, 120], [150, 140, 200]);
        let (sky, sun) = (Vec3::new(0.4, 0.45, 0.5), Vec3::new(0.8, 0.5, 0.3));
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        let mut plain = |[r, g, b]: [u8; 3]| {
            images.add(Image::new_fill(
                Extent3d::default(),
                TextureDimension::D2,
                &[r, g, b, 255],
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::RENDER_WORLD,
            ))
        };
        let [wall, light] = [texture, picture].map(&mut plain);
        let size = 32 * WALLS as u32;
        let format = TextureFormat::Rgba8UnormSrgb;
        let target = images.add(Image::new_target_texture(size, 32, format, None));
        let mut materials = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
        let wall = materials.add(StandardMaterial {
            base_color_texture: Some(wall),
            reflectance: 0.0,
            ..default()
        });
        // Towards the sun, across it, away from it, and once more the first without a picture.
        let across = TO_SUN.any_orthogonal_vector();
        for (i, normal) in [TO_SUN, across, -TO_SUN, TO_SUN].into_iter().enumerate() {
            let mesh = Mesh::from(Rectangle::new(0.9, 0.9))
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![normal.to_array(); 4])
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, vec![[0.5, 0.5]; 4]);
            let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
            let place = Transform::from_xyz(i as f32 - 1.5, 0.0, 0.0);
            let part = (Mesh3d(mesh), MeshMaterial3d(wall.clone()), place);
            let mut part = app.world_mut().spawn(part);
            if i < 3 {
                part.insert(LightPicture(light.clone()));
            }
        }
        let [r, g, b] = BEHIND;
        app.world_mut().spawn((
            Camera3d::default(),
            RenderTarget::Image(target.clone().into()),
            Camera {
                clear_color: ClearColorConfig::Custom(Color::srgb_u8(r, g, b)),
                ..default()
            },
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::Fixed {
                    width: WALLS as f32,
                    height: 1.0,
                },
                ..OrthographicProjection::default_3d()
            }),
            Transform::from_xyz(0.0, 0.0, 10.0),
            Tonemapping::None,
            Msaa::Off,
        ));

        app.insert_resource(Daylight {
            sky,
            sun,
            baked: true,
        });
        let shown = colors(&mut app, &target);
        let linear = |[r, g, b]: [u8; 3]| Color::srgb_u8(r, g, b).to_linear().to_vec3();
        for (wall, facing) in [1.0, 0.0, 0.0].into_iter().enumerate() {
            let light = (sky + sun * facing).min(Vec3::ONE);
            let light = Color::srgb_from_array(light.to_array()).to_linear();
            let expected = linear(texture) * linear(picture) * light.to_vec3();
            let expected = Color::linear_rgb(expected.x, expected.y, expected.z).to_srgba();
            let expected = expected.to_u8_array_no_alpha();
            let off = |i: usize| shown[wall][i].abs_diff(expected[i]);
            assert!(
                (0..3).all(|i| off(i) <= 2),
                "{wall}: {shown:?} {expected:?}"
            );
        }

        // Under a sun of our own a wall looks as it would without a picture.
        app.world_mut().resource_mut::<Daylight>().baked = false;
        let shown = colors(&mut app, &target);
        assert_eq!(shown[0], shown[3]);
    }
}
