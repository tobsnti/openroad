//! Rain, snow and lightning around the character, as the server's weather has
//! them ([`Weather`]) [F OpenVSRO, e404152d5].
//!
//! Idea: a drop or a flake is one triangle that comes up over the character and
//! falls. Each is drawn nine times, side by side, so a few hundred fill the
//! sight. All of one texture are one mesh, which is written anew each frame.
//!
//! What falls goes through roofs and into water, as in the original, whose rings
//! on the water are missing here.

use std::f32::consts::TAU;

use bevy::asset::RenderAssetUsages;
use bevy::audio::AudioPlayer;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{MeshTag, PrimitiveTopology};
use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use packets::agent::ingame::{WEATHER_RAIN, WEATHER_SNOW};
use rand::Rng;

use super::weather::Weather;
use crate::plugins::dungeon::ActiveDungeon;
use crate::plugins::effects::material::SroEffectMaterial;
use crate::plugins::hud::layer;
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;
use crate::scenes::SceneState;

/// What falls, and how.
struct Kind {
    weather: u8,
    texture: &'static str,
    /// How many come up a second for each unit of the weather's intensity.
    rate: f32,
    /// How far from the character they come up at most, along both axes.
    spread: f32,
    /// How fast they fall, and how much faster after a second.
    speed: f32,
    gain: f32,
    /// How fast they drift to a side.
    drift: f32,
    /// The top, the right and the left corner of the triangle: how far to the
    /// right and up, and where in the texture.
    corners: [(Vec2, [f32; 2]); 3],
    /// Whether the triangle stands upright. Others face the camera.
    upright: bool,
}

/// The original starts a drop 10 s into its fall.
static KINDS: [Kind; 3] = [
    Kind {
        weather: WEATHER_RAIN,
        texture: "map://weather/rain1.ddj",
        rate: 2.0,
        spread: 60.0,
        speed: 98.0,
        gain: 9.8,
        drift: 0.0,
        corners: [
            (Vec2::new(0.0, 10.0), [0.5, 0.0]),
            (Vec2::new(0.3, 0.0), [0.7, 1.0]),
            (Vec2::new(-0.3, 0.0), [0.3, 1.0]),
        ],
        upright: true,
    },
    flakes("map://weather/snow1.ddj", 0.375, 12.0),
    flakes("map://weather/snow2.ddj", 0.125, 10.0),
];

const fn flakes(texture: &'static str, rate: f32, speed: f32) -> Kind {
    Kind {
        weather: WEATHER_SNOW,
        texture,
        rate,
        spread: 100.0,
        speed,
        gain: 0.0,
        drift: 2.0,
        corners: [
            (Vec2::new(0.0, 0.5), [0.5, 0.0]),
            (Vec2::new(0.5, -0.5), [0.0, 1.0]),
            (Vec2::new(-0.5, -0.5), [1.0, 1.0]),
        ],
        upright: false,
    }
}

/// How far above the character they come up, and how far below it they are gone.
/// **Ours**: the original lets them fall 500 deep, through the ground.
const RISES: [f32; 2] = [50.0, 150.0];
const DEPTH: f32 = 60.0;

/// How far the nine of one are apart.
const APART: f32 = 50.0;

/// How long the intensity takes to follow the server's.
const FOLLOWS: f32 = 5.0;

/// All that falls of one kind.
#[derive(Component)]
struct Falling {
    kind: &'static Kind,
    mesh: Handle<Mesh>,
    bits: Vec<Bit>,
    /// The part of the next one that is due.
    due: f32,
}

/// One drop or flake.
struct Bit {
    at: Vec3,
    speed: f32,
    /// Which way it drifts, which turns around by and by.
    turn: f32,
}

impl Falling {
    /// `dt` seconds around the character at `focus`.
    fn pass(&mut self, intensity: f32, focus: Vec3, dt: f32, chance: &mut impl Rng) {
        let kind = self.kind;
        let around = 2.0 * kind.spread;
        for bit in &mut self.bits {
            bit.turn += dt;
            bit.speed += kind.gain * dt;
            let drift = Vec2::from_angle(bit.turn) * kind.drift;
            bit.at += Vec3::new(drift.x, -bit.speed, drift.y) * dt;
            // What the character leaves behind is ahead of it again.
            bit.at.x -= around * ((bit.at.x - focus.x) / around).round();
            bit.at.z -= around * ((bit.at.z - focus.z) / around).round();
        }
        self.bits.retain(|bit| bit.at.y > focus.y - DEPTH);
        self.due += intensity * kind.rate * dt;
        for _ in 0..self.due as u32 {
            let mut side = || chance.random_range(-kind.spread..kind.spread);
            let (x, z) = (side(), side());
            let y = chance.random_range(RISES[0]..RISES[1]);
            self.bits.push(Bit {
                at: focus + Vec3::new(x, y, z),
                speed: kind.speed,
                turn: chance.random_range(0.0..TAU),
            });
        }
        self.due = self.due.fract();
    }

    /// Writes them into their mesh, whose middle is at `focus`.
    fn draw(&self, focus: Vec3, camera: &GlobalTransform, mesh: &mut Mesh) {
        let up = if self.kind.upright {
            Vec3::Y
        } else {
            *camera.up()
        };
        let right = *camera.right();
        let corners = self.kind.corners;
        let corners_at = corners.map(|(at, _)| right * at.x + up * at.y);
        let count = self.bits.len() * 9 * corners.len();
        let mut positions: Vec<[f32; 3]> = Vec::with_capacity(count);
        for bit in &self.bits {
            for tile in 0..9 {
                let (x, z) = ((tile % 3) as f32 - 1.0, (tile / 3) as f32 - 1.0);
                let at = bit.at - focus + Vec3::new(x, 0.0, z) * APART;
                positions.extend(corners_at.map(|corner| (at + corner).to_array()));
            }
        }
        let uvs = corners.iter().map(|(_, uv)| *uv).cycle().take(count);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs.collect::<Vec<[f32; 2]>>());
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    }
}

/// The light of a flash, over everything but the interface.
#[derive(Component)]
struct Lightning;

const LIGHT: Color = Color::srgb(156.0 / 255.0, 156.0 / 255.0, 156.0 / 255.0);
const BRIGHTEST: f32 = 0.5;

/// How long a flash takes to its brightest, and back.
const FLASH: f32 = 0.1;

/// How often lightning strikes on the average, in seconds. The original draws it
/// one frame in 3000.
const STRIKES: f32 = 50.0;

fn set_up(
    ui_cameras: Query<Entity, With<Camera2d>>,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<SroEffectMaterial>>,
    mut commands: Commands,
) {
    for kind in &KINDS {
        // Never empty, which the renderer warns of: hidden until something falls.
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; 3]);
        let mesh = meshes.add(mesh);
        // D3DBLEND_SRCALPHA and D3DBLEND_INVSRCALPHA.
        let mut material = SroEffectMaterial {
            texture: Some(asset_server.load(kind.texture)),
            src_blend: 5,
            dst_blend: 6,
            ..default()
        };
        material.set_ldr_additive(false);
        commands.spawn((
            Name::from("Precipitation"),
            Falling {
                kind,
                mesh: mesh.clone(),
                bits: Vec::new(),
                due: 0.0,
            },
            Mesh3d(mesh),
            MeshMaterial3d(materials.add(material)),
            MeshTag::new(u32::MAX),
            NoFrustumCulling,
            NotShadowCaster,
            Visibility::Hidden,
            DespawnOnExit(SceneState::GameWorld),
        ));
    }
    let lightning = (
        Name::from("Lightning"),
        Lightning,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        BackgroundColor(LIGHT),
        Visibility::Hidden,
        Pickable::IGNORE,
        layer::LIGHTNING,
        DespawnOnExit(SceneState::GameWorld),
    );
    let mut lightning = commands.spawn(lightning);
    if let Some(camera) = ui_cameras.iter().next() {
        lightning.insert(UiTargetCamera(camera));
    }
}

fn fall(
    time: Res<Time>,
    weather: Res<Weather>,
    dungeon: Option<Res<ActiveDungeon>>,
    players: Query<&GlobalTransform, With<Player>>,
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut all: Query<(&mut Falling, &mut Transform, &mut Visibility)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut intensity: Local<f32>,
) {
    let camera = cameras.iter().find(|(camera, _)| camera.is_active);
    let (Ok(player), Some((_, camera))) = (players.single(), camera) else {
        return;
    };
    let dt = time.delta_secs();
    *intensity += (f32::from(weather.intensity) - *intensity) * (dt / FOLLOWS).min(1.0);
    let focus = player.translation();
    for (mut falling, mut place, mut visibility) in &mut all {
        if dungeon.is_some() {
            falling.bits.clear();
        } else {
            let comes = falling.kind.weather == weather.kind;
            let intensity = if comes { *intensity } else { 0.0 };
            falling.pass(intensity, focus, dt, &mut rand::rng());
        }
        if falling.bits.is_empty() {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        visibility.set_if_neq(Visibility::Inherited);
        place.translation = focus;
        if let Some(mut mesh) = meshes.get_mut(&falling.mesh) {
            falling.draw(focus, camera, &mut mesh);
        }
    }
}

/// Now and then while it rains the sky lights up, once or twice, and it thunders.
fn strike(
    time: Res<Time>,
    weather: Res<Weather>,
    dungeon: Option<Res<ActiveDungeon>>,
    options: Res<GameOptions>,
    asset_server: Res<AssetServer>,
    mut light: Query<(&mut BackgroundColor, &mut Visibility), With<Lightning>>,
    mut commands: Commands,
    // In how many seconds each flash is at its brightest.
    mut flashes: Local<Vec<f32>>,
) {
    let dt = time.delta_secs();
    for flash in flashes.iter_mut() {
        *flash -= dt;
    }
    flashes.retain(|flash| *flash > -FLASH);
    let rains = weather.kind == WEATHER_RAIN && dungeon.is_none();
    let mut chance = rand::rng();
    if rains && flashes.is_empty() && chance.random_range(0.0..STRIKES) < dt {
        let sound = chance.random_range(1..=3);
        flashes.extend(match sound {
            1 => vec![1.0 + FLASH],
            _ => vec![FLASH, 0.5 + FLASH],
        });
        if let Some(playback) = options.audio.fx_playback() {
            let sound = asset_server.load(format!("data://prim/snd/etc/lightning{sound}.wav"));
            commands.spawn((AudioPlayer::new(sound), playback));
        }
    }
    let Ok((mut color, mut visibility)) = light.single_mut() else {
        return;
    };
    let near = flashes.iter().map(|flash| 1.0 - flash.abs() / FLASH);
    let bright = near.fold(0.0, f32::max);
    if bright > 0.0 {
        color.0 = LIGHT.with_alpha(BRIGHTEST * bright);
        visibility.set_if_neq(Visibility::Inherited);
    } else {
        visibility.set_if_neq(Visibility::Hidden);
    }
}

pub(super) struct PrecipitationPlugin;

impl Plugin for PrecipitationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(SceneState::GameWorld), set_up)
            .add_systems(
                Update,
                (fall, strike)
                    .after(super::weather::apply_weather_update)
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod tests {
    use bevy::mesh::VertexAttributeValues;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    use super::*;

    fn falling(kind: &'static Kind) -> Falling {
        Falling {
            kind,
            mesh: Handle::default(),
            bits: Vec::new(),
            due: 0.0,
        }
    }

    /// At the captured 180 there are always some hundreds of each kind, all
    /// around the character, also when it runs.
    #[test]
    fn it_falls_around_the_character_as_much_as_the_weather_says() {
        let mut chance = StdRng::seed_from_u64(3);
        for (kind, usual) in KINDS.iter().zip([400..=600, 800..=1_100, 250..=400]) {
            let mut falling = falling(kind);
            let mut focus = Vec3::new(700.0, 30.0, -200.0);
            for _ in 0..60 * 30 {
                focus.x += 50.0 / 60.0;
                falling.pass(180.0, focus, 1.0 / 60.0, &mut chance);
            }
            let count = falling.bits.len();
            assert!(usual.contains(&count), "{}: {count}", kind.texture);
            for bit in &falling.bits {
                let off = bit.at - focus;
                assert!(off.x.abs().max(off.z.abs()) <= kind.spread + 0.01, "{off}");
                assert!((-DEPTH..=RISES[1]).contains(&off.y), "{off}");
            }
            for _ in 0..60 * 30 {
                falling.pass(0.0, focus, 1.0 / 60.0, &mut chance);
            }
            assert!(falling.bits.is_empty(), "{} never ends", kind.texture);
        }
    }

    #[test]
    fn each_is_drawn_nine_times_around_its_place() {
        let mut falling = falling(&KINDS[0]);
        let (focus, at) = (Vec3::new(700.0, 30.0, 0.0), Vec3::new(3.0, 20.0, 4.0));
        falling.bits.push(Bit {
            at: focus + at,
            speed: 98.0,
            turn: 0.0,
        });
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        falling.draw(focus, &GlobalTransform::IDENTITY, &mut mesh);
        let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION);
        let Some(VertexAttributeValues::Float32x3(positions)) = positions else {
            panic!("the mesh has places");
        };
        assert_eq!((positions.len(), mesh.count_vertices()), (27, 27));
        // The fifth of the nine is in the middle.
        let expected = [[3.0, 30.0, 4.0], [3.3, 20.0, 4.0], [2.7, 20.0, 4.0]];
        for (corner, expected) in positions[12..15].iter().zip(expected) {
            let off = Vec3::from_array(*corner).distance(Vec3::from_array(expected));
            assert!(off < 1e-4, "{corner:?} is not {expected:?}");
        }
    }
}
