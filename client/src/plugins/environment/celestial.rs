// Idea: the sun and moon are unlit, additively blended quads riding the day-cycle circle
// (the same `(t - 0.25) * TAU` angle that drives the directional light, but *unclamped* —
// the billboard genuinely sets and rises while the light's pitch stays floored above the
// horizon, see `apply_environment`). They sit between the gradient sky cuboid and the
// cloud layers, re-centered on the active camera every frame like the rest of the skybox.
// Textures come from the user's own Map.pk2 (the exact archive layout varies by client
// version), so a missing/failed texture just keeps the billboard hidden with a one-shot
// warning instead of failing the load screen — which is also why these are lazy
// `asset_server.load`s and not part of the `MapsAssets` collection. Additive blending
// makes the textures' black background transparent for free. The sun quad is tinted by
// the profile's SunColor graph in `apply_environment`.

use std::f32::consts::TAU;

use bevy::asset::LoadState;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use super::TimeOfDay;
use crate::plugins::dungeon::ActiveDungeon;
use crate::GameState;

// Map.pk2 keeps these under `sun/`: the sun is authored as lens-flare sprites
// (`lens1`–`lens8`; `lens3` is the main 256x256 disc/glow used here — compositing the
// full flare chain is future work), and the moon as 30 lunar-phase textures.
const SUN_TEXTURE_PATH: &str = "map://sun/lens3.ddj";

/// One a day. The original does not begin anew with the 30th day of a server, so from
/// then on it has no moon [F OpenVSRO, e404152d5]; this one does.
const MOON_PHASES: u16 = 30;
/// The new moon is not drawn [F OpenVSRO, e404152d5].
const NEW_MOON: u16 = 29;

fn moon_texture_path(day: u16) -> String {
    format!("map://sun/moon{:02}.ddj", day % MOON_PHASES + 1)
}
/// Distance from the camera — deliberately *below* the cloud discs' 14k/17k heights so
/// the transparent-phase sort draws sun and moon after (over) the clouds: additively
/// blended, they read as glowing through the cloud layer instead of being swallowed by
/// it. Terrain still occludes them normally via the depth test.
const CELESTIAL_DISTANCE: f32 = 10_000.0;
const SUN_SIZE: f32 = 1_500.0;
const MOON_SIZE: f32 = 1_100.0;
/// Transparent-phase sort bias: Bevy sorts by view-space depth of the mesh *origin*
/// plus this bias (bigger = drawn later). The cloud discs' origins float almost
/// directly above the camera — nearly zero forward depth — so without biases they
/// always sort "closest" and composite over the sun/moon. The sky stack is pinned to
/// the very back of the phase instead: clouds first (see `spawn_cloud_layer`), then
/// these discs, then all regular world transparents.
pub const CELESTIAL_DEPTH_BIAS: f32 = -900_000.0;
/// Additive discs only ever add their texture onto the sky behind them; at plain white
/// they wash out against anything brighter than a night sky.
pub const SUN_TINT_BOOST: f32 = 4.0;
const MOON_TINT_BOOST: f32 = 3.0;

#[derive(Clone, Copy, PartialEq)]
pub enum CelestialKind {
    Sun,
    Moon,
}

#[derive(Component)]
pub struct CelestialBody {
    pub kind: CelestialKind,
    path: String,
    texture: Handle<Image>,
    warned_missing: bool,
}

/// Material handles so `apply_environment` can tint the sun disc by the SunColor graph, and
/// the moon can change.
#[derive(Resource)]
pub struct CelestialMaterials {
    pub sun: Handle<StandardMaterial>,
    moon: Handle<StandardMaterial>,
}

/// Direction from the camera toward the sun for a day-cycle time `t` (unclamped; goes
/// below the horizon at night).
pub fn sun_direction(t: f32) -> Vec3 {
    let theta = (t - 0.25) * TAU;
    Vec3::new(0.0, theta.sin(), theta.cos())
}

/// The same toward the moon. It stands highest at midnight and is a fifth faster than the
/// sun, so it comes up after sunset and is gone before sunrise [F OpenVSRO, e404152d5].
fn moon_direction(t: f32) -> Vec3 {
    let since_sunset = (t - 0.75).rem_euclid(1.0);
    let theta = ((since_sunset - 0.25) * 1.2 + 0.25) * TAU;
    Vec3::new(0.0, theta.sin(), theta.cos())
}

/// Whether the moon is drawn. In the afternoon its fast way would bring it up a second time
/// [F OpenVSRO, e404152d5].
fn moon_is_out(tod: &TimeOfDay) -> bool {
    tod.day % MOON_PHASES != NEW_MOON && !(0.5..=0.75).contains(&tod.t)
}

/// Night while the sun is below the horizon. The one day/night predicate of the
/// client, so nothing that reacts to the hour can disagree with the sky.
pub fn is_night(t: f32) -> bool {
    sun_direction(t).y <= 0.0
}

pub struct CelestialPlugin;

impl Plugin for CelestialPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(GameState::Game), spawn_celestials)
            .add_systems(
                Update,
                (
                    position_celestials,
                    change_moon,
                    // A dungeon hides the sky and all that is in it.
                    update_celestial_visibility.run_if(not(resource_exists::<ActiveDungeon>)),
                )
                    .run_if(in_state(GameState::Game)),
            );
    }
}

fn spawn_celestials(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    asset_server: Res<AssetServer>,
    tod: Res<TimeOfDay>,
) {
    let mut spawn =
        |kind: CelestialKind, path: String, size: f32, color: Color, name: &'static str| {
            let texture: Handle<Image> = asset_server.load(path.clone());
            let material = materials.add(StandardMaterial {
                base_color: color,
                base_color_texture: Some(texture.clone()),
                unlit: true,
                alpha_mode: AlphaMode::Add,
                cull_mode: None,
                depth_bias: CELESTIAL_DEPTH_BIAS,
                ..default()
            });
            let material_handle = material.clone();
            commands.spawn((
                Mesh3d(meshes.add(Mesh::from(Rectangle::from_size(Vec2::splat(size))))),
                MeshMaterial3d(material),
                Transform::default(),
                Visibility::Hidden,
                NotShadowCaster,
                CelestialBody {
                    kind,
                    path,
                    texture,
                    warned_missing: false,
                },
                Name::from(name),
            ));
            material_handle
        };

    let sun_material = spawn(
        CelestialKind::Sun,
        SUN_TEXTURE_PATH.to_string(),
        SUN_SIZE,
        Color::LinearRgba(LinearRgba::WHITE * SUN_TINT_BOOST),
        "Sun disc",
    );
    let moon_material = spawn(
        CelestialKind::Moon,
        moon_texture_path(tod.day),
        MOON_SIZE,
        Color::LinearRgba(LinearRgba::WHITE * MOON_TINT_BOOST),
        "Moon disc",
    );
    commands.insert_resource(CelestialMaterials {
        sun: sun_material,
        moon: moon_material,
    });
}

/// Every day has another moon.
fn change_moon(
    tod: Res<TimeOfDay>,
    celestials: Res<CelestialMaterials>,
    asset_server: Res<AssetServer>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut bodies: Query<&mut CelestialBody>,
) {
    let path = moon_texture_path(tod.day);
    let mut moons = bodies.iter_mut();
    let Some(mut moon) = moons.find(|body| body.kind == CelestialKind::Moon && body.path != path)
    else {
        return;
    };
    moon.texture = asset_server.load(path.clone());
    moon.path = path;
    if let Some(mut material) = materials.get_mut(&celestials.moon) {
        material.base_color_texture = Some(moon.texture.clone());
    }
}

fn position_celestials(
    camera_query: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut bodies: Query<(&CelestialBody, &mut Transform)>,
    tod: Res<TimeOfDay>,
) {
    let Some(camera_position) = camera_query
        .iter()
        .find(|(camera, _)| camera.is_active)
        .map(|(_, transform)| transform.translation())
    else {
        return;
    };

    for (body, mut transform) in &mut bodies {
        let dir = match body.kind {
            CelestialKind::Sun => sun_direction(tod.t),
            CelestialKind::Moon => moon_direction(tod.t),
        };
        transform.translation = camera_position + dir * CELESTIAL_DISTANCE;
        // Billboard: the quad's plane faces the camera (cull is off, so orientation of the
        // normal doesn't matter).
        transform.look_at(camera_position, Vec3::Y);
    }
}

/// Shows a body once its texture loaded; a failed load warns once and keeps it hidden,
/// since the PK2 path can differ per client version.
fn update_celestial_visibility(
    asset_server: Res<AssetServer>,
    tod: Res<TimeOfDay>,
    mut bodies: Query<(&mut CelestialBody, &mut Visibility)>,
) {
    for (mut body, mut visibility) in &mut bodies {
        let load_state = asset_server
            .get_load_state(&body.texture)
            .unwrap_or(LoadState::NotLoaded);
        let loaded = load_state.is_loaded();
        if load_state.is_failed() && !body.warned_missing {
            body.warned_missing = true;
            warn!(
                "celestial texture '{}' not found in the PK2 archives; billboard stays hidden \
                 (find the real path with: make pk2 list PK2=$SRO_PATH/Map.pk2)",
                body.path
            );
        }
        let is_out = body.kind == CelestialKind::Sun || moon_is_out(&tod);
        let target = if loaded && is_out {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *visibility != target {
            *visibility = target;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_moon_crosses_the_night() {
        let height = |t| moon_direction(t).y;
        assert!(height(0.76) < 0.0 && height(0.80) > 0.0);
        assert!(height(0.0) > 0.999);
        assert!(height(0.20) > 0.0 && height(0.22) < 0.0);
    }

    #[test]
    fn every_thirtieth_night_has_no_moon() {
        let mut tod = TimeOfDay::default();
        tod.set_clock(28, 0, 0);
        assert!(moon_is_out(&tod));
        assert_eq!(moon_texture_path(28), "map://sun/moon29.ddj");
        tod.set_clock(59, 0, 0);
        assert!(!moon_is_out(&tod));
        assert_eq!(moon_texture_path(60), "map://sun/moon01.ddj");
    }
}
