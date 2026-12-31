//! Who walks over sand or snow leaves footprints, which lie there for twenty seconds
//! [F OpenVSRO, e404152d5].
//!
//! The prints of one ground share a mesh and a material, so that they are drawn together. Only
//! those of the walkers near the player are laid, and a crowd wears out the oldest ones.

use std::collections::VecDeque;
use std::f32::consts::PI;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::assets::ifo::tile::TileType;
use crate::commands::SkeletonBinding;
use crate::plugins::animation_sounds::Footfall;
use crate::plugins::nav::decal::DECAL_LIFT;
use crate::plugins::nav::ground::Ground;
use crate::plugins::nav::NavMeshRaycast;
use crate::plugins::player::Player;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::SceneState;

/// How wide and how long a print is.
const SIZE: Vec2 = Vec2::new(2.0, 3.5);
/// How far the toes point outward, in radians.
const OUTWARD: f32 = PI / 40.0;
const LIFE_SECS: f32 = 20.0;
const FADE_SECS: f32 = 1.02;
/// In how many steps a print fades.
const SHADES: usize = 8;
/// Who is farther away from the player leaves no prints.
const NEAR: f32 = 200.0;
const MOST: usize = 600;

/// The materials of the prints on one ground, the faintest first.
type Shades = [Handle<StandardMaterial>; SHADES];

#[derive(Resource)]
struct Prints {
    mesh: Handle<Mesh>,
    sand: Shades,
    snow: Shades,
    /// The oldest first.
    lying: VecDeque<Print>,
}

struct Print {
    entity: Entity,
    /// When its foot came down, in the seconds of the app.
    since: f32,
    is_snow: bool,
}

pub(super) fn plugin(app: &mut App) {
    app.add_message::<Footfall>()
        .add_systems(Startup, prepare)
        // A foot came down in the last frame, and its bone is still there.
        .add_systems(Update, (leave, wear_out).chain());
}

fn prepare(
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let mut shades = |picture: &'static str| -> Shades {
        let picture = asset_server.load(picture);
        std::array::from_fn(|shade| {
            let alpha = (shade + 1) as f32 / SHADES as f32;
            materials.add(StandardMaterial {
                base_color: Color::WHITE.with_alpha(alpha),
                base_color_texture: Some(picture.clone()),
                alpha_mode: AlphaMode::Blend,
                perceptual_roughness: 1.0,
                reflectance: 0.0,
                // The print of a right foot is a mirrored one.
                cull_mode: None,
                ..default()
            })
        })
    };
    commands.insert_resource(Prints {
        sand: shades("media://effect/footstep_sand.ddj"),
        snow: shades("media://effect/footstep_snow.ddj"),
        mesh: meshes.add(Plane3d::new(Vec3::Y, Vec2::splat(0.5))),
        lying: VecDeque::new(),
    });
}

#[allow(clippy::too_many_arguments)]
fn leave(
    mut footfalls: MessageReader<Footfall>,
    skeletons: Query<&SkeletonBinding>,
    places: Query<&GlobalTransform>,
    players: Query<&GlobalTransform, With<Player>>,
    ground: Ground,
    nav: NavMeshRaycast,
    time: Res<Time>,
    mut prints: ResMut<Prints>,
    mut commands: Commands,
) {
    let Ok(player) = players.single() else {
        footfalls.clear();
        return;
    };
    for foot in footfalls.read() {
        let is_snow = match ground.under(foot.who) {
            Some(TileType::Sand) => false,
            Some(TileType::Snow) => true,
            _ => continue,
        };
        let toe_name = if foot.is_right {
            "Bip01 R Toe0"
        } else {
            "Bip01 L Toe0"
        };
        let toe = skeletons.get(foot.body).ok();
        let toe = toe.and_then(|skeleton| places.get(*skeleton.bones.get(toe_name)?).ok());
        let (Some(toe), Ok(who)) = (toe, places.get(foot.who)) else {
            continue;
        };
        let toe = toe.translation();
        if toe.distance_squared(player.translation()) > NEAR * NEAR {
            continue;
        }
        let height = |at: Vec2| nav.surface_height(at);
        let Some(place) = lay(toe, who.rotation() * Vec3::NEG_Z, foot.is_right, height) else {
            continue;
        };
        let shades = if is_snow { &prints.snow } else { &prints.sand };
        let print = commands.spawn((
            Mesh3d(prints.mesh.clone()),
            MeshMaterial3d(shades[SHADES - 1].clone()),
            place,
            NotShadowCaster,
            DespawnOnExit(SceneState::GameWorld),
        ));
        let entity = print.id();
        prints.lying.push_back(Print {
            entity,
            since: time.elapsed_secs(),
            is_snow,
        });
    }
}

/// Where the print of a foot lies whose walker looks along `way`: on the slope that the ground
/// has at its edges.
fn lay(
    toe: Vec3,
    way: Vec3,
    is_right: bool,
    height: impl Fn(Vec2) -> Option<f32>,
) -> Option<Transform> {
    let (outward, mirrored) = if is_right {
        (-OUTWARD, -1.0)
    } else {
        (OUTWARD, 1.0)
    };
    let way = Quat::from_rotation_y(outward) * way.with_y(0.0).normalize_or(Vec3::NEG_Z);
    let along = way * SIZE.y / 2.0;
    let across = way.cross(Vec3::Y) * SIZE.x / 2.0;
    let edge = |offset: Vec3| {
        let edge = toe + offset;
        Some(edge.with_y(height(edge.xz())? + DECAL_LIFT))
    };
    let (front, back) = (edge(along)?, edge(-along)?);
    let across = edge(across)? - edge(-across)?;
    let along = front - back;
    let place = Transform::from_translation(front.midpoint(back));
    let place = place.looking_to(along, across.cross(along));
    Some(place.with_scale(Vec3::new(mirrored * SIZE.x, 1.0, SIZE.y)))
}

/// The oldest prints fade, and are gone. So are all of them when a teleport moves the origin
/// of the world, which would carry them along.
fn wear_out(
    time: Res<Time>,
    origin: Res<WorldOrigin>,
    mut prints: ResMut<Prints>,
    mut materials: Query<&mut MeshMaterial3d<StandardMaterial>>,
    mut commands: Commands,
) {
    let left = |print: &Print| print.since + LIFE_SECS - time.elapsed_secs();
    while let Some(oldest) = prints.lying.front() {
        let lies_on = left(oldest) > 0.0 && prints.lying.len() <= MOST;
        if lies_on && !origin.is_changed() {
            break;
        }
        commands.entity(oldest.entity).try_despawn();
        prints.lying.pop_front();
    }
    let lying = prints.lying.iter();
    for print in lying.take_while(|print| left(print) < FADE_SECS) {
        let shades = if print.is_snow {
            &prints.snow
        } else {
            &prints.sand
        };
        let shade = &shades[(left(print) / FADE_SECS * SHADES as f32) as usize];
        if let Ok(mut material) = materials.get_mut(print.entity) {
            if material.0 != *shade {
                material.0 = shade.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::app::TaskPoolPlugin;

    use super::*;
    use crate::assets::bms::BmsAsset;
    use crate::assets::ifo::IFOAsset;
    use crate::assets::nvm::NvmAsset;
    use crate::plugins::nav::ground::tests::spawn_ground;
    use crate::plugins::nav::NavLocation;

    /// An app in which somebody `away` from the player has set down both feet on this ground.
    fn walked(ground: TileType, away: f32) -> App {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default(), plugin))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<BmsAsset>()
            .init_asset::<IFOAsset>()
            .init_asset::<NvmAsset>()
            .init_resource::<Time>()
            .init_resource::<WorldOrigin>();
        spawn_ground(&mut app, ground);
        let here = GlobalTransform::from_xyz(-500.0, 0.0, 500.0);
        let there = GlobalTransform::from_xyz(-500.0 - away, 0.0, 500.0);
        let world = app.world_mut();
        world.spawn((Player, here));
        let who = world.spawn((there, NavLocation::Terrain)).id();
        let toes = ["Bip01 L Toe0", "Bip01 R Toe0"].map(str::to_string);
        let bones = toes.map(|toe| (toe, world.spawn(there).id()));
        let body = SkeletonBinding {
            bones: bones.into_iter().collect(),
            bind_poses: default(),
        };
        let body = world.spawn(body).id();
        app.update();
        let feet = [false, true].map(|is_right| Footfall {
            who,
            body,
            is_right,
        });
        app.world_mut().write_message_batch(feet);
        app.update();
        app
    }

    /// Whether each print is that of a right foot, and its material.
    fn prints(app: &mut App) -> Vec<(bool, Handle<StandardMaterial>)> {
        let world = app.world_mut();
        let mut prints = world.query::<(&Transform, &MeshMaterial3d<StandardMaterial>)>();
        let prints = prints.iter(world);
        prints
            .map(|(place, material)| (place.scale.x < 0.0, material.0.clone()))
            .collect()
    }

    #[test]
    fn feet_leave_prints_in_sand_and_snow_near_the_player() {
        let fresh = |ground, away| {
            let mut app = walked(ground, away);
            let lying = prints(&mut app);
            let shades = app.world().resource::<Prints>();
            let is = |(is_right, material): &(bool, _)| {
                let grounds = [&shades.sand, &shades.snow];
                (*is_right, grounds.map(|it| it[SHADES - 1] == *material))
            };
            lying.iter().map(is).collect::<Vec<_>>()
        };
        let (sand, snow) = ([true, false], [false, true]);
        assert_eq!(fresh(TileType::Sand, 0.0), [(false, sand), (true, sand)]);
        assert_eq!(fresh(TileType::Snow, 150.0), [(false, snow), (true, snow)]);
        assert!(fresh(TileType::Snow, 250.0).is_empty());
        assert!(fresh(TileType::Grass, 0.0).is_empty());
    }

    #[test]
    fn a_print_fades_and_is_gone_after_twenty_seconds() {
        let mut app = walked(TileType::Sand, 0.0);
        let mut after = |seconds: f32| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(seconds));
            app.update();
            let lying = prints(&mut app);
            let shades = &app.world().resource::<Prints>().sand;
            let shade = |(_, material): &(bool, _)| shades.iter().position(|it| it == material);
            lying.iter().filter_map(shade).collect::<Vec<_>>()
        };
        assert_eq!(after(18.9), [7, 7]);
        assert_eq!(after(0.6), [3, 3]);
        assert!(after(0.6).is_empty());
    }

    #[test]
    fn a_teleport_leaves_no_prints_behind() {
        let mut app = walked(TileType::Snow, 0.0);
        assert_eq!(prints(&mut app).len(), 2);
        app.world_mut().resource_mut::<WorldOrigin>().0.x += 1920.0;
        app.update();
        assert!(prints(&mut app).is_empty());
    }

    #[test]
    fn a_print_lies_on_the_slope_with_its_toes_outward() {
        // The land rises toward -Z.
        let lie = |is_right| lay(Vec3::ZERO, Vec3::NEG_Z, is_right, |at| Some(-at.y)).unwrap();
        for (print, outward) in [(lie(false), -OUTWARD), (lie(true), OUTWARD)] {
            let toes = Vec3::new(outward.sin(), outward.cos(), -outward.cos());
            assert!(print.forward().abs_diff_eq(toes.normalize(), 1e-4));
            assert!(print.up().dot(Vec3::new(0.0, 1.0, 1.0)) > 1.4);
            assert!(print.translation.abs_diff_eq(Vec3::Y * DECAL_LIFT, 1e-4));
        }
    }
}
