//! Birds high above the land (`graphics.ambient_life`): by day a small flock circles and drifts
//! on, and over sand one or two big dark ones that mostly glide. A fight below scares them
//! off. Rain, snow and dungeons have none.
//!
//! **Ours**, a wanted deviation (ADR-0009): the original has no birds.
//!
//! Idea: a bird has no state of its own but its place in the circle. Where it is and how its
//! wings stand follow from the time alone, and the whole flock is one mesh that is written
//! anew each frame, as for the small life on the ground ([`super::critters`]): one draw call,
//! no skeleton and no picture.

use std::f32::consts::TAU;
use std::ops::{Range, RangeInclusive};

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use super::critters::{write, Corner, Sky, DAY};
use super::TimeOfDay;
use crate::assets::ifo::tile::TileType;
use crate::plugins::combat::DamagePopup;
use crate::plugins::nav::ground::Ground;
use crate::plugins::nav::NavMeshRaycast;
use crate::plugins::player::Player;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::SceneState;

/// How far from the player the middle of their circle turns up, and how far away it is left.
const COMES: f32 = 650.0;
const LEAVES: f32 = 950.0;
/// More than anyone walks, rides or dashes in one frame: the player was put somewhere else.
const JUMP: f32 = 400.0;
/// How far to one side of the player they pass. Right above nobody sees them: the camera looks
/// down, and only what is far enough away stands low enough in its sky.
const ASIDE: Range<f32> = 150.0..350.0;
/// How fast that middle moves on.
const DRIFT: f32 = 8.0;
/// Seconds without birds after some have left.
const BREAK: RangeInclusive<f32> = 20.0..=60.0;
/// Seconds in which they appear, and in which they go.
const FADE: f32 = 3.0;

/// How near to below them a blow scares them, and for how many seconds.
const HEARS: f32 = 250.0;
const SCARED: f32 = 8.0;

#[derive(Debug)]
struct Kind {
    count: RangeInclusive<usize>,
    /// From tip to tip. Ten units are about a metre: larger than life, or they would be specks.
    span: f32,
    /// Of their circle.
    radius: f32,
    /// Above the ground, and above the player if that is higher.
    height: f32,
    speed: f32,
    /// Wing beats in a second.
    beats: f32,
    /// How often they beat their wings at all: from -1, never, to 1, nearly always.
    busy: f32,
    /// Linear. Dark, for they are seen against the sky.
    color: [f32; 3],
}

static FLOCK: Kind = Kind {
    count: 5..=9,
    span: 18.0,
    radius: 90.0,
    height: 120.0,
    speed: 50.0,
    beats: 2.8,
    busy: 0.4,
    color: [0.045, 0.04, 0.038],
};

static OVER_SAND: Kind = Kind {
    count: 1..=2,
    span: 36.0,
    radius: 130.0,
    height: 130.0,
    speed: 40.0,
    beats: 1.0,
    busy: -0.6,
    color: [0.022, 0.014, 0.01],
};

/// A place in the circle, as the difference from the middle of the flock.
#[derive(Clone, PartialEq, Debug)]
struct Bird {
    behind: f32,
    out: f32,
    above: f32,
    phase: f32,
}

#[derive(Clone, Debug)]
struct Flock {
    kind: &'static Kind,
    birds: Vec<Bird>,
    middle: Vec3,
    drift: Vec2,
    /// How far around they are, as an angle.
    turn: f32,
    age: f32,
    /// From 0 to 1.
    shown: f32,
    /// How many more seconds they are scared, and how much they show it, from 0 to 1.
    scared: f32,
    fright: f32,
}

impl Flock {
    /// It comes up on one side of the player at `focus` and passes by.
    fn new(kind: &'static Kind, focus: Vec3, chance: &mut impl Rng) -> Self {
        let drift = Vec2::from_angle(chance.random_range(0.0..TAU));
        let side = if chance.random_bool(0.5) { 1.0 } else { -1.0 };
        let aside = drift.perp() * side * chance.random_range(ASIDE);
        let from = aside - drift * COMES;
        let count = chance.random_range(kind.count.clone());
        let birds = (0..count).map(|_| Bird {
            behind: chance.random_range(-0.6..0.6),
            out: chance.random_range(-0.2..0.2) * kind.radius,
            above: chance.random_range(-12.0..12.0),
            phase: chance.random_range(0.0..TAU),
        });
        Self {
            kind,
            birds: birds.collect(),
            middle: focus + Vec3::new(from.x, kind.height, from.y),
            drift,
            turn: 0.0,
            age: 0.0,
            shown: 0.0,
            scared: 0.0,
            fright: 0.0,
        }
    }

    /// A blow has fallen at `place`: away from there.
    fn hear(&mut self, place: Vec3) {
        let off = (self.middle - place).xz();
        if off.length() < HEARS {
            self.scared = SCARED;
            self.drift = off.normalize_or(self.drift);
        }
    }

    /// `dt` seconds above land of this height. It gives whether any are still to be seen.
    fn pass(&mut self, land: f32, stays: bool, dt: f32) -> bool {
        let to = if stays { dt } else { -dt };
        self.shown = (self.shown + to / FADE).min(1.0);
        self.scared -= dt;
        let fright = if self.scared > 0.0 { 1.0 } else { 0.0 };
        self.fright += (fright - self.fright) * (1.5 * dt).min(1.0);
        self.age += dt;
        self.turn += self.kind.speed * (1.0 + self.fright) / self.radius() * dt;
        let step = self.drift * DRIFT * (1.0 + 4.0 * self.fright) * dt;
        let height = land + self.kind.height * (1.0 + 0.4 * self.fright);
        let climb = (height - self.middle.y) * (0.5 * dt).min(1.0);
        self.middle += Vec3::new(step.x, climb, step.y);
        self.shown > 0.0
    }

    fn radius(&self) -> f32 {
        self.kind.radius * (1.0 + 0.5 * self.fright)
    }

    /// The triangles of one of them, from the middle of the flock.
    fn corners(&self, bird: &Bird) -> [Corner; 30] {
        let t = self.age + bird.phase;
        // Now it glides, now it beats its wings; a scared one does nothing else.
        let beats = (2.0 * (0.7 * t).sin() + 2.0 * self.kind.busy).clamp(0.0, 1.0);
        let beats = beats.max(self.fright);
        let beat = TAU * self.kind.beats * t;
        let inner = 0.12 + beats * 0.55 * beat.sin();
        // The tip follows the arm.
        let outer = 0.05 + beats * 0.8 * (beat - 0.9).sin();

        let (sin, cos) = (self.turn - bird.behind).sin_cos();
        let outward = Vec3::new(cos, 0.0, sin);
        let ahead = Vec3::new(-sin, 0.0, cos);
        // It leans into the turn.
        let (low, flat) = 0.3_f32.sin_cos();
        let side = -outward * flat - Vec3::Y * low;
        let up = Vec3::Y * flat - outward * low;
        let bob = 2.0 * (0.9 * t).sin() + bird.above;
        let at = outward * (self.radius() + bird.out) + Vec3::Y * bob;

        let half = self.kind.span / 2.0;
        let [red, green, blue] = self.kind.color;
        let color = [red, green, blue, self.shown.clamp(0.0, 1.0)];
        // To its side, ahead and up, in halves of its span.
        let point = |x: f32, y: f32, z: f32| {
            let place = at + (side * x + ahead * y + up * z) * half;
            (place, [0.0; 2], color)
        };
        let wing = |left: f32| {
            let elbow = 0.5 * Vec2::from_angle(inner);
            let tip = elbow + 0.5 * Vec2::from_angle(outer);
            let front = point(0.05 * left, 0.16, 0.0);
            let back = point(0.05 * left, -0.14, 0.0);
            let bend = point(elbow.x * left, 0.22, elbow.y);
            let trail = point(elbow.x * left, -0.1, elbow.y);
            let end = point(tip.x * left, -0.06, tip.y);
            [front, back, bend, back, trail, bend, bend, trail, end]
        };
        let (beak, tail) = (point(0.0, 0.42, 0.0), point(0.0, -0.36, 0.0));
        let body = [
            [beak, point(0.07, 0.05, 0.0), tail],
            [beak, tail, point(-0.07, 0.05, 0.0)],
            [beak, point(0.0, 0.05, -0.1), tail],
            [
                point(0.0, -0.2, 0.0),
                point(0.11, -0.52, 0.0),
                point(-0.11, -0.52, 0.0),
            ],
        ];
        let mut all = [beak; 30];
        all[..9].copy_from_slice(&wing(1.0));
        all[9..18].copy_from_slice(&wing(-1.0));
        all[18..].copy_from_slice(body.as_flattened());
        all
    }
}

/// The air above the player, in which there is one flock at most.
#[derive(Component)]
struct Air {
    mesh: Handle<Mesh>,
    flock: Option<Flock>,
    /// Seconds until the next one comes.
    wait: f32,
    /// Where the player was a frame ago.
    last: Vec3,
    /// They always fall the same way after a start.
    chance: StdRng,
}

fn set_up(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    // Never empty, which the renderer warns of.
    write(&[(Vec3::ZERO, [0.0; 2], [0.0; 4]); 3], &mut mesh);
    let mesh = meshes.add(mesh);
    let material = StandardMaterial {
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        reflectance: 0.0,
        cull_mode: None,
        ..default()
    };
    commands.spawn((
        Name::from("Birds"),
        Air {
            mesh: mesh.clone(),
            flock: None,
            wait: 0.0,
            last: Vec3::ZERO,
            chance: StdRng::seed_from_u64(1),
        },
        Mesh3d(mesh),
        MeshMaterial3d(materials.add(material)),
        NoFrustumCulling,
        NotShadowCaster,
        Visibility::Hidden,
        DespawnOnExit(SceneState::GameWorld),
    ));
}

#[allow(clippy::too_many_arguments)]
fn fly(
    time: Res<Time>,
    tod: Res<TimeOfDay>,
    sky: Sky,
    origin: Res<WorldOrigin>,
    nav: NavMeshRaycast,
    ground: Ground,
    players: Query<&GlobalTransform, With<Player>>,
    mut blows: MessageReader<DamagePopup>,
    mut airs: Query<(&mut Air, &mut Transform, &mut Visibility)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let (Ok(player), Ok((mut air, mut place, mut visibility))) =
        (players.single(), airs.single_mut())
    else {
        return;
    };
    let (focus, dt) = (player.translation(), time.delta_secs());
    let is_time = sky.is_fair() && DAY.contains(&tod.t);
    let air = &mut *air;
    // A teleport that moves the origin would carry them along.
    if sky.in_dungeon() || origin.is_changed() {
        air.flock = None;
    }
    // Whoever arrives finds birds there. The world is entered with such a jump, too: the player
    // stands at its origin for a few frames.
    if std::mem::replace(&mut air.last, focus).distance(focus) > JUMP {
        air.flock = None;
        air.wait = 0.0;
    }
    if air.flock.is_none() {
        air.wait -= dt;
        if air.wait <= 0.0 && is_time {
            air.flock = ground.at(focus).map(|tile| {
                let is_sand = tile.tile_type() == Some(TileType::Sand);
                let kind = if is_sand { &OVER_SAND } else { &FLOCK };
                Flock::new(kind, focus, &mut air.chance)
            });
        }
    }
    for blow in blows.read() {
        if let Some(flock) = &mut air.flock {
            flock.hear(blow.world);
        }
    }
    if let Some(flock) = &mut air.flock {
        let below = nav.surface_height(flock.middle.xz());
        let land = below.map_or(focus.y, |below| below.max(focus.y));
        let is_near = (flock.middle - focus).xz().length() < LEAVES;
        if !flock.pass(land, is_time && is_near, dt) {
            air.flock = None;
            air.wait = air.chance.random_range(BREAK);
        }
    }
    let Some(flock) = &air.flock else {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    };
    visibility.set_if_neq(Visibility::Inherited);
    place.translation = flock.middle;
    if let Some(mut mesh) = meshes.get_mut(&air.mesh) {
        let corners = flock.birds.iter().flat_map(|bird| flock.corners(bird));
        write(&corners.collect::<Vec<_>>(), &mut mesh);
    }
}

pub(super) fn plugin(app: &mut App) {
    // Registered by combat, too; repeated so the plugin stands alone in tests.
    app.add_message::<DamagePopup>()
        .add_systems(OnEnter(SceneState::GameWorld), set_up)
        .add_systems(
            Update,
            fly.after(super::weather::apply_weather_update)
                .run_if(in_state(SceneState::GameWorld)),
        );
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::app::TaskPoolPlugin;
    use bevy::state::app::StatesPlugin;
    use packets::agent::ingame::WEATHER_RAIN;

    use super::super::weather::Weather;
    use super::*;
    use crate::assets::bms::BmsAsset;
    use crate::assets::ifo::IFOAsset;
    use crate::assets::nvm::NvmAsset;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::config::ClientConfig;
    use crate::plugins::nav::ground::tests::spawn_ground;
    use crate::plugins::presence::Presence;

    const HERE: Vec3 = Vec3::new(-100.0, 0.0, 500.0);
    /// On the same ground, and too far away for any flock that came up around [`HERE`].
    const THERE: Vec3 = Vec3::new(-1800.0, 0.0, 500.0);

    /// The world at `t` on ground of one sort, after ten seconds of it.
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
        pass(&mut app, 10.0);
        app
    }

    fn pass(app: &mut App, secs: f32) {
        for _ in 0..(secs * 10.0).round() as usize {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_millis(100));
            app.update();
        }
    }

    /// The flock that is there. It is shown if and only if there is one.
    fn flock(app: &mut App) -> Option<Flock> {
        let mut airs = app.world_mut().query::<(&Air, &Visibility)>();
        let (air, visibility) = airs.single(app.world()).unwrap();
        assert_eq!(air.flock.is_none(), *visibility == Visibility::Hidden);
        air.flock.clone()
    }

    #[test]
    fn a_flock_circles_by_day_and_one_or_two_over_sand() {
        for (ground, kind) in [(TileType::Grass, &FLOCK), (TileType::Sand, &OVER_SAND)] {
            let flock = flock(&mut lived(ground, 0.5)).unwrap();
            assert_eq!(flock.kind.span, kind.span, "{ground:?}");
            assert!(kind.count.contains(&flock.birds.len()));
            assert_eq!(flock.shown, 1.0);
            assert!((flock.middle - HERE).xz().length() < LEAVES);
            for bird in &flock.birds {
                for (place, ..) in flock.corners(bird) {
                    assert!(flock.middle.y + place.y > HERE.y + kind.height / 2.0);
                    assert!(place.xz().length() < 1.5 * kind.radius);
                }
            }
        }
        assert!(flock(&mut lived(TileType::Grass, 0.1)).is_none());
        assert!(flock(&mut lived(TileType::Grass, 0.8)).is_none());
    }

    #[test]
    fn night_rain_and_the_switch_send_them_away() {
        let night = |app: &mut App| app.world_mut().resource_mut::<TimeOfDay>().t = 0.8;
        let rain = |app: &mut App| app.world_mut().resource_mut::<Weather>().kind = WEATHER_RAIN;
        let switch = |app: &mut App| {
            let mut config = app.world_mut().resource_mut::<ClientConfig>();
            config.graphics.ambient_life = false;
        };
        for stop in [night as fn(&mut App), rain, switch] {
            let mut app = lived(TileType::Grass, 0.5);
            stop(&mut app);
            pass(&mut app, FADE / 2.0);
            assert!(flock(&mut app).unwrap().shown < 1.0);
            pass(&mut app, FADE);
            assert!(flock(&mut app).is_none());
        }
    }

    fn put(app: &mut App, place: Vec3) {
        let world = app.world_mut();
        let mut players = world.query_filtered::<&mut GlobalTransform, With<Player>>();
        *players.single_mut(world).unwrap() = GlobalTransform::from_translation(place);
    }

    #[test]
    fn who_arrives_finds_others_at_once() {
        let mut app = lived(TileType::Grass, 0.5);
        put(&mut app, THERE);
        pass(&mut app, 0.1);
        let flock = flock(&mut app).unwrap();
        assert!(flock.shown < 1.0);
        assert!((flock.middle - THERE).xz().length() < LEAVES);
    }

    #[test]
    fn who_is_left_behind_goes_and_others_come_later() {
        let mut app = lived(TileType::Grass, 0.5);
        for step in 1..=40 {
            put(&mut app, HERE.lerp(THERE, step as f32 / 40.0));
            pass(&mut app, 0.1);
        }
        pass(&mut app, 2.0 * FADE);
        assert!(flock(&mut app).is_none());
        pass(&mut app, *BREAK.end());
        let flock = flock(&mut app).unwrap();
        assert!((flock.middle - THERE).xz().length() < LEAVES);
    }

    #[test]
    fn a_blow_below_scares_them_off_and_a_far_one_does_not() {
        let calm = Flock::new(&FLOCK, Vec3::ZERO, &mut StdRng::seed_from_u64(2));
        let below = calm.middle + Vec3::new(50.0, -FLOCK.height, 0.0);
        let after = |place: Vec3, secs: usize| {
            let mut flock = calm.clone();
            flock.hear(place);
            for _ in 0..10 * secs {
                assert!(flock.pass(0.0, true, 0.1));
            }
            flock
        };
        let far = after(below + Vec3::X * 2.0 * HEARS, 5);
        assert_eq!((far.fright, far.drift), (0.0, calm.drift));
        let scared = after(below, 5);
        assert!(scared.fright > 0.9 && scared.turn > far.turn);
        assert!(scared.middle.x < calm.middle.x - 100.0);
        assert!(scared.middle.y > far.middle.y);
        assert!(after(below, 20).fright < 0.1);
    }
}
