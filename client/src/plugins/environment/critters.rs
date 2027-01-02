//! Small life around the player (`graphics.ambient_life`): butterflies over a meadow by day,
//! fireflies from the evening until sunrise, dust that the wind drives over sand, and leaves
//! that fall from trees, most of them in autumn and in a gust. Rain, snow and dungeons have none of it.
//!
//! **Ours**, a wanted deviation (ADR-0009): in the original only monsters move between the
//! towns. The pictures are ours, too (`scripts/make_critters.py`).
//!
//! Idea: now and then a spot near the player is drawn by lot, and its ground says who may
//! turn up there. All of one kind are one mesh, which is written anew each frame like the
//! rain's ([`super::precipitation`]): one draw call, and wing beats and fading need no clip
//! and no material of their own.

use std::f32::consts::TAU;
use std::ops::Range;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use super::rain_rings::water_in;
use super::weather::Weather;
use super::TimeOfDay;
use crate::assets::ifo::tile::TileType;
use crate::assets::ifo::IFOAsset;
use crate::assets::m::TerrainBlock;
use crate::assets::o2::MapObject;
use crate::plugins::config::ClientConfig;
use crate::plugins::dungeon::ActiveDungeon;
use crate::plugins::map::assets::MapsAssets;
use crate::plugins::map::objects::CollisionOnly;
use crate::plugins::nav::ground::Ground;
use crate::plugins::nav::NavMeshRaycast;
use crate::plugins::player::Player;
use crate::plugins::presence::Presence;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::SceneState;
use crate::util::date::{civil, local};

/// All of them together.
const MOST: usize = 24;
/// How far from the player they turn up. Who is left farther behind goes.
const RING: Range<f32> = 15.0..60.0;
/// Seconds between two lots.
const INTERVAL: f32 = 0.25;
/// Seconds in which one appears, and in which it goes.
const FADE: f32 = 1.0;
/// An animal flees from a player who comes as near as this, and how fast.
const SHY: f32 = 6.0;
const FLIGHT: f32 = 40.0;

/// From sunrise to the evening, in [`TimeOfDay::t`].
pub(super) const DAY: Range<f32> = 0.25..0.7;
/// Where the wind blows to, and how strong a gust is that plucks green leaves.
const WIND: Vec2 = Vec2::new(0.8, 0.6);
const PLUCKS: f32 = 0.7;
/// One lot in so many lets a green leaf fall without a gust. With gusts alone no leaf is in
/// the air half of the time, and none for up to 44 seconds, even under two big trees.
const RIPE: f32 = 0.1;

/// How near to its trunk a tree drops leaves, and how the files of those begin that have
/// some: the others are conifers, palms, bamboo and dead wood.
const CROWN: f32 = 45.0;
const BROADLEAVED: [&str; 9] = [
    "tre_maple",
    "tre_tree",
    "tre_smalltree",
    "tre_willow",
    "tre_bank",
    "w_cd_tree",
    "asiaminor_tree",
    "euro_esteuro_oltree",
    "euro_esteuro_tree",
];

/// How far above the ground a leaf lies.
const LIES: f32 = 0.3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Who {
    Butterfly,
    Firefly,
    Dust,
    Leaf,
}

struct Kind {
    who: Who,
    picture: &'static str,
    most: usize,
    /// How high above the ground it turns up.
    height: f32,
    /// For how many seconds it stays.
    stays: Range<f32>,
    /// Of its picture, in world units.
    size: Vec2,
    /// Linear; each has one of them.
    tints: &'static [[f32; 4]],
}

static KINDS: [Kind; 4] = [
    Kind {
        who: Who::Butterfly,
        picture: "critters/wing.png",
        most: 8,
        height: 7.0,
        stays: 10.0..25.0,
        size: Vec2::new(1.1, 1.3),
        tints: &[
            [0.95, 0.93, 0.85, 1.0],
            [0.9, 0.6, 0.08, 1.0],
            [0.85, 0.25, 0.03, 1.0],
            [0.15, 0.35, 0.9, 1.0],
        ],
    },
    Kind {
        who: Who::Firefly,
        picture: "critters/glow.png",
        most: 16,
        height: 6.0,
        stays: 8.0..20.0,
        size: Vec2::splat(1.8),
        tints: &[[0.6, 1.0, 0.15, 1.0]],
    },
    Kind {
        who: Who::Dust,
        picture: "critters/dust.png",
        most: 12,
        height: 3.0,
        stays: 3.0..6.0,
        size: Vec2::new(36.0, 7.0),
        // The hue of the sand of the Taklamakan on the screen (sRGB 139, 130, 110), at
        // about twice its light.
        tints: &[[0.95, 0.82, 0.58, 1.0]],
    },
    Kind {
        who: Who::Leaf,
        picture: "critters/leaf.png",
        most: 8,
        height: 30.0,
        stays: 9.0..13.0,
        size: Vec2::splat(1.2),
        tints: &[
            [0.6, 0.2, 0.03, 1.0],
            [0.45, 0.06, 0.03, 1.0],
            [0.65, 0.42, 0.05, 1.0],
        ],
    },
];

/// What a place has to say about who may turn up there.
#[derive(Default)]
struct Spot {
    height: f32,
    is_meadow: bool,
    is_sand: bool,
    under_tree: bool,
}

/// And the time.
struct Hour {
    t: f32,
    wind: f32,
    is_autumn: bool,
    /// Drawn anew for each lot, from 0 to 1.
    luck: f32,
}

impl Who {
    fn comes(self, spot: &Spot, hour: &Hour) -> bool {
        match self {
            Self::Butterfly => spot.is_meadow && DAY.contains(&hour.t),
            Self::Firefly => spot.is_meadow && !DAY.contains(&hour.t),
            Self::Dust => spot.is_sand,
            Self::Leaf => {
                spot.under_tree && (hour.is_autumn || hour.wind > PLUCKS || hour.luck < RIPE)
            }
        }
    }
}

/// How strong the wind is, from a breeze to 1, at `secs`.
fn wind(secs: f32) -> f32 {
    let gust = (secs * TAU / 41.0).sin() * (secs * TAU / 23.0).sin();
    (0.3 + 0.9 * gust.max(0.0)).min(1.0)
}

/// Which way a streak of dust runs, and which way is up on it: with the wind over ground that
/// rises by `rise` per unit, and turned around that line to whoever looks along `view`.
fn streak(rise: f32, view: Vec3) -> (Vec3, Vec3) {
    let along = Vec3::new(WIND.x, rise, WIND.y).normalize();
    (along, along.cross(view).normalize_or(Vec3::Y))
}

/// Whether leaves are falling anyway at `now`, in seconds since 1970 at the player's place.
fn is_autumn(now: u64) -> bool {
    let [_, month, _] = civil(now / 86_400);
    (9..=11).contains(&month)
}

/// Whether the object of this file in `object.ifo` has leaves to drop.
fn has_leaves(path: &Path) -> bool {
    let path = path.to_string_lossy().to_ascii_lowercase();
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    BROADLEAVED.iter().any(|tree| name.starts_with(tree))
}

/// All there are of one kind.
#[derive(Component)]
struct Swarm {
    kind: &'static Kind,
    mesh: Handle<Mesh>,
    all: Vec<Critter>,
}

#[derive(Clone, PartialEq, Debug)]
struct Critter {
    at: Vec3,
    /// Where it heads, as an angle.
    way: f32,
    /// How far it is ahead of the others in all that swings.
    phase: f32,
    tint: [f32; 4],
    age: f32,
    left: f32,
    flees: bool,
}

/// A corner of a picture, and its upper and its left edge from there.
type Quad = [Vec3; 3];

impl Critter {
    fn new(kind: &Kind, ground: Vec3, chance: &mut impl Rng) -> Self {
        Self {
            at: ground + Vec3::Y * kind.height,
            way: chance.random_range(0.0..TAU),
            phase: chance.random_range(0.0..TAU),
            tint: kind.tints[chance.random_range(0..kind.tints.len())],
            age: 0.0,
            left: chance.random_range(kind.stays.clone()),
            flees: false,
        }
    }

    fn go(&mut self) {
        self.left = self.left.min(FADE);
    }

    /// `dt` seconds near the player at `focus`, over ground of this height.
    fn pass(&mut self, kind: &Kind, focus: Vec3, wind: f32, ground: f32, dt: f32) {
        self.age += dt;
        self.left -= dt;
        let off = (self.at - focus).xz();
        let is_animal = matches!(kind.who, Who::Butterfly | Who::Firefly);
        self.flees |= is_animal && off.length() < SHY;
        if self.flees || off.length() > RING.end {
            self.go();
        }
        if self.flees {
            let away = off.normalize_or(Vec2::X) * FLIGHT * dt;
            self.at += Vec3::new(away.x, FLIGHT / 3.0 * dt, away.y);
            return;
        }
        let t = self.age + self.phase;
        let (step, height) = match kind.who {
            Who::Butterfly => {
                self.way += 2.5 * (1.3 * t).sin() * dt;
                let height = kind.height + 3.0 * (2.3 * t).sin();
                (Vec2::from_angle(self.way) * 7.0, height)
            }
            Who::Firefly => {
                self.way += 1.5 * (0.7 * t).sin() * dt;
                let height = kind.height + 3.0 * (0.9 * t).sin();
                (Vec2::from_angle(self.way) * 3.0, height)
            }
            Who::Dust => (WIND * 30.0 * wind, kind.height),
            Who::Leaf => {
                let above = self.at.y - ground - 5.0 * dt;
                if above <= LIES {
                    (Vec2::ZERO, LIES)
                } else {
                    self.way += 1.5 * dt;
                    let sway = WIND.perp() * 4.0 * (2.0 * t).cos();
                    (WIND * 8.0 * wind + sway, above)
                }
            }
        };
        self.at += Vec3::new(step.x, 0.0, step.y) * dt;
        let height = ground + height;
        // Only a leaf is where its height says at once: the others follow the land.
        let follows = if kind.who == Who::Leaf {
            1.0
        } else {
            (3.0 * dt).min(1.0)
        };
        self.at.y += (height - self.at.y) * follows;
    }

    fn quads(&self, kind: &Kind, ground: f32, right: Vec3, up: Vec3) -> Vec<Quad> {
        let t = self.age + self.phase;
        let size = kind.size;
        match kind.who {
            Who::Butterfly => {
                let way = Vec2::from_angle(self.way);
                let ahead = Vec3::new(way.x, 0.0, way.y);
                let (high, wide) = (0.6 + 0.7 * (22.0 * t).sin()).sin_cos();
                let wing = |side: Vec3| {
                    let root = self.at + ahead * size.y / 2.0;
                    [
                        root,
                        (side * wide + Vec3::Y * high) * size.x,
                        -ahead * size.y,
                    ]
                };
                let side = ahead.cross(Vec3::Y);
                vec![wing(side), wing(-side)]
            }
            Who::Firefly | Who::Dust => {
                let (across, down) = (right * size.x, -up * size.y);
                vec![[self.at - (across + down) / 2.0, across, down]]
            }
            Who::Leaf => {
                // It tumbles, and comes down flat.
                let tumbles = ((self.at.y - ground - LIES) / 4.0).clamp(0.0, 1.0);
                let tilt = Quat::from_rotation_x(tumbles * 0.9 * (3.0 * t).sin());
                let turn = Quat::from_rotation_y(self.way) * tilt;
                let (across, down) = (turn * Vec3::X * size.x, turn * Vec3::Z * size.y);
                vec![[self.at - (across + down) / 2.0, across, down]]
            }
        }
    }

    fn color(&self, who: Who, wind: f32) -> [f32; 4] {
        let [red, green, blue, alpha] = self.tint;
        let shown = (self.age.min(self.left) / FADE).clamp(0.0, 1.0);
        let strength = match who {
            Who::Firefly => 0.1 + 0.9 * (2.1 * (self.age + self.phase)).sin().max(0.0),
            Who::Dust => 0.5 + 0.5 * wind,
            _ => 1.0,
        };
        [red, green, blue, alpha * shown * strength]
    }
}

/// A corner of a triangle: where it is, where in the picture, and its color.
pub(super) type Corner = (Vec3, [f32; 2], [f32; 4]);

pub(super) fn write(corners: &[Corner], mesh: &mut Mesh) {
    let places = corners.iter().map(|(at, ..)| at.to_array());
    let uvs = corners.iter().map(|(_, uv, _)| *uv);
    let colors = corners.iter().map(|(.., color)| *color);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, places.collect::<Vec<_>>());
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        vec![[0.0f32, 1.0, 0.0]; corners.len()],
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs.collect::<Vec<_>>());
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors.collect::<Vec<_>>());
}

fn corners_of([corner, across, down]: Quad, color: [f32; 4]) -> [Corner; 6] {
    const SQUARE: [[f32; 2]; 6] = [[0., 0.], [1., 0.], [1., 1.], [0., 0.], [1., 1.], [0., 1.]];
    SQUARE.map(|[u, v]| (corner + across * u + down * v, [u, v], color))
}

fn set_up(
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    for kind in &KINDS {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        // Never empty, which the renderer warns of.
        write(&[(Vec3::ZERO, [0.0; 2], [0.0; 4]); 3], &mut mesh);
        let mesh = meshes.add(mesh);
        let glows = kind.who == Who::Firefly;
        let material = StandardMaterial {
            base_color_texture: Some(asset_server.load(kind.picture)),
            alpha_mode: if glows {
                AlphaMode::Add
            } else {
                AlphaMode::Blend
            },
            unlit: glows,
            fog_enabled: !glows,
            perceptual_roughness: 1.0,
            reflectance: 0.0,
            cull_mode: None,
            ..default()
        };
        commands.spawn((
            Name::from(format!("Ambient life: {:?}", kind.who)),
            Swarm {
                kind,
                mesh: mesh.clone(),
                all: Vec::new(),
            },
            Mesh3d(mesh),
            MeshMaterial3d(materials.add(material)),
            NoFrustumCulling,
            NotShadowCaster,
            Visibility::Hidden,
            DespawnOnExit(SceneState::GameWorld),
        ));
    }
}

/// What keeps all of them away.
#[derive(SystemParam)]
pub(super) struct Sky<'w> {
    config: Res<'w, ClientConfig>,
    weather: Res<'w, Weather>,
    presence: Res<'w, Presence>,
    dungeon: Option<Res<'w, ActiveDungeon>>,
}

impl Sky<'_> {
    pub(super) fn is_fair(&self) -> bool {
        let falls = self.weather.is_overcast() || self.presence.storm;
        self.config.graphics.ambient_life && !falls && !self.in_dungeon()
    }

    pub(super) fn in_dungeon(&self) -> bool {
        self.dungeon.is_some()
    }
}

#[derive(SystemParam)]
struct Land<'w, 's> {
    ground: Ground<'w, 's>,
    nav: NavMeshRaycast<'w, 's>,
    blocks: Query<'w, 's, (&'static GlobalTransform, &'static TerrainBlock)>,
    things: Query<'w, 's, (&'static GlobalTransform, &'static MapObject), Without<CollisionOnly>>,
    maps: Option<Res<'w, MapsAssets>>,
    ifo: Res<'w, Assets<IFOAsset>>,
}

impl Land<'_, '_> {
    /// `None` where no land is loaded, and in the water.
    fn spot(&self, at: Vec3) -> Option<Spot> {
        let height = self.nav.surface_height(at.xz())?;
        let here = Rect::from_center_half_size(at.xz(), Vec2::ONE);
        let water = water_in(here, self.blocks.iter());
        if water.iter().any(|(_, level)| *level > height) {
            return None;
        }
        let tile = self.ground.at(at)?;
        let ground = tile.tile_type();
        let is_grass = matches!(ground, Some(TileType::Grass | TileType::LongGrass));
        Some(Spot {
            height,
            // Much grass is typed as dirt, but has tufts.
            is_meadow: is_grass || !tile.grass_3d.is_empty(),
            is_sand: ground == Some(TileType::Sand),
            under_tree: self.is_under_tree(at).unwrap_or_default(),
        })
    }

    fn is_under_tree(&self, at: Vec3) -> Option<bool> {
        let index = self.ifo.get(&self.maps.as_ref()?.object_index)?;
        let index = index.object_info_index.as_ref()?;
        let mut things = self.things.iter();
        Some(things.any(|(place, thing)| {
            let off = (place.translation() - at).xz();
            let info = index.0.get(&thing.id);
            off.length() < CROWN && info.is_some_and(|info| has_leaves(&info.path))
        }))
    }
}

/// The lots always fall the same way after a start.
struct Chance(StdRng);

impl Default for Chance {
    fn default() -> Self {
        Self(StdRng::seed_from_u64(1))
    }
}

#[allow(clippy::too_many_arguments)]
fn settle(
    time: Res<Time>,
    tod: Res<TimeOfDay>,
    sky: Sky,
    land: Land,
    players: Query<&GlobalTransform, With<Player>>,
    mut swarms: Query<&mut Swarm>,
    mut chance: Local<Chance>,
    mut wait: Local<f32>,
) {
    *wait -= time.delta_secs();
    let Ok(player) = players.single() else {
        return;
    };
    let count: usize = swarms.iter().map(|swarm| swarm.all.len()).sum();
    if *wait > 0.0 || count >= MOST || !sky.is_fair() {
        return;
    }
    *wait = INTERVAL;
    let chance = &mut chance.0;
    let off = Vec2::from_angle(chance.random_range(0.0..TAU)) * chance.random_range(RING);
    let at = player.translation() + Vec3::new(off.x, 0.0, off.y);
    let Some(spot) = land.spot(at) else {
        return;
    };
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let hour = Hour {
        t: tod.t,
        wind: wind(time.elapsed_secs()),
        is_autumn: is_autumn(local(since.unwrap_or_default().as_secs())),
        luck: chance.random(),
    };
    let swarms = swarms.iter_mut();
    let mut here: Vec<_> = swarms
        .filter(|swarm| swarm.all.len() < swarm.kind.most && swarm.kind.who.comes(&spot, &hour))
        .collect();
    if here.is_empty() {
        return;
    }
    let pick = chance.random_range(0..here.len());
    let swarm = &mut here[pick];
    let one = Critter::new(swarm.kind, at.with_y(spot.height), chance);
    swarm.all.push(one);
}

#[allow(clippy::too_many_arguments)]
fn live(
    time: Res<Time>,
    sky: Sky,
    origin: Res<WorldOrigin>,
    nav: NavMeshRaycast,
    players: Query<&GlobalTransform, With<Player>>,
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut swarms: Query<(&mut Swarm, &mut Transform, &mut Visibility)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let camera = cameras.iter().find(|(camera, _)| camera.is_active);
    let (Ok(player), Some((_, camera))) = (players.single(), camera) else {
        return;
    };
    let focus = player.translation();
    let (right, up, eye) = (*camera.right(), *camera.up(), camera.translation());
    let (wind, dt) = (wind(time.elapsed_secs()), time.delta_secs());
    for (mut swarm, mut place, mut visibility) in &mut swarms {
        let kind = swarm.kind;
        // A teleport that moves the origin would carry them along.
        if sky.in_dungeon() || origin.is_changed() {
            swarm.all.clear();
        }
        let mut corners = Vec::new();
        swarm.all.retain_mut(|one| {
            let Some(ground) = nav.surface_height(one.at.xz()) else {
                return false;
            };
            if !sky.is_fair() {
                one.go();
            }
            one.pass(kind, focus, wind, ground, dt);
            let color = one.color(kind.who, wind);
            let (right, up) = if kind.who == Who::Dust {
                let reach = kind.size.x / 2.0;
                let ahead = nav.surface_height(one.at.xz() + WIND * reach);
                let rise = (ahead.unwrap_or(ground) - ground) / reach;
                streak(rise, one.at - eye)
            } else {
                (right, up)
            };
            for [corner, across, down] in one.quads(kind, ground, right, up) {
                corners.extend(corners_of([corner - focus, across, down], color));
            }
            one.left > 0.0
        });
        if swarm.all.is_empty() {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        visibility.set_if_neq(Visibility::Inherited);
        place.translation = focus;
        if let Some(mut mesh) = meshes.get_mut(&swarm.mesh) {
            write(&corners, &mut mesh);
        }
    }
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(OnEnter(SceneState::GameWorld), set_up)
        .add_systems(
            Update,
            (settle, live)
                .chain()
                .after(super::weather::apply_weather_update)
                .run_if(in_state(SceneState::GameWorld)),
        );
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::app::TaskPoolPlugin;
    use bevy::state::app::StatesPlugin;
    use packets::agent::ingame::WEATHER_RAIN;

    use super::*;
    use crate::assets::bms::BmsAsset;
    use crate::assets::nvm::NvmAsset;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::nav::ground::tests::spawn_ground;

    const HERE: Vec3 = Vec3::new(-500.0, 0.0, 500.0);

    /// The world at `t` on ground of one sort, after 20 seconds of it.
    fn lived(ground: TileType, t: f32) -> App {
        let mut config = example_config();
        config.graphics.ambient_life = true;
        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            StatesPlugin,
            AssetPlugin::default(),
            plugin,
        ))
        .insert_state(SceneState::GameWorld)
        .init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .init_asset::<BmsAsset>()
        .init_asset::<IFOAsset>()
        .init_asset::<NvmAsset>()
        .init_resource::<Time>()
        .init_resource::<WorldOrigin>()
        .init_resource::<Weather>()
        .init_resource::<Presence>()
        .insert_resource(TimeOfDay { t, ..default() })
        .insert_resource(config);
        spawn_ground(&mut app, ground);
        let here = GlobalTransform::from_translation(HERE);
        app.world_mut().spawn((Player, here));
        app.world_mut().spawn((Camera3d::default(), here));
        pass(&mut app, 20.0);
        app
    }

    fn pass(app: &mut App, secs: f32) {
        for _ in 0..(secs * 10.0).round() as usize {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_millis(100));
            app.update();
        }
    }

    /// Who is there. Each kind is shown if and only if there is one of it.
    fn all(app: &mut App) -> Vec<(Who, Critter)> {
        let mut swarms = app.world_mut().query::<(&Swarm, &Visibility)>();
        let mut all = Vec::new();
        for (swarm, visibility) in swarms.iter(app.world()) {
            assert_eq!(swarm.all.is_empty(), *visibility == Visibility::Hidden);
            assert!(swarm.all.len() <= swarm.kind.most);
            all.extend(swarm.all.iter().map(|one| (swarm.kind.who, one.clone())));
        }
        all
    }

    #[test]
    fn the_ground_and_the_hour_say_who_comes() {
        for (ground, t, who) in [
            (TileType::Grass, 0.5, Some(Who::Butterfly)),
            (TileType::Grass, 0.72, Some(Who::Firefly)),
            (TileType::Grass, 0.1, Some(Who::Firefly)),
            (TileType::Sand, 0.5, Some(Who::Dust)),
            (TileType::Sand, 0.0, Some(Who::Dust)),
            (TileType::Snow, 0.5, None),
        ] {
            let all = all(&mut lived(ground, t));
            assert_eq!(all.is_empty(), who.is_none(), "{ground:?} {t}");
            assert!(all.len() <= MOST);
            for (is, one) in all {
                assert_eq!(Some(is), who, "{ground:?} {t}");
                // Who has just left the ring fades first.
                let off = (one.at - HERE).xz().length();
                assert!(off < RING.end + 30.0 * FADE, "{off}");
            }
        }
    }

    #[test]
    fn leaves_fall_from_trees_in_autumn_and_in_a_gust() {
        let under = |under_tree| Spot {
            under_tree,
            ..default()
        };
        let falls = |under_tree, wind, is_autumn, luck| {
            let hour = Hour {
                t: 0.5,
                wind,
                is_autumn,
                luck,
            };
            Who::Leaf.comes(&under(under_tree), &hour)
        };
        assert!(falls(true, 0.3, true, 1.0));
        assert!(falls(true, 1.0, false, 1.0));
        assert!(falls(true, 0.3, false, 0.0));
        assert!(!falls(true, 0.3, false, RIPE));
        assert!(!falls(false, 1.0, true, 0.0));
        let winds = || (0..1_000).map(|secs| wind(secs as f32));
        assert!(winds().any(|wind| wind > PLUCKS));
        assert!(winds().all(|wind| (0.3..=1.0).contains(&wind)));

        // The first of August, of September, of November and of December 2026.
        for (day, expected) in [
            (20_666, false),
            (20_697, true),
            (20_758, true),
            (20_788, false),
        ] {
            assert_eq!(is_autumn(day * 86_400), expected, "{day}");
        }
        let has = |path| has_leaves(Path::new(path));
        assert!(has("res\\nature\\common\\tree\\tre_Maple01.bsr"));
        assert!(!has("res\\nature\\common\\tree\\tre_pine01.bsr"));
    }

    #[test]
    fn the_same_start_has_the_same_life() {
        let [one, other] = [(); 2].map(|()| all(&mut lived(TileType::Grass, 0.5)));
        assert_eq!(one, other);
    }

    #[test]
    fn rain_and_the_switch_let_all_fade_away() {
        let rain = |app: &mut App| app.world_mut().resource_mut::<Weather>().kind = WEATHER_RAIN;
        let switch = |app: &mut App| {
            let mut config = app.world_mut().resource_mut::<ClientConfig>();
            config.graphics.ambient_life = false;
        };
        for stop in [rain as fn(&mut App), switch] {
            let mut app = lived(TileType::Grass, 0.5);
            stop(&mut app);
            pass(&mut app, FADE / 2.0);
            assert!(!all(&mut app).is_empty());
            pass(&mut app, FADE);
            assert!(all(&mut app).is_empty());
        }
    }

    #[test]
    fn a_teleport_leaves_nobody_behind() {
        let mut app = lived(TileType::Sand, 0.5);
        app.world_mut()
            .resource_mut::<ClientConfig>()
            .graphics
            .ambient_life = false;
        app.world_mut().resource_mut::<WorldOrigin>().0.x += 1920.0;
        app.update();
        assert!(all(&mut app).is_empty());
    }

    #[test]
    fn an_animal_flees_from_the_player_and_dust_does_not() {
        let mut chance = StdRng::seed_from_u64(2);
        for kind in &KINDS {
            let mut one = Critter::new(kind, Vec3::X * (SHY - 1.0), &mut chance);
            one.age = FADE;
            one.pass(kind, Vec3::ZERO, 0.3, 0.0, 0.1);
            let is_animal = matches!(kind.who, Who::Butterfly | Who::Firefly);
            assert_eq!(one.flees, is_animal, "{:?}", kind.who);
            if is_animal {
                assert!(one.at.x > SHY && one.left <= FADE);
            }
        }
    }

    #[test]
    fn each_fades_in_and_out_and_a_leaf_comes_to_lie_flat() {
        let mut chance = StdRng::seed_from_u64(3);
        let kind = &KINDS[3];
        let mut leaf = Critter::new(kind, Vec3::X * 30.0, &mut chance);
        assert_eq!(leaf.color(kind.who, 0.3)[3], 0.0);
        while leaf.left > 2.0 * FADE {
            leaf.pass(kind, Vec3::ZERO, 0.3, 0.0, 0.1);
        }
        assert_eq!(leaf.color(kind.who, 0.3)[3], 1.0);
        assert_eq!(leaf.at.y, LIES);
        let [_, across, down] = leaf.quads(kind, 0.0, Vec3::X, Vec3::Y)[0];
        assert!(across.y.abs() < 1e-4 && down.y.abs() < 1e-4);
        leaf.pass(kind, Vec3::ZERO, 0.3, 0.0, leaf.left);
        assert_eq!(leaf.color(kind.who, 0.3)[3], 0.0);
    }

    #[test]
    fn dust_runs_with_the_wind_up_a_slope_and_is_thicker_in_a_gust() {
        let view = Vec3::new(0.3, -0.5, -1.0);
        for rise in [-0.5, 0.0, 0.5] {
            let (along, up) = streak(rise, view);
            assert!((along.xz().normalize() - WIND).length() < 1e-5);
            assert!((along.y / along.xz().length() - rise).abs() < 1e-5);
            assert!(up.dot(along).abs() < 1e-5 && up.dot(view).abs() < 1e-5);
        }
        let mut dust = Critter::new(&KINDS[2], Vec3::ZERO, &mut StdRng::seed_from_u64(4));
        (dust.age, dust.left) = (FADE, FADE);
        assert!(dust.color(Who::Dust, 1.0)[3] > 1.4 * dust.color(Who::Dust, 0.3)[3]);
    }
}
