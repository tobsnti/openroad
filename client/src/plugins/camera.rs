use crate::plugins::player::Player;
use crate::AppMode;
use crate::GameState;
use bevy::anti_alias::fxaa::Fxaa;
use bevy::anti_alias::smaa::Smaa;
use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::{Layer, RenderLayers};
use bevy::camera::{ClearColorConfig, Hdr, ImageRenderTarget, RenderTarget};
use bevy::camera_controller::free_camera::{FreeCamera, FreeCameraPlugin};
use bevy::input::mouse::{MouseMotion, MouseScrollPixelsPerLine, MouseWheel};
use bevy::pbr::ScreenSpaceTransmission;
use bevy::picking::backend::ray::{RayId, RayMap};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{PointerId, PointerLocation};
use bevy::picking::PickingSystems;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::transform::TransformSystems;
use std::f32::consts::{PI, TAU};

pub mod arrival;
pub mod obstacle;
pub mod picture;
mod reach;
pub mod shake;
pub mod told;
use obstacle::Obstacles;
use picture::PictureControls;

/// Marker for the debug-mode fly camera, driven by Bevy's first-party [`FreeCamera`] controller.
#[derive(Component, Default)]
pub struct DebugCamera;
use crate::plugins::config::graphics::{BloomSettings, EdgeSmoothing};
use crate::plugins::config::input::MouseScheme;
use crate::plugins::config::ClientConfig;
use crate::plugins::cos::RiderOf;
use crate::plugins::cursor::{pointer_over_wheel_taker, GameCursorCamera, TakesWheel};
use crate::plugins::environment::reflections::sky_reflection_env_light;
use crate::plugins::hud::head::Head;
use crate::plugins::hud::scroll_bar::notches;
use crate::plugins::map::terrain::REGION_SIZE;
use crate::plugins::map::view_range::ViewRange;
use crate::plugins::settings::options::{GameOptions, SightMode};
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::world_scene::SpawnPoints;
use crate::scenes::{in_playable_world, SceneState};

/// Tags an entity as capable of panning and orbiting.
#[derive(Component)]
#[require(shake::Shaking)]
pub struct PlayerCamera;

/// Distance the follow camera starts at [F OpenVSRO, e404152d5: CCharacterDependentData].
const CAMERA_START_DISTANCE: f32 = 40.0;
/// Radians of rotation per pixel of mouse movement while orbiting (right button held), as in
/// the original on both axes [V original client]; `input.camera_sensitivity` multiplies it.
pub const CAMERA_ORBIT_SENSITIVITY: f32 = 0.005;
/// Pitch (angle above the horizontal plane, radians) the camera starts at [F OpenVSRO,
/// e404152d5: CCharacterDependentData].
const CAMERA_START_PITCH: f32 = 0.19;
/// How quickly the camera gets to where the rig wants it, and to the height over the ground
/// that it looks at: the way that is left shrinks at this rate per second. That is ours
/// (ADR 0009): in the original it is there at once [F OpenVSRO, e404152d5: CGInterface]. With
/// the character it goes along without delay.
const CAMERA_FOLLOW_SPEED: f32 = 8.0;

/// Orbit state of the third-person follow camera: zoom via the scroll wheel,
/// yaw via right-mouse drag.
#[derive(Resource, Reflect, Clone, Copy)]
#[reflect(Resource)]
pub struct CameraRig {
    /// Distance from the character as the wheel left it, see [`CameraRig::reach`].
    pub distance: f32,
    /// Yaw around the character (radians), controlled by dragging left/right
    /// with the right mouse button held. `0` sits the camera on the +Z side.
    pub yaw: f32,
    /// Pitch above the horizontal plane (radians), dragged up/down; below it the camera
    /// looks up.
    pub pitch: f32,
}

impl Default for CameraRig {
    fn default() -> Self {
        Self {
            distance: CAMERA_START_DISTANCE,
            yaw: 0.0,
            pitch: CAMERA_START_PITCH,
        }
    }
}

impl CameraRig {
    /// The way from what the camera looks at to the camera, one unit long.
    pub fn outward(&self) -> Vec3 {
        Quat::from_rotation_y(self.yaw) * Vec3::new(0.0, self.pitch.sin(), self.pitch.cos())
    }

    /// A part of the way to `to`, around the character on the shorter side.
    pub fn toward(&self, to: &Self, part: f32) -> Self {
        let turn = (to.yaw - self.yaw + PI).rem_euclid(TAU) - PI;
        Self {
            distance: self.distance.lerp(to.distance, part),
            yaw: self.yaw + turn * part,
            pitch: self.pitch.lerp(to.pitch, part),
        }
    }
}

#[derive(Default, Component)]
pub struct CinematicCamera;

#[derive(Default, Component)]
pub struct CinematicCamera2;

#[derive(Component)]
pub struct CameraPositionText;

pub enum CameraLayers {
    Main = 0,
    /// Offscreen player-head portrait for the mini-info HUD.
    Portrait = 1,
    /// Offscreen full-body player view for the inventory equipment panel.
    PaperDoll = 2,
    /// The character in the creation, over the world.
    Creation = 3,
    // 4-6 free
    // 7-10 reserved for UI Stuff
    Ui = 8,
    LoadingScreen = 9,
    Debug = 10,
    Cursor = 11,
    Undefined,
}

/// Near plane, from `Map/config.ifo` — a `JMXVCAMR1002` record whose 111 bytes
/// parse EOF-exact (`docs/formats/camr-jmxvcamr.md`). Replaces a magic 0.5.
const NEAR: f32 = 1.0;

/// Far plane at spawn: one region past the default view distance
/// (`graphics.view`), so the projection can never clip geometry the fog has
/// not already hidden. [`apply_view_far`] then keeps the main-view cameras on
/// `ViewRange::far`, which is derived the same way from the configured view
/// distance (and the fog end never exceeds that distance).
///
/// Deliberately **not** `config.ifo`'s 5500. Our default fog runs from 3840 to
/// 5760, and Bevy's linear fog is `alpha = (d - start) / (end - start)`, so at
/// 5500 terrain is only ~86% opaque: a 5500 far plane would visibly cut
/// partially transparent geometry out of the outer fog ring and break the
/// deliberate hand-off to the horizon-matched `FOG_COLOR`. The invariant is
/// pinned by `the_far_plane_clears_the_fog_ceiling`.
///
/// The old 200000 was simply wrong: against a 0.5 near plane it gave a
/// 400,000:1 depth range. Tightening that to 7680:1 also buys depth precision
/// for the water SSR raymarch, which reads the view uniforms.
const FAR: f32 = 4.0 * REGION_SIZE;

/// Vertical field of view, in the game and in the lobby: 60°, as in the
/// original. In a still of its Donwhang Stone Cave three torches and two corners
/// of the statue's niche lie within 3 pixels of 900 at 60°, but only within 30
/// at 45°; in one of its lobby the stall's post, the cart and a basket give 60°
/// to 61° [V original client].
const FOV: f32 = std::f32::consts::FRAC_PI_3;

const PROJECTION: Projection = Projection::Perspective(PerspectiveProjection {
    fov: FOV,
    near: NEAR,
    far: FAR,
    aspect_ratio: 1.0,
    near_clip_plane: Vec4::new(0.0, 0.0, -1.0, -NEAR),
});

impl CameraLayers {
    pub fn get_2d_layers() -> [Layer; 3] {
        [
            CameraLayers::Ui.into(),
            CameraLayers::LoadingScreen.into(),
            CameraLayers::Debug.into(),
        ]
    }
}

impl Into<Layer> for CameraLayers {
    fn into(self) -> Layer {
        self as Layer
    }
}

impl From<Layer> for CameraLayers {
    fn from(item: Layer) -> Self {
        match item {
            0 => CameraLayers::Main,
            1 => CameraLayers::Portrait,
            3 => CameraLayers::Creation,
            //2, 4..7 => CameraLayers::xxx,
            8 => CameraLayers::Ui,
            9 => CameraLayers::LoadingScreen,
            10 => CameraLayers::Debug,
            11 => CameraLayers::Cursor,
            _ => CameraLayers::Undefined,
        }
    }
}

impl Default for PlayerCamera {
    fn default() -> Self {
        PlayerCamera {}
    }
}

/// Spawn the 2d UI camera every HUD and menu renders onto (`OnEnter(GameState::Loading)`).
///
/// Moved here from `plugins::ui` (#56-C), unchanged: this is a camera, and the
/// `Hdr` coupling below is the counterpart of [`attach_bloom`] in this same
/// module — keeping the two apart is what made the coupling easy to miss.
fn setup_ui_camera(mut commands: Commands, config: Res<ClientConfig>) {
    let ui_camera = commands
        .spawn((
            Camera2d,
            Camera {
                // renders after / on top of the main camera
                clear_color: ClearColorConfig::None,
                order: 1,
                ..default()
            },
            RenderLayers::from_layers(&CameraLayers::get_2d_layers()),
            // Bevy 0.20 defaults `Camera2d` to `Tonemapping::Linear`, which counts as
            // enabled: it would add a second tonemapping pass over the 3d camera's
            // already-tonemapped frame, which shares this target. The UI wants its
            // sRGB colours written through untouched, which is 0.19's default and
            // 0.20's `None`.
            bevy::render::view::Tonemapping::None,
        ))
        .id();

    // Not optional when bloom is on, despite this camera having nothing to bloom:
    // bevy keys the shared main texture on `(target, usage, format, msaa)`, so a
    // camera whose format disagrees with the 3d camera's gets its *own* texture.
    // With `clear_color: None` this pass would then composite into an empty
    // texture and blit that over the window, erasing the 3d view. See
    // `attach_bloom`.
    if config.graphics.bloom.enabled {
        commands.entity(ui_camera).insert(Hdr);
    }
}

/// Attach `ScreenSpaceTransmission` to every `Camera3d` — what bevy itself did
/// until 0.20.
///
/// Idea: a transmissive material (the high-quality water, the ice sheets) is
/// only drawn into a view that owns a transmission texture, and bevy builds one
/// only for a camera carrying this component. `bevy_pbr` registered it as a
/// required component of `Camera3d` up to 0.19
/// (`transmission/mod.rs:34-35`) and dropped that line in 0.20 (`:30`). Without
/// it the `VIEW_TRANSMISSION_TEXTURE` shader def is never set, so the binding
/// `water_hq.wesl` imports does not exist, its shader fails to process, and the
/// water never draws — one ERROR line at startup and `transmissive_3d/draws`
/// stuck at 0.
///
/// `try_` rather than the panicking form: a later bevy that registers this
/// again should be a no-op here, not a startup crash. The other reachable
/// error — a `Camera3d` archetype that already exists — would leave that camera
/// without the component and the water invisible again, so it is logged rather
/// than dropped; a silent failure is exactly what this function is about.
fn require_screen_space_transmission(app: &mut App) {
    if let Err(err) = app.try_register_required_components::<Camera3d, ScreenSpaceTransmission>() {
        info!("Camera3d does not require ScreenSpaceTransmission here: {err}");
    }
}

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        require_screen_space_transmission(app);
        app
            // TODO: ThirdPersonCameraPlugin removed - no Bevy 0.16 compatible version
            .add_plugins((FreeCameraPlugin, picture::PicturePlugin))
            // The 2d UI camera, moved here with `setup_ui_camera` (#56-C).
            .add_systems(OnEnter(GameState::Loading), setup_ui_camera)
            .init_resource::<CameraRig>()
            .add_systems(OnEnter(SceneState::GameWorld), arrival::start)
            .add_observer(arrival::look)
            // reflected so a perf capture can set the view over BRP
            // (`world.mutate_resources`, docs/perf-remote.md)
            .register_type::<CameraRig>()
            // Ungated: every scene that spawns the player+fly camera pair
            // (world sandbox AND the testing scenes) needs Tab to actually
            // switch them — the old `SceneState::WorldSandbox` gate left the fly
            // camera frozen active in the testing scenes and also lost the
            // spawn-time `AppMode` race there. Scenes without both cameras
            // hit the `single_mut()` early-returns, so this is a no-op
            // everywhere else.
            .add_systems(Update, switch_camera)
            // Before anything renders: every window camera must agree on the
            // sample count (see `apply_window_camera_msaa`).
            //
            // Ordered: a new camera is still on the window here.
            // `apply_render_scale` retargets it at once but tags it
            // `RenderScaled` by command, so unordered the MSAA pass could see
            // it in between and skip it.
            .add_systems(
                Update,
                (apply_window_camera_msaa, apply_render_scale).chain(),
            )
            .add_systems(
                PreUpdate,
                point_into_the_scaled_view
                    .after(RayMap::repopulate)
                    .in_set(PickingSystems::ProcessInput),
            )
            .init_resource::<ViewRange>()
            .add_systems(Update, apply_view_far)
            .add_systems(
                Update,
                // 4 Hz + write-on-change: rewriting the bevy_ui TextSpan
                // relayouts it, needlessly so every frame while standing still
                update_cam_position_text
                    .run_if(bevy::time::common_conditions::on_timer(
                        std::time::Duration::from_millis(250),
                    ))
                    .run_if(in_state(SceneState::WorldSandbox)),
            )
            // Ungated: every scene's cameras (world, intro, char-select) carry
            // the sky reflection probe and benefit from freezing it once baked.
            .add_systems(
                Update,
                crate::plugins::environment::reflections::freeze_baked_env_maps,
            )
            // Follow the character in PostUpdate, after all Update movement has
            // run and before transform propagation, so it samples a settled
            // player position every frame (avoids one-frame follow stutter).
            .add_systems(
                PostUpdate,
                (
                    shake::rest,
                    follow_player_camera.run_if(not(resource_exists::<told::CameraTold>)),
                    told::obey.run_if(resource_exists::<told::CameraTold>),
                    shake::shake,
                )
                    .chain()
                    .before(TransformSystems::Propagate)
                    .run_if(in_playable_world),
            );
    }
}

#[allow(dead_code)]
fn get_primary_window_size(windows: &Query<&mut Window>) -> Vec2 {
    let window = windows.single().unwrap();
    let window = Vec2::new(window.width() as f32, window.height() as f32);
    window
}

/// Spawn a camera like this
pub fn spawn_player_camera(
    app_mode: Res<State<AppMode>>,
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    existing_world_cameras: Query<Entity, Or<(With<PlayerCamera>, With<DebugCamera>)>>,
    origin: Res<WorldOrigin>,
    mut images: ResMut<Assets<Image>>,
    config: Res<ClientConfig>,
) {
    if !existing_world_cameras.is_empty() {
        return;
    }

    let is_debug_mode = *app_mode.get() == AppMode::DebugMode;
    let bloom = &config.graphics.bloom;

    let start = origin.to_render(SpawnPoints::jangan());

    // sky reflections for sheen/specular materials. Both cameras get one:
    // bevy's realtime filtering runs per-probe regardless of which camera is
    // active, so `freeze_baked_env_maps` bakes each once and then removes the
    // generator to stop the per-frame filtering cost.
    let sky_reflections = sky_reflection_env_light(&mut images);

    // spawn camera
    // TODO: ThirdPersonCamera removed - no Bevy 0.16 compatible version; re-add when available
    // DepthPrepass feeds the high-quality water's screen-space reflection raymarch (see
    // water_hq.wesl). The sample count is `graphics.msaa`, applied to every window
    // camera at once by `apply_window_camera_msaa`: the old "MSAA off makes terrain and
    // objects vanish" breakage was one camera disagreeing with the others (see
    // `MsaaSamples`), not MSAA itself. The raymarcher's depth read compiles against a
    // multisampled prepass texture too (see the comment on `DEPTH_PREPASS` in
    // water_hq.wesl).
    // Bloom (and the `Hdr` marker it requires) changes the main texture's *format*, not
    // its sample count, so it has the same agree-on-every-camera rule. See `attach_bloom`.
    let player_camera = commands
        .spawn((
            RenderLayers::layer(CameraLayers::Main.into()),
            Name::from("PlayerCamera"),
            Camera3d::default(),
            Camera {
                order: 0,
                is_active: !is_debug_mode,
                ..default()
            },
            PROJECTION,
            Transform::from_translation(start),
            Fxaa::default(),
            main_view_render_settings(&config),
            // DepthPrepass,
            PlayerCamera::default(),
            GameCursorCamera::default(),
            sky_reflections.clone(),
        ))
        .id();
    attach_bloom(&mut commands, player_camera, bloom);

    let fly_camera = commands
        .spawn((
            RenderLayers::layer(CameraLayers::Main.into()),
            Name::from("FlyCamera"),
            Camera3d::default(),
            Camera {
                order: 0,
                is_active: is_debug_mode,
                ..default()
            },
            Transform::from_translation(Vec3::new(start.x - 2.0, start.y + 2.5, start.z + 5.0))
                .looking_at(start, Vec3::Y),
            PROJECTION,
            Fxaa::default(),
            main_view_render_settings(&config),
            // DepthPrepass,
            DebugCamera,
            GameCursorCamera::default(),
            FreeCamera {
                walk_speed: 50.0,
                run_speed: 300.0,
                ..default()
            },
            sky_reflections,
        ))
        .id();
    attach_bloom(&mut commands, fly_camera, bloom);

    commands
        .spawn((
            RenderLayers::layer(CameraLayers::Debug.into()),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(12.0),
                bottom: Val::Px(12.0),
                padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.02, 0.025, 0.03, 0.72)),
            // Every number in this panel is **ours**: it is a free-camera
            // readout on the `CameraLayers::Debug` layer, not a control the
            // original has, so there is no resinfo block and no `FontIndex` to
            // resolve. 18 px is sized to be read off a screenshot.
            Name::from("Camera Position Panel"),
        ))
        .with_children(|children| {
            children
                .spawn((
                    RenderLayers::layer(CameraLayers::Debug.into()),
                    Text("Position: ".into()),
                    TextColor(Color::WHITE),
                    TextFont {
                        font_size: FontSize::Px(18.0),
                        font: asset_server
                            .load::<Font>(crate::assets::BUNDLED_FALLBACK_FACE)
                            .into(),
                        ..default()
                    },
                    Name::from("Camera Position Label"),
                ))
                .with_children(|position_text| {
                    position_text.spawn((
                        TextSpan(String::new()),
                        TextFont {
                            font_size: FontSize::Px(18.0),
                            font: asset_server
                                .load::<Font>(crate::assets::BUNDLED_FALLBACK_FACE)
                                .into(),
                            ..default()
                        },
                        TextColor(bevy::color::palettes::css::GOLD.into()),
                        CameraPositionText,
                    ));
                });
        });
}

/// Spawn only the free-fly [`DebugCamera`], made active unconditionally (no
/// [`PlayerCamera`] pairing, so nothing for `switch_camera`/Tab to toggle to
/// — `switch_camera`'s `Query::single_mut()` on `PlayerCamera` simply finds
/// none and no-ops, which is correct here). For `SceneState::WorldDebug`:
/// same render/reflection setup as `spawn_player_camera`'s fly half, minus
/// the paired follow camera and its position-panel UI, since that scene
/// wants nothing beyond terrain + a camera.
pub fn spawn_fly_camera(
    mut commands: Commands,
    origin: Res<WorldOrigin>,
    mut images: ResMut<Assets<Image>>,
    config: Res<ClientConfig>,
) {
    let bloom = &config.graphics.bloom;
    let start = origin.to_render(SpawnPoints::jangan());
    let sky_reflections = sky_reflection_env_light(&mut images);

    let fly_camera = commands
        .spawn((
            RenderLayers::layer(CameraLayers::Main.into()),
            Name::from("FlyCamera"),
            Camera3d::default(),
            Camera {
                order: 0,
                is_active: true,
                ..default()
            },
            Transform::from_translation(Vec3::new(start.x - 2.0, start.y + 2.5, start.z + 5.0))
                .looking_at(start, Vec3::Y),
            PROJECTION,
            Fxaa::default(),
            main_view_render_settings(&config),
            // DepthPrepass,
            DebugCamera,
            GameCursorCamera::default(),
            FreeCamera {
                walk_speed: 50.0,
                run_speed: 300.0,
                ..default()
            },
            sky_reflections,
        ))
        .id();
    attach_bloom(&mut commands, fly_camera, bloom);
}

/// Spawn the camera used by the process-level terrain benchmark.
///
/// This deliberately carries only the camera controller and the projection
/// shared by the normal world camera.  Post-processing, reflection probes,
/// cursor interaction and game-audio listener state belong to the full client,
/// not to a terrain-rendering floor measurement.
pub fn spawn_terrain_benchmark_camera(mut commands: Commands, origin: Res<WorldOrigin>) {
    let start = origin.to_render(SpawnPoints::jangan());
    commands.spawn((
        Name::from("Terrain benchmark fly camera"),
        Camera3d::default(),
        Camera {
            is_active: true,
            ..default()
        },
        Transform::from_translation(Vec3::new(start.x - 2.0, start.y + 2.5, start.z + 5.0))
            .looking_at(start, Vec3::Y),
        PROJECTION,
        DebugCamera,
        FreeCamera {
            walk_speed: 50.0,
            run_speed: 300.0,
            ..default()
        },
    ));
}

/// Spawn the in-game scene's camera: only the third-person follow
/// [`PlayerCamera`], made active unconditionally (no fly camera, so
/// `switch_camera` — which is World-only — never toggles it off, regardless of
/// `AppMode`). Same render/reflection setup as the World `PlayerCamera`.
pub fn spawn_game_camera(
    mut commands: Commands,
    existing_world_cameras: Query<Entity, Or<(With<PlayerCamera>, With<DebugCamera>)>>,
    origin: Res<WorldOrigin>,
    mut images: ResMut<Assets<Image>>,
    config: Res<ClientConfig>,
) {
    if !existing_world_cameras.is_empty() {
        return;
    }

    let start = origin.to_render(SpawnPoints::jangan());
    let sky_reflections = sky_reflection_env_light(&mut images);

    let camera = commands
        .spawn((
            RenderLayers::layer(CameraLayers::Main.into()),
            Name::from("PlayerCamera"),
            Camera3d::default(),
            Camera {
                order: 0,
                is_active: true,
                ..default()
            },
            PROJECTION,
            Transform::from_translation(start),
            Fxaa::default(),
            main_view_render_settings(&config),
            // DepthPrepass,
            PlayerCamera::default(),
            GameCursorCamera::default(),
            sky_reflections,
        ))
        .id();
    attach_bloom(&mut commands, camera, &config.graphics.bloom);
}

pub fn spawn_cinematic_camera<T>(
    query: Query<Entity, With<T>>,
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    config: Res<ClientConfig>,
) where
    T: Default + Component,
{
    if !query.is_empty() {
        return;
    }
    let camera = commands
        .spawn((
            RenderLayers::layer(CameraLayers::Main.into()),
            Name::from("Cinematic Camera"),
            T::default(),
            Camera3d::default(),
            Camera {
                order: 0,
                is_active: true,
                ..default()
            },
            PROJECTION,
            Fxaa::default(),
            main_view_render_settings(&config),
            // the intro scenes render harbor water too — the high-quality water's
            // reflection raymarch needs the depth prepass (see the PlayerCamera
            // comment above for the Msaa caveat)
            // DepthPrepass,
            // metal on character-selection equipment reflects the sky probe
            sky_reflection_env_light(&mut images),
        ))
        .id();
    // character select is where the `+N` enhancement shine (up to 8.0) is on
    // display, so this camera wants bloom as much as the world ones do
    attach_bloom(&mut commands, camera, &config.graphics.bloom);
}

/// Point a set of cameras at `image`, and report which ones were taken.
///
/// The ids come back because [`apply_render_scale`] has to tag exactly the
/// cameras it took with [`RenderScaled`] — it must be able to put those, and
/// only those, back on the window later.
///
/// Only `RenderTarget::Window` is rewritten, so a camera already rendering
/// offscreen (the HUD portrait and paper-doll rigs) is never stolen.
///
/// `scale_factor` is the load-bearing argument. A camera's *logical* viewport is
/// its physical size divided by this, and that logical size is what
/// `world_to_viewport` / `viewport_to_world` speak in. Both callers exploit
/// that:
///
/// - [`apply_render_scale`] sizes the image at `window_physical * scale` and
///   passes `window_scale_factor * scale`, so the logical viewport stays
///   *identical to the window's* and every screen-space call site — the picking
///   ray (`cursor`), nameplates, hit counts, world anchors — keeps working in
///   window coordinates with no conversion.
/// - `screenshot` passes the window's own scale factor so the UI lays out at the
///   same logical size it would on screen; without it a retina capture renders
///   the HUD at half size.
pub(crate) fn retarget_window_cameras<'a>(
    targets: impl Iterator<Item = (Entity, Mut<'a, RenderTarget>)>,
    image: &Handle<Image>,
    scale_factor: f32,
) -> Vec<Entity> {
    let mut retargeted = Vec::new();
    for (entity, mut target) in targets {
        if matches!(*target, RenderTarget::Window(_)) {
            *target = RenderTarget::Image(ImageRenderTarget {
                handle: image.clone(),
                scale_factor,
            });
            retargeted.push(entity);
        }
    }
    retargeted
}

/// Physical size and `ImageRenderTarget::scale_factor` for the offscreen 3D
/// target at `scale`.
///
/// The scale cancels: logical viewport = `physical / scale_factor` =
/// `(window_physical * scale) / (window_scale_factor * scale)`, which is the
/// window's own logical size. That identity is the whole design — it is what
/// lets the 3D view shrink without any screen-space code knowing — and it is
/// pinned by `the_logical_viewport_survives_scaling`.
///
/// The physical size is rounded and floored at one texel: a zero-sized render
/// target is a wgpu validation error, and a window can legitimately report 0
/// while minimised. It is also ceilinged, because supersampling can ask for a
/// texture no GPU has to offer — see [`MAX_TARGET_DIMENSION`].
pub fn render_scale_target(
    window_physical: UVec2,
    window_scale_factor: f32,
    scale: f32,
) -> (UVec2, f32) {
    let scale = fit_to_texture_limit(window_physical, scale);
    let size = (window_physical.as_vec2() * scale)
        .round()
        .as_uvec2()
        .max(UVec2::ONE);
    (size, window_scale_factor * scale)
}

/// Largest offscreen target edge we ask for. `wgpu`'s default
/// `max_texture_dimension_2d` is 8192 (`wgpu-types-29.0.4/src/limits.rs:376`;
/// the WebGL2 downlevel default at `:498` is 2048, but that path never takes a
/// supersampled scale because no preset sets one). Asking for more is a
/// validation error, and bevy quits the application on those.
const MAX_TARGET_DIMENSION: u32 = 8192;

/// `scale`, lowered until the target fits [`MAX_TARGET_DIMENSION`].
///
/// Only a supersampling scale can reach the ceiling on today's displays: a 4K
/// window at 2.0 is 7680x4320, a 5K one is 10240x5760 and gets trimmed. The
/// returned scale is what both the size *and* the target scale factor are
/// derived from, so the logical-viewport identity survives the trim.
fn fit_to_texture_limit(window_physical: UVec2, scale: f32) -> f32 {
    let longest = window_physical.max_element().max(1) as f32;
    let fits = MAX_TARGET_DIMENSION as f32 / longest;
    if scale <= fits {
        return scale;
    }
    bevy::log::warn_once!(
        "render_scale {scale}: a {}x{} window would need a {}px texture, past the {MAX_TARGET_DIMENSION}px limit; using {fits:.2}",
        window_physical.x,
        window_physical.y,
        (longest * scale).round(),
    );
    fits
}

/// Tell `camera_system` that a camera's render target changed shape.
///
/// It recomputes `Camera::computed.target_info` only when the *target* signals a
/// change — a window resize/create message, or an `AssetEvent` on the image —
/// never when the `RenderTarget` **component** is simply reassigned
/// (`bevy_render::camera::camera_system`, the `is_changed` condition). Swapping a
/// camera from an image back to the window therefore leaves it sizing its depth
/// texture from the *image*, while the colour attachment is the window:
///
/// ```text
/// Attachments have differing sizes: the depth attachment's texture view has
/// extent (1892, 792, 1) but is followed by the color attachment at index 0's
/// texture view which has (3440, 1440, 1)
/// ```
///
/// which is a validation error, and bevy quits the application on it. Going *to*
/// an image happens to work only because `Assets::add` fires `AssetEvent::Added`
/// for the new handle, which is one of the conditions.
///
/// `Projection` change detection is another of those conditions, and it is the
/// one thing here we own, so touching it is how this code says "my target's
/// dimensions moved". Pinned by `restoring_to_native_must_notify_the_camera`.
pub(crate) fn retarget_notify(projection: &mut Mut<Projection>) {
    projection.set_changed();
}

/// Marks a camera whose window target [`apply_render_scale`] swapped for the
/// offscreen image, so returning to 1.0 knows exactly what to undo.
#[derive(Component)]
pub struct RenderScaled;

/// Whether a 3D camera shows the world: it draws into the window, or into the
/// image [`apply_render_scale`] lays under the HUD. The HUD portrait and the
/// inventory paper doll are `Camera3d`s too, and draw into images of their own.
pub(crate) fn shows_the_world(target: &RenderTarget, scaled: bool) -> bool {
    scaled || matches!(target, RenderTarget::Window(_))
}

/// Among these [`main_world_camera`] finds the one the player looks through.
pub(crate) type WorldCameras<'w, 's> = Query<
    'w,
    's,
    (
        &'static Camera,
        &'static RenderTarget,
        Has<RenderScaled>,
        &'static GlobalTransform,
    ),
    With<Camera3d>,
>;

/// The camera the player looks through: the active one that shows the world.
/// An unfiltered `iter().next()` could return the portrait's or the paper
/// doll's, which made every billboard face the *portrait* camera (flat/edge-on
/// glows whenever the view direction diverged from it).
pub(crate) fn main_world_camera<'a>(cameras: &'a WorldCameras) -> Option<&'a GlobalTransform> {
    cameras
        .iter()
        .find(|(camera, target, scaled, _)| camera.is_active && shows_the_world(target, *scaled))
        .map(|(.., transform)| transform)
}

/// Marks the full-screen sprite that composites the scaled 3D image back under
/// the HUD.
#[derive(Component)]
pub struct RenderScaleBlit;

/// The live offscreen target, plus the inputs it was built for so a window
/// resize or a scale change can be detected without rebuilding every frame.
#[derive(Resource)]
pub struct RenderScaleState {
    image: Handle<Image>,
    blit: Entity,
    window_physical: UVec2,
    window_scale_factor: f32,
    scale: f32,
}

/// Render the 3D view at `graphics.render_scale` of the window and composite it
/// under a native-resolution HUD.
///
/// Idea: the frame is fill-bound, so pixels are the largest lever left — but
/// lowering the *window* resolution blurs text and icons, which is where it
/// shows. This scales only the 3D cameras: they render into an image, and one
/// full-screen sprite on the UI camera's layer stretches it back. bevy_ui draws
/// in its own pass after the 2d main pass, so the HUD is always on top of that
/// sprite without any z fighting for the ordering.
///
/// At scale 1.0 this retargets nothing and despawns anything it made, so the
/// default path is byte-identical to having no render scale at all.
///
/// Note what this *removes*: with the 3D cameras on their own image they no
/// longer share the window's main texture with the UI `Camera2d`, so the
/// `(target, usage, format, msaa)` agreement trap that [`attach_bloom`] and
/// [`apply_window_camera_msaa`] both exist to dodge simply does not apply
/// between them while a scale is active. The UI camera does have to start
/// clearing, though — it is now the only camera drawing to the window, and its
/// `ClearColorConfig::None` would otherwise leave the frame undefined wherever
/// the sprite does not land exactly.
#[allow(clippy::too_many_arguments)]
fn apply_render_scale(
    mut commands: Commands,
    settings: Option<Res<crate::plugins::dev::render_debug::RenderDebugSettings>>,
    config: Res<ClientConfig>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut images: ResMut<Assets<Image>>,
    state: Option<ResMut<RenderScaleState>>,
    mut world_cameras: Query<
        (Entity, &mut RenderTarget, &mut Projection),
        (With<Camera3d>, Without<Camera2d>),
    >,
    scaled: Query<Entity, With<RenderScaled>>,
    mut ui_camera: Query<&mut Camera, (With<Camera2d>, Without<Camera3d>)>,
    mut blit: Query<(&mut Sprite, &mut Transform), With<RenderScaleBlit>>,
    dynamic: Option<Res<crate::plugins::dynamic_resolution::DynamicRenderScale>>,
) {
    // Dynamic resolution, while on, decides. Otherwise the live panel/BRP
    // value wins once seeded; config is the fallback for the frames before
    // `seed_terrain_settings_from_config` has run, and for any build without
    // the resource at all.
    let requested = crate::plugins::config::graphics::RenderScale(
        dynamic.and_then(|dynamic| dynamic.0).unwrap_or_else(|| {
            settings
                .map(|s| s.render_scale)
                .unwrap_or(config.graphics.render_scale.0)
        }),
    );

    let Ok(window) = windows.single() else {
        return;
    };
    let window_physical = UVec2::new(window.physical_width(), window.physical_height());
    let window_scale_factor = window.scale_factor();

    // A minimised window reports 0 and cannot host a render target, so it is
    // treated as "no scaling" rather than clamped to a 1x1 image.
    if requested.is_native() || window_physical.min_element() == 0 {
        let Some(state) = state else {
            return;
        };
        // Only the cameras this system actually took: the HUD portrait and
        // paper-doll rigs are `Camera3d` too and were never on the window.
        for (entity, mut target, mut projection) in &mut world_cameras {
            if !scaled.contains(entity) {
                continue;
            }
            *target = RenderTarget::Window(bevy::window::WindowRef::Primary);
            retarget_notify(&mut projection);
            commands.entity(entity).remove::<RenderScaled>();
        }
        if let Ok(mut camera) = ui_camera.single_mut() {
            camera.clear_color = ClearColorConfig::None;
        }
        commands.entity(state.blit).despawn();
        commands.remove_resource::<RenderScaleState>();
        return;
    }

    let scale = requested.factor();
    let (size, target_scale_factor) =
        render_scale_target(window_physical, window_scale_factor, scale);
    let logical = window_physical.as_vec2() / window_scale_factor;

    if let Some(mut state) = state {
        // A scene change (intro -> character select -> world) despawns the old
        // 3D camera and spawns a new one on the window. The blit keeps drawing
        // the old camera's last frame over it — a frozen view hiding the new
        // scene — unless the newcomer is taken onto the same image.
        let late = retarget_window_cameras(
            world_cameras.iter_mut().map(|(e, target, _)| (e, target)),
            &state.image,
            target_scale_factor,
        );
        for (entity, _, mut projection) in &mut world_cameras {
            if late.contains(&entity) {
                retarget_notify(&mut projection);
                commands.entity(entity).insert(RenderScaled);
            }
        }
        if !late.is_empty() {
            info!(
                "render_scale {scale:.2}: {} late camera(s) retargeted onto the offscreen image",
                late.len()
            );
        }
        if state.scale == scale
            && state.window_physical == window_physical
            && state.window_scale_factor == window_scale_factor
        {
            return;
        }
        // Another size is another image, not this one resized. Bevy draws a sprite
        // with a material, which keeps the texture it was prepared with: the
        // image changing under it does not prepare it again, and the blit would
        // show the last frame of the old texture from then on.
        let image = images.add(render_scale_image(size, config.graphics.bloom.enabled));
        for (entity, mut target, mut projection) in &mut world_cameras {
            // the portrait and the paper doll draw into images too, their own
            if late.contains(&entity) || scaled.contains(entity) {
                *target = RenderTarget::Image(ImageRenderTarget {
                    handle: image.clone(),
                    scale_factor: target_scale_factor,
                });
                retarget_notify(&mut projection);
            }
        }
        if let Ok((mut sprite, mut transform)) = blit.single_mut() {
            sprite.image = image.clone();
            sprite.custom_size = Some(logical);
            transform.translation = Vec3::new(0.0, 0.0, BLIT_Z);
        }
        state.image = image;
        state.scale = scale;
        state.window_physical = window_physical;
        state.window_scale_factor = window_scale_factor;
        return;
    }

    let image = images.add(render_scale_image(size, config.graphics.bloom.enabled));
    let taken = retarget_window_cameras(
        world_cameras.iter_mut().map(|(e, target, _)| (e, target)),
        &image,
        target_scale_factor,
    );
    for (entity, _, mut projection) in &mut world_cameras {
        if taken.contains(&entity) {
            retarget_notify(&mut projection);
        }
    }
    if taken.is_empty() {
        // No 3D camera on the window yet (the scene is still loading). Retry
        // next frame rather than leaving a blit over an empty target.
        return;
    }
    for entity in &taken {
        commands.entity(*entity).insert(RenderScaled);
    }

    let blit = commands
        .spawn((
            Name::from("RenderScaleBlit"),
            Sprite {
                image: image.clone(),
                custom_size: Some(logical),
                ..default()
            },
            Transform::from_xyz(0.0, 0.0, BLIT_Z),
            RenderScaleBlit,
            RenderLayers::layer(CameraLayers::Ui.into()),
        ))
        .id();

    if let Ok(mut camera) = ui_camera.single_mut() {
        camera.clear_color = ClearColorConfig::Default;
    }

    info!(
        "render_scale {scale:.2}: 3D at {}x{}, HUD at {}x{} ({} camera(s) retargeted)",
        size.x,
        size.y,
        window_physical.x,
        window_physical.y,
        taken.len()
    );

    commands.insert_resource(RenderScaleState {
        image,
        blit,
        window_physical,
        window_scale_factor,
        scale,
    });
}

/// The rays of the pointer into a view that [`apply_render_scale`] took off the
/// window, whose coordinates it has ([`render_scale_target`]). Bevy makes them only
/// for a camera that draws where the pointer is, and without one nobody in the world
/// can be clicked.
fn point_into_the_scaled_view(
    cameras: Query<(Entity, &Camera, &GlobalTransform), With<RenderScaled>>,
    pointers: Query<(&PointerId, &PointerLocation)>,
    mut rays: ResMut<RayMap>,
) {
    for (camera, view, transform) in cameras.iter().filter(|(_, view, _)| view.is_active) {
        for (&pointer, place) in &pointers {
            let place = place.location();
            let ray = place.and_then(|at| view.viewport_to_world(transform, at.position).ok());
            if let Some(ray) = ray {
                rays.map.insert(RayId::new(camera, pointer), ray);
            }
        }
    }
}

/// Far enough back that anything else drawn on the UI camera's 2d layers (the
/// loading screen, debug sprites) composites over the 3D view rather than
/// under it, and still inside what that camera sees: on its far plane, at
/// -1000, the view is clipped and every scale but 1.0 shows an empty world.
const BLIT_Z: f32 = -999.0;

/// The offscreen colour target the scaled 3D view renders into.
///
/// The format has to match what the cameras expect to write, and that is the
/// third axis of the same `(target, usage, format, msaa)` coupling
/// [`attach_bloom`] documents: `Bloom` requires `Hdr`, and an `Hdr` camera's
/// emissive and `+N` shine values only survive on a float target. Writing them
/// into an 8-bit image would clip exactly the highlights bloom exists to catch,
/// so the format follows the bloom setting rather than being a fixed default.
///
/// The image holds no pixels: the cameras draw into it every frame, so it needs
/// no fill.
fn render_scale_image(size: UVec2, hdr: bool) -> Image {
    let format = if hdr {
        TextureFormat::Rgba16Float
    } else {
        TextureFormat::Rgba8UnormSrgb
    };
    let mut image = Image::new_uninit(
        Extent3d {
            width: size.x.max(1),
            height: size.y.max(1),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage =
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
    image
}

/// The two per-pixel render settings the main-view cameras take from config.
///
/// Both are bevy defaults that were never chosen here, and both cost per *lit
/// screen pixel* rather than per draw or per shadow-map texel — which is what
/// makes them levers on a fill-bound frame. Returned as one bundle so the four
/// spawn sites cannot drift apart, and so the reason they travel together is
/// written once. See `config::graphics::{ShadowFiltering, TonemappingConfig}`.
///
/// Unlike `Msaa` these need no cross-camera agreement — they do not participate
/// in the shared main texture's `(target, usage, format, msaa)` key — so they
/// are inserted at the spawn sites rather than driven by a system.
pub(crate) fn main_view_render_settings(
    config: &ClientConfig,
) -> (
    bevy::light::ShadowFilteringMethod,
    bevy::render::view::Tonemapping,
    bevy::render::view::DebandDither,
) {
    (
        config.graphics.shadows.filtering.to_method(),
        config.graphics.tonemapping.to_tonemapping(),
        config.graphics.tonemapping.to_deband_dither(),
    )
}

/// Keep every camera that draws to the window on the configured sample count
/// (`graphics.msaa`), edge smoothing (`graphics.edge_smoothing`), sharpening
/// (`graphics.sharpening`) and picture (`graphics.picture`), at spawn and again on every config edit, and give
/// a new camera the switches it only takes at spawn: `depth_prepass` and
/// `sky_reflections`.
///
/// This is a system rather than an insert at each spawn site on purpose. Bevy
/// keys the shared main texture on `(target, usage, format, msaa)`, so the
/// cameras drawing to the window must *all* agree or the disagreeing one gets
/// its own texture — and the UI `Camera2d`, which clears nothing, then blits an
/// empty texture over the 3D view. That failure has already happened once on
/// the `format` axis of the same key (see [`attach_bloom`] and
/// [`setup_ui_camera`]), and it happened because agreement was a thing to
/// remember at a spawn site. Driving it off `Added<Camera>` means a camera
/// added later cannot forget, and driving it off the config's change tick
/// means an edit cannot leave one behind.
///
/// The offscreen portrait / paper-doll rigs render to their own images, which
/// are keyed separately, so they are deliberately left alone. A view
/// [`apply_render_scale`] has taken off the window is not one of them: it goes
/// back to the window at scale 1.0 and has to agree there.
///
/// **What follows an edit.** Bevy switches all three on a running camera
/// (`bevy-0.20.1/examples/3d/anti_aliasing.rs:66-141`, `:239-247`), and the
/// pipelines of this crate re-specialize on the view key every frame
/// (`map::terrain::render`, `effects::instanced`). FXAA goes through
/// `Fxaa::enabled` instead of removing the component, because only the spawn
/// sites know which camera carries the pass at all (the terrain benchmark
/// camera carries none, and so gets no [`Smaa`] either), and bevy skips a disabled pass and its pipeline
/// (`bevy_anti_alias-0.20.1/src/fxaa/node.rs:22`, `mod.rs:200`). The depth
/// prepass, occlusion culling and the sky probe stay spawn-only; re-adding the
/// probe would need the image only the spawn sites build.
///
/// **The sharpening pass.** The original client has no post-processing at all,
/// so this is a deliberate deviation (ADR 0009): FXAA and a render scale below
/// 1.0 both work by blurring, and contrast-adaptive sharpening is the pass
/// built to give that blur its drawing back — bevy's own words,
/// `bevy_anti_alias-0.20.0/src/contrast_adaptive_sharpening/mod.rs:29-30`
/// ("usually used in combination with shader based anti-aliasing methods such
/// as FXAA or TAA to regain some of the lost detail"). It needs no ordering
/// work here because it orders itself behind FXAA and SMAA in the post-process
/// set (`mod.rs:120-131`), and it is a fullscreen *fragment* pass
/// (`mod.rs:170-174`: a `RenderPipelineDescriptor` with a `FragmentState`, no
/// compute, no storage buffers), so it also runs under
/// `OPENROAD_GPU_BASELINE=gl33` and `--features gles`.
///
/// One limit worth naming, because it decides where the pass would have to
/// move to be perfect: it sharpens the camera's *own* output, which with
/// `graphics.render_scale < 1.0` is the image before the blit sprite stretches
/// it to the window (`apply_render_scale`), so the stretch softens part of the
/// gain again. The preset ladder answers that by sharpening hardest exactly
/// there (`low: 0.8`). Sharpening after the stretch would mean hanging the pass
/// on the compositing `Camera2d` instead — which is possible without touching
/// the HUD, since `bevy_ui_render-0.20.0/src/lib.rs:298` orders the UI pass
/// after `Core2dSystems::PostProcess` — but it would make the world's
/// sharpness depend on the shared-main-texture coupling this very function
/// exists to keep, so it stays a separate, measurable change.
fn apply_window_camera_msaa(
    mut commands: Commands,
    config: Res<ClientConfig>,
    // RenderTarget is its own component in 0.19, not a field on Camera.
    mut cameras: Query<(
        Entity,
        Ref<Camera>,
        &RenderTarget,
        Has<RenderScaled>,
        Has<Camera3d>,
        Option<&mut Fxaa>,
    )>,
) {
    let edited = config.is_changed();
    let msaa = config.graphics.msaa.to_msaa();
    for (entity, camera, target, scaled, is_3d, fxaa) in &mut cameras {
        let spawned = camera.is_added();
        let on_window = scaled || matches!(target, RenderTarget::Window(_));
        if !on_window || !(spawned || edited) {
            continue;
        }
        commands.entity(entity).insert(msaa);
        if spawned && is_3d && config.graphics.depth_prepass {
            commands
                .entity(entity)
                .insert(bevy::core_pipeline::prepass::DepthPrepass);
            // `graphics.occlusion_culling` reads the prepass's depth
            if config.graphics.occlusion_culling {
                commands
                    .entity(entity)
                    .insert(bevy::render::occlusion_culling::OcclusionCulling);
            }
        }
        // `graphics.sky_reflections`: the spawn sites always attach the sky
        // environment map; without it no lit pixel samples it at all.
        if spawned && is_3d && !config.graphics.sky_reflections {
            commands.entity(entity).remove::<(
                bevy::light::GeneratedEnvironmentMapLight,
                bevy::light::EnvironmentMapLight,
            )>();
        }
        // `graphics.edge_smoothing`: `Fxaa` from the spawn site marks the cameras
        // that are smoothed at all; at most one of the two passes runs on them.
        if let Some(mut fxaa) = fxaa {
            let smoothing = config.graphics.edge_smoothing;
            fxaa.enabled = smoothing == EdgeSmoothing::Fxaa;
            if smoothing == EdgeSmoothing::Smaa {
                commands.entity(entity).insert(Smaa::default());
            } else {
                commands.entity(entity).remove::<Smaa>();
            }
        }
        // The sharpening pass (see the note above). Inserted rather than
        // switched, unlike FXAA, because it carries a strength and the
        // spawn sites have no config to carry it from.
        if is_3d {
            commands
                .entity(entity)
                .insert(config.graphics.sharpening.to_cas());
            match PictureControls::from_settings(config.graphics.picture) {
                Some(controls) => {
                    commands.entity(entity).insert(controls);
                }
                None => {
                    commands.entity(entity).remove::<PictureControls>();
                }
            }
        }
    }
}

/// Keep the main-view cameras' far plane on `ViewRange::far` (`graphics.view`).
///
/// Bevy's projection is infinite reverse-Z, so `far` clips no depth; it only
/// sets the frustum's far plane for CPU culling. Following the view distance
/// therefore matters most when it shrinks, since everything past the plane
/// then skips culling and extraction. The cameras are picked by their `Main`
/// render layer: the offscreen portrait and paper-doll rigs carry their own
/// projections. Reads before writing, so an unchanged plane is not
/// change-flagged every frame.
fn apply_view_far(
    view: Res<ViewRange>,
    mut cameras: Query<(&mut Projection, &RenderLayers), With<Camera3d>>,
) {
    let main = RenderLayers::layer(CameraLayers::Main.into());
    for (mut projection, layers) in &mut cameras {
        if !layers.intersects(&main) {
            continue;
        }
        if matches!(&*projection, Projection::Perspective(p) if p.far != view.far) {
            if let Projection::Perspective(p) = &mut *projection {
                p.far = view.far;
            }
        }
    }
}

/// Give a main-view camera the configured bloom, if enabled.
///
/// `Bloom` is `#[require(Hdr)]`, so this also flips the camera's main texture to
/// a float format. That is the whole point — the emissive/shine values above 1.0
/// only survive on an HDR target — but it comes with a trap: bevy keys the
/// shared main texture on `(target, usage, format, msaa)`, so *every* camera
/// drawing to the window must agree on the format. The UI `Camera2d` therefore
/// gets a matching `Hdr` in [`setup_ui_camera`]; without it the 2d pass
/// composites into a second, empty texture and blits it over the 3d view.
///
/// The offscreen portrait / paper-doll cameras render to their own `Rgba8`
/// images and must stay LDR, which is why this is opt-in per camera rather than
/// a blanket `Query<&Camera>` pass.
pub fn attach_bloom(commands: &mut Commands, camera: Entity, settings: &BloomSettings) {
    if settings.enabled {
        commands.entity(camera).insert(settings.to_bloom());
    }
}

/// Which mouse devices the camera is allowed to consume.
///
/// Idea: vanilla splits the two mouse devices between *changing the view* and
/// *using a shortcut* — never both on the camera. Which way round is the
/// player's choice, persisted as SROptionSet id 3101 (`isMouseShortcutSwapped`,
/// `textuisystem.txt` 917/918). This struct is what the camera reads so that
/// the option is an actual behaviour and not a value nobody consumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseCameraRoles {
    /// Wheel notches zoom the camera.
    pub wheel_changes_view: bool,
    /// Holding the right button orbits the camera.
    pub right_button_changes_view: bool,
}

/// Resolve the mouse roles from the config knob + the persisted option.
///
/// `mouse_shortcut_swapped` is the id-3101 bool. *Swapped* means the shortcut
/// moved to the wheel, i.e. 918 `UIIT_STT_USE_WHEEL_TO_USE_SKILL`, and the right
/// button changes the view instead. Unswapped is 917
/// `UIIT_STT_USE_WHEEL_TO_CHANGE_SIGHT`, the default [F OpenVSRO, e404152d5:
/// `CIFOption_Input::ApplySettings`, `ResetDefaults`].
///
/// What is left over uses the mouse's quickslot
/// (`hud::underbar::keys::mouse_slot_button`).
pub fn mouse_camera_roles(scheme: MouseScheme, mouse_shortcut_swapped: bool) -> MouseCameraRoles {
    match scheme {
        // Non-original: both devices drive the camera (see `config::input`).
        MouseScheme::ZoomOrbit => MouseCameraRoles {
            wheel_changes_view: true,
            right_button_changes_view: true,
        },
        MouseScheme::Vanilla => MouseCameraRoles {
            wheel_changes_view: !mouse_shortcut_swapped,
            right_button_changes_view: mouse_shortcut_swapped,
        },
    }
}

/// Which orbit axes the player still controls in a given [`SightMode`].
///
/// Idea: the original defines its three view modes by *what they take away*,
/// not by three separate cameras — see the `_DESC1/2` strings quoted on
/// [`SightMode`]. So the mode is a constraint applied to the one
/// [`CameraRig`] we already have, and this struct is that constraint made
/// explicit so it can be tested without a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SightAxes {
    /// The drag's horizontal component moves the camera. False in
    /// [`SightMode::ThirdPerson`], where yaw is pinned behind the character.
    pub yaw_is_free: bool,
    /// The drag's vertical component moves the camera. False in
    /// [`SightMode::Quarter`], whose "height is fixed to this perspective": to the
    /// pitch it had [F OpenVSRO, e404152d5: CGInterface].
    pub pitch_is_free: bool,
}

/// Resolve a [`SightMode`] into the axes it leaves the player.
///
/// Zoom is deliberately free in all three: no mode's description mentions
/// distance, and taking the wheel away in two of three modes would be an
/// invention on top of the transcription.
pub fn sight_axes(mode: SightMode) -> SightAxes {
    match mode {
        SightMode::Free => SightAxes {
            yaw_is_free: true,
            pitch_is_free: true,
        },
        SightMode::ThirdPerson => SightAxes {
            yaw_is_free: false,
            pitch_is_free: true,
        },
        SightMode::Quarter => SightAxes {
            yaw_is_free: true,
            pitch_is_free: false,
        },
    }
}

/// The rig yaw that puts the camera directly behind `player`.
///
/// The rig's horizontal offset direction is `from_rotation_y(yaw) * +Z` and a
/// Bevy transform faces `-Z`, so "behind" is exactly the player's own Y euler
/// angle — no offset term, which is why this is a one-liner rather than a
/// constant someone would later have to justify.
fn yaw_behind(player: &Transform) -> f32 {
    player.rotation.to_euler(EulerRot::YXZ).0
}

/// Third-person camera that follows the character: the scroll wheel zooms, and
/// dragging with the right mouse button held orbits it freely around the character
/// (yaw + pitch). The camera sits at the rig's yaw/pitch and smoothly gets there.
///
/// Which of the two devices it may use comes from [`mouse_camera_roles`]; a
/// device the camera does not own still has its events drained here, so a
/// scheme change never replays a backlog.
#[allow(clippy::too_many_arguments)]
fn follow_player_camera(
    time: Res<Time>,
    mut scroll: MessageReader<MouseWheel>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    mut motion: MessageReader<MouseMotion>,
    buttons: Res<ButtonInput<MouseButton>>,
    config: Res<ClientConfig>,
    options: Res<GameOptions>,
    mut rig: ResMut<CameraRig>,
    player_query: Query<(&Transform, Option<&RiderOf>), (With<Player>, Without<PlayerCamera>)>,
    rides: Query<(&Transform, Head), Without<PlayerCamera>>,
    mut camera_query: Query<&mut Transform, With<PlayerCamera>>,
    (hover_map, nodes, parents): (
        Res<HoverMap>,
        Query<(&Node, Has<TakesWheel>)>,
        Query<&ChildOf>,
    ),
    system_messages: Query<
        &bevy::ui::RelativeCursorPosition,
        With<crate::plugins::hud::system_message::ui::SystemMessageWindow>,
    >,
    obstacles: Obstacles,
    // how high over the ground it looked in the last frame, and where it was from there
    mut last: Local<Option<(f32, CameraRig)>>,
) {
    let input = &config.input;
    let roles = mouse_camera_roles(input.mouse_scheme, options.keymap.mouse_shortcut_swapped);

    // The wheel over a list, a map or the system messages moves that, not the
    // camera.
    let is_taken = pointer_over_wheel_taker(hover_map, nodes, parents)
        || system_messages.iter().any(|cursor| cursor.cursor_over());
    for event in scroll.read() {
        if is_taken || !roles.wheel_changes_view {
            continue;
        }
        // Scrolling up (positive) pulls the camera in.
        rig.pull(
            notches(event.unit, event.y, *pixels_per_line),
            input.camera_farthest,
        );
    }
    // The options may take the far end in while the camera is out there.
    if rig.distance > input.camera_farthest {
        rig.pull(0.0, input.camera_farthest);
    }

    // Orbit only while the right button is held (left click is move-to); when
    // it isn't, drop the accumulated motion so it doesn't jump on the next drag.
    // An axis the sight mode has taken away still consumes its half of the
    // drag rather than banking it, so switching back to Free does not snap.
    let axes = sight_axes(options.camera.sight);
    if roles.right_button_changes_view && buttons.pressed(MouseButton::Right) {
        let mut turn: Vec2 = motion.read().map(|m| m.delta).sum();
        turn *= CAMERA_ORBIT_SENSITIVITY * input.camera_sensitivity;
        if input.camera_invert_y {
            turn.y = -turn.y;
        }
        if axes.yaw_is_free {
            rig.yaw -= turn.x;
        }
        if axes.pitch_is_free {
            // Drag down (positive) tilts the camera overhead toward top-down.
            rig.pitch = (rig.pitch + turn.y).clamp(reach::LOWEST, reach::HIGHEST);
        }
    } else {
        motion.clear();
    }

    let Ok((player, rider)) = player_query.single() else {
        return;
    };

    // Third person: the camera stays behind the character, so yaw is re-derived
    // every frame from the character rather than dragged.
    if !axes.yaw_is_free {
        rig.yaw = yaw_behind(player);
    }
    let Ok(mut camera) = camera_query.single_mut() else {
        return;
    };

    let ride = rider.and_then(|rider| rides.get(rider.0).ok());
    // Not the saddle, which goes up and down with the gait.
    let ground = ride.as_ref().map_or(player, |(ride, _)| *ride).translation;
    let ride = ride.map(|(ride, head)| ride.scale.y * head.top());

    // As far in the same time, in however many frames.
    let part = 1.0 - (-CAMERA_FOLLOW_SPEED * time.delta_secs()).exp();
    let wanted = CameraRig {
        distance: rig.reach(),
        ..*rig
    };
    let mut seat = last.map_or(wanted, |(_, seat)| seat.toward(&wanted, part));
    // A saddle lifts what one looks at from one frame to the next.
    let height = reach::aim(player.scale.y, ride, seat.distance);
    let height = last.map_or(height, |(last, _)| last.lerp(height, part));
    let target = ground + Vec3::Y * height;
    // Closer at once when something comes between, out again at the follow speed.
    let line = obstacles.free(target, seat.outward() * seat.distance);
    seat.distance = line.length();
    *last = Some((height, seat));
    camera.translation = target + line;
    camera.look_at(target, Vec3::Y);
}

fn switch_camera(
    app_mode: Res<State<AppMode>>,
    mut player_cam_query: Query<&mut Camera, (With<PlayerCamera>, Without<DebugCamera>)>,
    mut fly_cam_query: Query<&mut Camera, (Without<PlayerCamera>, With<DebugCamera>)>,
) {
    let Ok(mut player_cam) = player_cam_query.single_mut() else {
        return;
    };
    let Ok(mut fly_cam) = fly_cam_query.single_mut() else {
        return;
    };

    // Compared first: a `Camera` write marks it changed, and Bevy's
    // `camera_system` then recomputes both cameras' projection and target
    // info, every frame for a flag that flips only on the debug hotkey.
    let is_debug_mode = *app_mode.get() == AppMode::DebugMode;
    if fly_cam.is_active != is_debug_mode {
        fly_cam.is_active = is_debug_mode;
    }
    if player_cam.is_active == is_debug_mode {
        player_cam.is_active = !is_debug_mode;
    }
}

pub fn despawn_cinematic_camera<T>(
    mut commands: Commands,
    cinematic_cam_query: Query<Entity, With<T>>,
) where
    T: Default + Component,
{
    cinematic_cam_query.iter().for_each(|cam| {
        commands.entity(cam).despawn();
    });
}

pub fn disable_camera<T>(mut cinematic_cam_query: Query<&mut Camera, With<T>>)
where
    T: Default + Component,
{
    cinematic_cam_query.iter_mut().for_each(|mut cam| {
        cam.is_active = false;
    });
}

pub fn enable_camera<T>(mut cinematic_cam_query: Query<&mut Camera, With<T>>)
where
    T: Default + Component,
{
    cinematic_cam_query.iter_mut().for_each(|mut cam| {
        cam.is_active = true;
    });
}

fn update_cam_position_text(
    cam_query: Query<(&GlobalTransform, &Camera), With<Camera3d>>,
    mut text_query: Query<&mut TextSpan, With<CameraPositionText>>,
    origin: Res<WorldOrigin>,
) {
    for (transform, camera) in cam_query.iter() {
        if !camera.is_active {
            continue;
        }
        let Ok(mut text) = text_query.single_mut() else {
            return;
        };
        let position = transform.translation();
        // region ids live in SRO space; the camera is in render space
        let region = origin.to_sro(position) / 1920.0;

        let formatted = format!("{position} - Region {} x {}", -region.x, region.z);
        if text.0 != formatted {
            text.0 = formatted;
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// bevy 0.20 stopped attaching `ScreenSpaceTransmission` to `Camera3d`
    /// (`require_screen_space_transmission`), and the consequence is invisible
    /// to `make ci`: no transmission texture means a shader def is missing,
    /// which means `water_hq.wesl` fails to process, which means the water
    /// silently does not draw. Only a GPU run shows that, so the gate here is
    /// the registration itself.
    #[test]
    fn a_camera_3d_carries_screen_space_transmission() {
        let mut app = App::new();
        require_screen_space_transmission(&mut app);

        let camera = app.world_mut().spawn(Camera3d::default()).id();

        assert!(
            app.world().get::<ScreenSpaceTransmission>(camera).is_some(),
            "without it the view gets no transmission texture and every \
             transmissive material (water, ice) stops drawing"
        );
    }

    /// The three sight modes are defined by which orbit axis they remove — see
    /// the `_DESC` rows named on [`SightMode`]. If this table ever drifts, the
    /// pane's descriptions become false advertising.
    #[test]
    fn each_sight_mode_removes_the_axis_its_own_description_names() {
        // `UIIT_STT_SIGHT_FREE_DESC2`: the mouse turns it in every direction.
        let free = sight_axes(SightMode::Free);
        assert!(free.yaw_is_free && free.pitch_is_free);

        // `UIIT_STT_SIGHT_THIRD_PERSON_DESC2`: it stays behind the character.
        let third = sight_axes(SightMode::ThirdPerson);
        assert!(
            !third.yaw_is_free,
            "third person pins yaw behind the character"
        );
        assert!(third.pitch_is_free, "only the yaw is named as fixed");

        // `UIIT_STT_SIGHT_QUATER_VIEW_DESC1`: it stays at one height.
        let quarter = sight_axes(SightMode::Quarter);
        assert!(quarter.yaw_is_free, "only the height is named as fixed");
        assert!(!quarter.pitch_is_free);
    }

    /// No mode's description mentions distance, so taking the wheel away would
    /// be an invention on top of a transcription (ADR-0009).
    #[test]
    fn no_sight_mode_takes_the_zoom_away() {
        for mode in SightMode::ALL {
            let axes = sight_axes(mode);
            assert!(
                axes.yaw_is_free || axes.pitch_is_free,
                "{mode:?} would leave the player no orbit control at all"
            );
        }
    }

    /// "Behind" has to be derived, not guessed: the rig's horizontal offset is
    /// `from_rotation_y(yaw) * +Z` and a Bevy transform faces `-Z`, so the
    /// camera must land on the side the character's back is on.
    #[test]
    fn yaw_behind_puts_the_camera_at_the_characters_back() {
        for angle in [0.0f32, 1.0, -2.0, std::f32::consts::PI] {
            let player = Transform::from_rotation(Quat::from_rotation_y(angle));
            let yaw = yaw_behind(&player);

            let horizontal = Quat::from_rotation_y(yaw) * Vec3::Z;
            let back = player.rotation * Vec3::Z;
            assert!(
                horizontal.dot(back) > 0.999,
                "at yaw {angle} the camera sat at {horizontal:?}, not behind ({back:?})"
            );
        }
    }

    /// A restart must not silently move anybody's camera: the shipped default
    /// is the free orbit openroad already had. (Which mode vanilla defaults to
    /// is UNKNOWN — no option tree in `resinfo/` carries a default value.)
    #[test]
    fn the_default_sight_mode_is_the_behaviour_we_already_shipped() {
        let options = GameOptions::default();
        assert_eq!(options.camera.sight, SightMode::Free);
        let axes = sight_axes(options.camera.sight);
        assert!(axes.yaw_is_free && axes.pitch_is_free);
    }

    /// #605: SROptionSet id 3101 was parsed, persisted and read by nobody.
    /// These are the two vanilla states of `textuisystem.txt` 917/918 — exactly
    /// one device changes the view, the other is reserved for shortcuts.
    #[test]
    fn vanilla_mouse_scheme_gives_the_camera_one_device() {
        // 917 `..._TO_CHANGE_SIGHT`: wheel changes view, right button shortcuts.
        let unswapped = mouse_camera_roles(MouseScheme::Vanilla, false);
        assert!(unswapped.wheel_changes_view);
        assert!(!unswapped.right_button_changes_view);

        // 918 `..._TO_USE_SKILL`: wheel uses the shortcut, right button views.
        let swapped = mouse_camera_roles(MouseScheme::Vanilla, true);
        assert!(!swapped.wheel_changes_view);
        assert!(swapped.right_button_changes_view);

        // The pair always swaps both devices at once, never neither/both.
        assert_ne!(unswapped, swapped);
    }

    /// Our own scheme is the named non-original one (ADR-0009): it puts both
    /// devices on the camera, which is neither vanilla state, and it must stay
    /// unaffected by id 3101.
    #[test]
    fn zoom_orbit_scheme_ignores_the_persisted_option() {
        for swapped in [false, true] {
            let roles = mouse_camera_roles(MouseScheme::ZoomOrbit, swapped);
            assert!(roles.wheel_changes_view);
            assert!(roles.right_button_changes_view);
        }
    }

    /// Bevy's linear fog is `alpha = (d - start) / (end - start)`, with both
    /// planes from `graphics.view` (`map::terrain::rendering::fog`). Anything
    /// the far plane cuts before `end` is still partly transparent, so it pops
    /// out of view instead of finishing its fade into `FOG_COLOR`.
    ///
    /// `config.ifo`'s 5500 sits 260 units inside our default 5760 fog end —
    /// only ~86% opaque — which is why #108 does not adopt it verbatim.
    #[test]
    fn the_far_plane_clears_the_fog_ceiling() {
        let view = ViewRange::default();
        assert_eq!(FAR, view.far, "the spawn far plane is the default view's");
        // the configured fog never ends past the view distance, which the far
        // plane always clears by a region
        for view_distance in [1920.0, 2880.0, 5760.0, 9600.0] {
            let view = ViewRange::from_settings(&crate::plugins::config::graphics::ViewSettings {
                view_distance,
                fog_end: 9600.0,
                ..default()
            });
            assert!(
                view.far >= view.fog_end,
                "far plane {} clips geometry the fog has not hidden yet (fog ends at {})",
                view.far,
                view.fog_end
            );
        }
    }

    /// The old 200000 far plane against a 0.5 near plane gave a 400,000:1 depth
    /// range, which is where the depth buffer loses precision. Keep the ratio
    /// in a sane band — this is the reason the fix is worth making at all.
    #[test]
    fn the_depth_range_stays_precise() {
        assert!(NEAR > 0.0);
        assert!(
            FAR / NEAR <= 20_000.0,
            "depth range {}:1 is too wide for f32 depth precision",
            FAR / NEAR
        );
    }

    /// A player with a camera behind him, and the ride he may get on. Its model has not loaded.
    fn following() -> (App, [Entity; 3]) {
        use crate::assets::{bms::BmsAsset, nvm::NvmAsset};

        let mut app = App::new();
        app.insert_resource(super::render_scale_tests::test_config())
            .init_resource::<Time>()
            .init_resource::<MouseScrollPixelsPerLine>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<HoverMap>()
            .init_resource::<GameOptions>()
            .init_resource::<CameraRig>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<NvmAsset>>()
            .init_resource::<Assets<BmsAsset>>()
            .add_message::<MouseWheel>()
            .add_message::<MouseMotion>()
            .add_systems(Update, follow_player_camera);
        let world = app.world_mut();
        let player = world.spawn((Player, Transform::default())).id();
        let ride = world.spawn(Transform::from_scale(Vec3::splat(2.0))).id();
        let camera = world.spawn((PlayerCamera, Transform::default())).id();
        (app, [player, ride, camera])
    }

    /// The view comes around the character without coming nearer, the short way, and as far in a
    /// fifth of a second whether that takes two frames or twenty.
    #[test]
    fn the_view_comes_around_the_character() {
        let [few, many] = [2, 20].map(|frames| {
            let (mut app, [_, _, camera]) = following();
            let at = |app: &App| app.world().get::<Transform>(camera).unwrap().translation;
            app.update();
            let before = at(&app);
            app.world_mut().resource_mut::<CameraRig>().yaw = 6.0;
            for _ in 0..frames {
                let frame = std::time::Duration::from_secs_f32(0.2 / frames as f32);
                app.world_mut().resource_mut::<Time>().advance_by(frame);
                app.update();
                let (from, to) = (before.xz().length(), at(&app).xz().length());
                assert!((from - to).abs() < 0.01, "from {from} to {to}");
            }
            at(&app)
        });
        assert!(few.distance(many) < 0.01, "{few} and {many}");
        assert!(many.x < 0.0, "{many}");
    }

    /// The three rows of the View tab: how far a drag turns, which way is up, how far out.
    #[test]
    fn the_camera_follows_its_options() {
        let drag = |sensitivity: f32, invert_y: bool| {
            let (mut app, _) = following();
            let world = app.world_mut();
            let mut config = world.resource_mut::<ClientConfig>();
            config.input.camera_sensitivity = sensitivity;
            config.input.camera_invert_y = invert_y;
            world
                .resource_mut::<ButtonInput<MouseButton>>()
                .press(MouseButton::Right);
            world.write_message(MouseMotion {
                delta: Vec2::new(10.0, 20.0),
            });
            app.update();
            let rig = app.world().resource::<CameraRig>();
            [rig.yaw, rig.pitch - CAMERA_START_PITCH]
        };
        let near = |[yaw, pitch]: [f32; 2], [x, y]: [f32; 2]| {
            assert!((yaw - x).abs() < 1e-5 && (pitch - y).abs() < 1e-5);
        };
        near(drag(1.0, false), [-0.05, 0.1]);
        near(drag(2.0, false), [-0.1, 0.2]);
        near(drag(1.0, true), [-0.05, -0.1]);

        let (mut app, _) = following();
        app.world_mut().resource_mut::<CameraRig>().distance = 400.0;
        app.update();
        assert_eq!(app.world().resource::<CameraRig>().distance, 400.0);
        let mut config = app.world_mut().resource_mut::<ClientConfig>();
        config.input.camera_farthest = 150.0;
        app.update();
        assert_eq!(app.world().resource::<CameraRig>().distance, 150.0);
    }

    /// Who gets into a saddle, or out of it, is there from one frame to the next.
    /// The view gets there in a third of a second and looks as far down as before.
    #[test]
    fn the_view_glides_into_the_saddle_and_out_of_it() {
        use crate::plugins::hud::head::MAN;

        let frame = std::time::Duration::from_secs_f32(1.0 / 60.0);
        let (mut app, [player, ride, camera]) = following();
        // Where the middle of the picture meets the line he stands on, and how
        // far down it looks.
        let mut aim = |rides: bool| {
            let world = app.world_mut();
            world.resource_mut::<Time>().advance_by(frame);
            let mut player = world.entity_mut(player);
            if rides {
                player.insert(RiderOf(ride));
            } else {
                player.remove::<RiderOf>();
            }
            app.update();
            let view = app.world().get::<Transform>(camera).unwrap();
            let ahead = view.forward();
            let slope = ahead.y / ahead.xz().length();
            let height = view.translation.y + slope * view.translation.xz().length();
            (height, slope)
        };

        let on_foot = reach::aim(1.0, None, CAMERA_START_DISTANCE);
        let riding = reach::aim(1.0, Some(2.0 * MAN), CAMERA_START_DISTANCE);
        let lift = riding - on_foot;
        let (mut last, level) = aim(false);
        assert!((last - on_foot).abs() < 0.1, "{last}");
        for (rides, there) in [(true, riding), (false, on_foot)] {
            for _ in 0..20 {
                let (now, slope) = aim(rides);
                assert!((now - last).abs() < 0.2 * lift, "from {last} to {now}");
                assert!((slope - level).abs() < 0.001, "{slope} for {level}");
                last = now;
            }
            assert!((last - there).abs() < 0.1 * lift, "{last} for {there}");
        }
    }
}

#[cfg(test)]
mod render_scale_tests {
    use super::*;
    // Named only by the sharpening assertions below; `to_cas` is what the
    // non-test code calls, so a top-level import would be unused.
    use bevy::anti_alias::contrast_adaptive_sharpening::ContrastAdaptiveSharpening;
    use bevy::camera::{ComputedCameraValues, NormalizedRenderTarget, RenderTargetInfo};
    use bevy::picking::pointer::{Location, PointerMap};
    use bevy::window::{PrimaryWindow, WindowRef};

    use crate::plugins::config::graphics::{MsaaSamples, RenderScale, Sharpening};

    /// The shipped example, as everywhere else in the tree: `ClientConfig` has
    /// no `Default`, and the example is the only config whose values are
    /// reviewed.
    pub(super) fn test_config() -> ClientConfig {
        ClientConfig::from_file(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../config.example")
                .to_str()
                .expect("the example path is utf-8"),
        )
        .expect("config.example.yaml matches ClientConfig")
    }

    #[test]
    fn the_scaled_view_lies_before_the_far_plane_of_the_ui_camera() {
        assert!(BLIT_Z > -OrthographicProjection::default_2d().far);
    }

    /// The invariant the whole design rests on: scaling the image *and* the
    /// target's scale factor by the same amount leaves the camera's logical
    /// viewport equal to the window's. That is why `world_to_viewport` and
    /// `viewport_to_world` — the picking ray, nameplates, hit counts, world
    /// anchors — need no per-call-site conversion. If this ever fails, every
    /// screen-space feature in the HUD silently misaligns.
    #[test]
    fn the_logical_viewport_survives_scaling() {
        let window_physical = UVec2::new(3440, 1440);
        for window_scale_factor in [1.0, 1.25, 2.0] {
            let native = window_physical.as_vec2() / window_scale_factor;
            for scale in [2.0, 1.5, 1.0, 0.9, 0.75, 0.5, 0.25] {
                let (size, target_scale_factor) =
                    render_scale_target(window_physical, window_scale_factor, scale);
                let logical = size.as_vec2() / target_scale_factor;
                assert!(
                    (logical - native).abs().max_element() < 1.0,
                    "scale {scale} at dpi {window_scale_factor}: logical {logical:?} \
                     drifted from the window's {native:?}"
                );
            }
        }
    }

    /// The point of the lever: fewer pixels. Pinned because a scale that does
    /// not actually shrink the target would still pass the viewport test above.
    #[test]
    fn scaling_down_actually_reduces_the_pixel_count() {
        let window = UVec2::new(3440, 1440);
        let full = render_scale_target(window, 1.0, 1.0).0.element_product();
        let half = render_scale_target(window, 1.0, 0.5).0.element_product();
        assert_eq!(full, 3440 * 1440);
        // 0.5 linear is 0.25 of the area.
        assert!(
            (half as f32 / full as f32 - 0.25).abs() < 0.01,
            "{half} of {full}"
        );
    }

    /// wgpu rejects a zero-sized texture outright, which would abort the run.
    /// A minimised window legitimately reports 0.
    #[test]
    fn a_degenerate_window_never_produces_a_zero_sized_target() {
        let (size, _) = render_scale_target(UVec2::ZERO, 1.0, 0.5);
        assert_eq!(size, UVec2::ONE);
        let (size, _) = render_scale_target(UVec2::new(1, 1), 1.0, 0.25);
        assert_eq!(size, UVec2::ONE);
    }

    /// 1.0 must be a true no-op: `apply_render_scale` reads `is_native` to
    /// decide whether to retarget anything at all, so the default config path
    /// has to be indistinguishable from having no render scale in the tree.
    #[test]
    fn the_default_scale_retargets_nothing() {
        assert!(RenderScale::default().is_native());
        assert_eq!(RenderScale::default().0, 1.0);
        assert!(RenderScale(1.0).is_native());
        assert!(!RenderScale(0.75).is_native());
    }

    /// Garbage in config must degrade to full resolution, not to a broken
    /// target: 0 and negatives would be a zero-sized image, and NaN propagates
    /// into the texture descriptor.
    #[test]
    fn unusable_scales_fall_back_to_full_resolution() {
        for bad in [0.0, -0.5, f32::NAN, f32::INFINITY] {
            assert_eq!(
                RenderScale(bad).factor(),
                1.0,
                "render_scale {bad} should have fallen back to 1.0"
            );
            assert!(RenderScale(bad).is_native());
        }
        // Outside the range clamps rather than falling back, so "as low as it
        // goes" and "as high as it goes" both still scale.
        assert_eq!(RenderScale(0.1).factor(), RenderScale::MIN);
        assert!(!RenderScale(0.1).is_native());
        assert_eq!(RenderScale(5.0).factor(), RenderScale::MAX);
        assert!(!RenderScale(5.0).is_native());
    }

    /// Supersampling is the other half of the lever (#maximum): above 1.0 the
    /// view renders *larger* than the window and the blit resolves it down.
    /// `is_native` has to say no, or `apply_render_scale` never builds the
    /// offscreen target and the setting does nothing.
    #[test]
    fn supersampling_scales_retarget_and_add_pixels() {
        let window = UVec2::new(1920, 1080);
        let native = render_scale_target(window, 1.0, 1.0).0.element_product();
        for scale in [1.5, RenderScale::MAX] {
            assert!(
                !RenderScale(scale).is_native(),
                "render_scale {scale} must ask for an offscreen target"
            );
            assert_eq!(RenderScale(scale).factor(), scale);
            let bigger = render_scale_target(window, 1.0, scale).0.element_product();
            assert!(
                bigger as f32 / native as f32 > scale,
                "{scale}: {bigger} is not more than {native} pixels"
            );
        }
    }

    /// A supersampled target can outgrow what wgpu guarantees (8192px), and a
    /// texture past the limit is a validation error bevy quits on. The trim
    /// must keep the logical viewport identity, so it lowers the *scale* both
    /// outputs are derived from rather than only the size.
    #[test]
    fn a_supersampled_target_stays_inside_the_texture_limit() {
        // 5K: 5120 * 2.0 would be 10240px.
        let window = UVec2::new(5120, 2880);
        let (size, target_scale_factor) = render_scale_target(window, 2.0, RenderScale::MAX);
        assert!(
            size.max_element() <= MAX_TARGET_DIMENSION,
            "{size:?} is past the {MAX_TARGET_DIMENSION}px limit"
        );
        let logical = size.as_vec2() / target_scale_factor;
        let native = window.as_vec2() / 2.0;
        assert!(
            (logical - native).abs().max_element() < 1.0,
            "the trim broke the logical viewport: {logical:?} vs {native:?}"
        );
        // A window that fits is left exactly where it was.
        let window = UVec2::new(1920, 1080);
        assert_eq!(
            render_scale_target(window, 1.0, RenderScale::MAX).0,
            UVec2::new(3840, 2160)
        );
    }

    /// The projection is how a target-shape change is signalled to
    /// `camera_system`, which otherwise never recomputes `target_info` on a
    /// `RenderTarget` reassignment and leaves the camera sizing its depth
    /// texture from the target it *used* to have. That mismatch is a wgpu
    /// validation error, and bevy quits the application on those, so this is
    /// the difference between the render-scale knob working and taking the
    /// client down on the way back to 1.0.
    #[test]
    fn retarget_notify_marks_the_projection_changed() {
        let mut world = World::new();
        let camera = world.spawn(Projection::default()).id();
        world.clear_trackers();

        let mut projection = world.get_mut::<Projection>(camera).unwrap();
        assert!(
            !projection.is_changed(),
            "clear_trackers should have reset the tick, or this test proves nothing"
        );

        retarget_notify(&mut projection);
        assert!(projection.is_changed());
    }

    /// A scene change (intro -> character select -> world) replaces the 3D
    /// camera after the target already exists. The steady-state path used to
    /// return early, leaving the newcomer on the window underneath a blit still
    /// showing the despawned camera's last frame: a frozen view with the new
    /// scene's characters hidden behind it.
    #[test]
    fn a_camera_spawned_after_scaling_is_taken_too() {
        use bevy::ecs::system::RunSystemOnce;

        let mut config = test_config();
        config.graphics.render_scale = RenderScale(0.5);

        let mut world = World::new();
        world.insert_resource(config);
        world.init_resource::<Assets<Image>>();
        let window = Window::default();
        let window_physical = UVec2::new(window.physical_width(), window.physical_height());
        world.spawn((window, bevy::window::PrimaryWindow));
        let image = world
            .resource_mut::<Assets<Image>>()
            .add(render_scale_image(window_physical / 2, false));
        let blit = world.spawn_empty().id();
        world.insert_resource(RenderScaleState {
            image: image.clone(),
            blit,
            window_physical,
            window_scale_factor: 1.0,
            scale: 0.5,
        });
        let late = world
            .spawn((
                Camera3d::default(),
                RenderTarget::Window(bevy::window::WindowRef::Primary),
                Projection::default(),
            ))
            .id();

        world.run_system_once(apply_render_scale).unwrap();

        match world.get::<RenderTarget>(late).unwrap() {
            RenderTarget::Image(target) => assert_eq!(target.handle, image),
            other => panic!("late camera left on {other:?}"),
        }
        assert!(world.get::<RenderScaled>(late).is_some());
    }

    /// What is under the pointer in the world, picking asks with a ray, which Bevy
    /// makes for the cameras of the window alone. A scaled view has the same one.
    #[test]
    fn the_pointer_reaches_into_a_scaled_view() {
        let window_size = UVec2::new(1600, 900);
        let mut app = App::new();
        app.init_resource::<RayMap>()
            .init_resource::<PointerMap>()
            .add_systems(
                Update,
                (RayMap::repopulate, point_into_the_scaled_view).chain(),
            );
        let world = app.world_mut();
        let window = world.spawn((Window::default(), PrimaryWindow)).id();
        let mut view = |(physical_size, scale_factor), target: RenderTarget| {
            let computed = ComputedCameraValues {
                clip_from_view: Projection::default().get_clip_from_view(),
                target_info: Some(RenderTargetInfo {
                    physical_size,
                    scale_factor,
                }),
                ..default()
            };
            let camera = Camera {
                computed,
                ..default()
            };
            world.spawn((camera, target)).id()
        };
        let native = view((window_size, 1.0), RenderTarget::default());
        let finer = view(
            render_scale_target(window_size, 1.0, 1.5),
            RenderTarget::Image(Handle::<Image>::default().into()),
        );
        world.entity_mut(finer).insert(RenderScaled);
        let target = WindowRef::Primary.normalize(Some(window)).unwrap();
        let place = Location {
            target: NormalizedRenderTarget::Window(target),
            position: Vec2::new(400.0, 300.0),
        };
        world.spawn((PointerId::Mouse, PointerLocation::new(place)));

        app.update();

        let rays = &app.world().resource::<RayMap>().map;
        let ray = |camera| rays.get(&RayId::new(camera, PointerId::Mouse));
        assert!(ray(native).is_some());
        assert_eq!(ray(finer), ray(native));
    }

    /// The ear, the billboards and all that is saved by distance go by the
    /// camera the player looks through. They find it when its view is scaled,
    /// and take no other camera with an image for it.
    #[test]
    fn the_world_camera_is_found_in_a_scaled_view() {
        use bevy::ecs::system::RunSystemOnce;

        let mut config = test_config();
        config.graphics.render_scale = RenderScale(0.75);
        let mut world = World::new();
        world.insert_resource(config);
        world.init_resource::<Assets<Image>>();
        world.spawn((Window::default(), bevy::window::PrimaryWindow));
        world.spawn((
            Camera3d::default(),
            RenderTarget::Image(Handle::<Image>::default().into()),
            GlobalTransform::from_xyz(-10.0, 0.0, 0.0),
        ));
        let eye = Vec3::new(1.0, 2.0, 3.0);
        let view = world
            .spawn((
                Camera3d::default(),
                RenderTarget::Window(bevy::window::WindowRef::Primary),
                GlobalTransform::from_translation(eye),
            ))
            .id();
        let found =
            |cameras: WorldCameras| main_world_camera(&cameras).map(GlobalTransform::translation);

        assert_eq!(world.run_system_once(found).unwrap(), Some(eye));

        world.run_system_once(apply_render_scale).unwrap();

        let target = world.get::<RenderTarget>(view).unwrap();
        assert!(matches!(target, RenderTarget::Image(_)), "{target:?}");
        assert_eq!(world.run_system_once(found).unwrap(), Some(eye));
    }

    /// Bloom requires `Hdr`, and an 8-bit target would clip exactly the
    /// emissive and `+N` shine values bloom exists to catch. The offscreen
    /// format is the third axis of the coupling `attach_bloom` documents.
    #[test]
    fn the_offscreen_format_follows_the_bloom_setting() {
        let ldr = render_scale_image(UVec2::new(64, 64), false);
        assert_eq!(ldr.texture_descriptor.format, TextureFormat::Rgba8UnormSrgb);
        let hdr = render_scale_image(UVec2::new(64, 64), true);
        assert_eq!(hdr.texture_descriptor.format, TextureFormat::Rgba16Float);

        for image in [&ldr, &hdr] {
            let usage = image.texture_descriptor.usage;
            assert!(usage.contains(TextureUsages::RENDER_ATTACHMENT));
            // The blit sprite samples it.
            assert!(usage.contains(TextureUsages::TEXTURE_BINDING));
        }
    }

    /// Another scale is another image, for the blit and for every camera on it, also
    /// for one that came in the same frame. The blit would show the old texture for
    /// good if the image were resized in place. An offscreen rig keeps its own.
    #[test]
    fn another_scale_is_another_image_for_the_cameras_and_the_blit() {
        use bevy::ecs::system::RunSystemOnce;

        fn shown(world: &World, camera: Entity) -> ImageRenderTarget {
            match world.get::<RenderTarget>(camera) {
                Some(RenderTarget::Image(target)) => target.clone(),
                other => panic!("{other:?}"),
            }
        }
        let at = |scale| {
            let mut config = test_config();
            config.graphics.render_scale = RenderScale(scale);
            config
        };
        let camera = |target: RenderTarget| (Camera3d::default(), target, Projection::default());
        let mut world = World::new();
        world.init_resource::<Assets<Image>>();
        world.spawn((Window::default(), PrimaryWindow));
        let rig = RenderTarget::Image(Handle::<Image>::default().into());
        let rig = world.spawn(camera(rig)).id();
        let view = world.spawn(camera(RenderTarget::default())).id();
        world.insert_resource(at(0.5));
        world.run_system_once(apply_render_scale).unwrap();
        let before = shown(&world, view);

        let late = world.spawn(camera(RenderTarget::default())).id();
        world.insert_resource(at(0.75));
        world.run_system_once(apply_render_scale).unwrap();

        let now = shown(&world, view);
        assert_ne!(now.handle, before.handle);
        assert_eq!(shown(&world, late), now);
        let blit = world.resource::<RenderScaleState>().blit;
        assert_eq!(world.get::<Sprite>(blit).unwrap().image, now.handle);
        let image = world.resource::<Assets<Image>>().get(&now.handle).unwrap();
        let window = Window::default();
        let window = UVec2::new(window.physical_width(), window.physical_height());
        assert_eq!(image.size(), render_scale_target(window, 1.0, 0.75).0);
        assert_eq!(shown(&world, rig).scale_factor, 1.0);
    }

    /// The pass belongs to the camera that renders the world, and to no other:
    /// on the UI `Camera2d` the world's sharpness would hang on the
    /// shared-main-texture coupling (and the loading backdrop and debug
    /// sprites would be sharpened with it), and on the offscreen portrait /
    /// paper-doll rigs it would cost a fullscreen pass per rig for an image
    /// nobody blurs. `enabled` and a non-zero strength are both asserted
    /// because bevy's extract drops the component at strength 0
    /// (`contrast_adaptive_sharpening/mod.rs:87-90`), i.e. a zero would be a
    /// pass that silently does nothing.
    #[test]
    fn only_the_3d_window_camera_gets_the_sharpening_pass() {
        use bevy::ecs::system::RunSystemOnce;

        let mut world = World::new();
        world.insert_resource(test_config());
        let world_camera = world
            .spawn((
                Camera3d::default(),
                RenderTarget::Window(bevy::window::WindowRef::Primary),
            ))
            .id();
        let ui_camera = world
            .spawn((
                Camera2d,
                RenderTarget::Window(bevy::window::WindowRef::Primary),
            ))
            .id();
        let portrait = world
            .spawn((
                Camera3d::default(),
                RenderTarget::Image(ImageRenderTarget {
                    handle: Handle::default(),
                    scale_factor: 1.0,
                }),
            ))
            .id();

        world.run_system_once(apply_window_camera_msaa).unwrap();

        let cas = world
            .get::<ContrastAdaptiveSharpening>(world_camera)
            .expect("the 3D main view carries the sharpening pass");
        assert!(cas.enabled);
        assert!(cas.sharpening_strength > 0.0);
        assert!(
            world.get::<ContrastAdaptiveSharpening>(ui_camera).is_none(),
            "the compositing camera is not where this pass is decided"
        );
        assert!(
            world.get::<ContrastAdaptiveSharpening>(portrait).is_none(),
            "an offscreen rig is not a main view"
        );
    }

    /// `msaa`, `edge_smoothing` and `sharpening` follow an edit on cameras that already
    /// exist: the main view, and a view `apply_render_scale` took off the
    /// window, which has to agree again once it goes back. FXAA is switched,
    /// not removed, so it can come back on. An offscreen rig stays untouched.
    #[test]
    fn an_edit_reaches_the_cameras_that_already_exist() {
        let mut app = App::new();
        app.insert_resource(test_config())
            .add_systems(Update, apply_window_camera_msaa);
        let offscreen = RenderTarget::Image(ImageRenderTarget {
            handle: Handle::default(),
            scale_factor: 1.0,
        });
        let main = app
            .world_mut()
            .spawn((
                Camera3d::default(),
                RenderTarget::Window(bevy::window::WindowRef::Primary),
                Fxaa::default(),
            ))
            .id();
        let scaled = app
            .world_mut()
            .spawn((
                Camera3d::default(),
                offscreen.clone(),
                RenderScaled,
                Fxaa::default(),
            ))
            .id();
        let portrait = app.world_mut().spawn((Camera3d::default(), offscreen)).id();
        app.update();

        {
            let mut config = app.world_mut().resource_mut::<ClientConfig>();
            // 2: no preset uses it, so `preset: auto` cannot have set it already.
            config.graphics.msaa = MsaaSamples(2);
            config.graphics.edge_smoothing = EdgeSmoothing::Off;
            config.graphics.sharpening = Sharpening(0.0);
        }
        app.update();

        let world = app.world();
        for camera in [main, scaled] {
            assert_eq!(world.get::<Msaa>(camera), Some(&Msaa::Sample2));
            assert!(!world.get::<Fxaa>(camera).unwrap().enabled);
            let cas = world.get::<ContrastAdaptiveSharpening>(camera).unwrap();
            assert!(!cas.enabled);
        }
        assert!(world.get::<ContrastAdaptiveSharpening>(portrait).is_none());

        // (value, FXAA runs, SMAA runs), each reached from the one before
        for (smoothing, fxaa, smaa) in [
            (EdgeSmoothing::Fxaa, true, false),
            (EdgeSmoothing::Smaa, false, true),
            (EdgeSmoothing::Off, false, false),
            (EdgeSmoothing::Smaa, false, true),
            (EdgeSmoothing::Fxaa, true, false),
        ] {
            let mut config = app.world_mut().resource_mut::<ClientConfig>();
            config.graphics.edge_smoothing = smoothing;
            app.update();
            let world = app.world();
            for camera in [main, scaled] {
                let passes = (
                    world.get::<Fxaa>(camera).unwrap().enabled,
                    world.get::<Smaa>(camera).is_some(),
                );
                assert_eq!(passes, (fxaa, smaa), "{smoothing:?}");
            }
            assert!(world.get::<Smaa>(portrait).is_none());
        }
    }

    /// `graphics.picture` reaches the world cameras that already exist, and only those: neutral
    /// hangs nothing on them, a change does, and back at neutral it is gone.
    #[test]
    fn the_picture_controls_come_and_go_with_the_setting() {
        let mut app = App::new();
        app.insert_resource(test_config())
            .add_systems(Update, apply_window_camera_msaa);
        let window = || RenderTarget::Window(bevy::window::WindowRef::Primary);
        let offscreen = RenderTarget::Image(ImageRenderTarget {
            handle: Handle::default(),
            scale_factor: 1.0,
        });
        let world = app.world_mut();
        let main = world.spawn((Camera3d::default(), window())).id();
        let ui = world.spawn((Camera2d, window())).id();
        let portrait = world.spawn((Camera3d::default(), offscreen)).id();
        app.update();
        let has = |app: &App, camera| app.world().get::<PictureControls>(camera).is_some();
        assert!(!has(&app, main), "neutral");

        let contrast = |app: &mut App, value| {
            let mut config = app.world_mut().resource_mut::<ClientConfig>();
            config.graphics.picture.contrast = value;
            app.update();
        };
        contrast(&mut app, 1.3);
        assert!(has(&app, main));
        assert!(!has(&app, ui) && !has(&app, portrait));
        contrast(&mut app, 1.0);
        assert!(!has(&app, main), "neutral again");
    }
}
