//! The photo mode: the player's own camera flies freely around the character for a good picture.
//! Ours, the original has none.
//!
//! Idea: it takes the way of the scenes of the quests. [`Away`] hides the HUD and [`CameraTold`]
//! says where the camera is, so the rig of the camera stays as it was and the view comes back to
//! it. A node over the whole screen has the focus as a modal window does: no key and no click
//! reaches anything else. Nothing of it goes to the server.

use std::ops::RangeInclusive;

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{MouseMotion, MouseScrollPixelsPerLine, MouseWheel};
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::math::{Affine3A, FloatOrd};
use bevy::picking::mesh_picking::ray_cast::ray_aabb_intersection_3d;
use bevy::post_process::dof::DepthOfField;
use bevy::prelude::*;
use bevy::shape::Aabb3d;
use bevy::ui::UiTargetCamera;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use sro_ui::fade::FadeOut;
use sro_ui::focus::{EnterConsumed, EscConsumed, FocusKeys, FocusSystems};
use sro_ui::scroll_bar::notches;

use crate::assets::FontAssets;
use crate::core::chat::{Case, ChatAppExt, ChatCommand, ChatCommandUsed};
use crate::core::hands::HandsAppExt;
use crate::core::keys::{FixedKey, FixedKeys, TakenKeys};
use crate::plugins::camera::arrival::Arrived;
use crate::plugins::camera::obstacle::Obstacles;
use crate::plugins::camera::told::CameraTold;
use crate::plugins::camera::{CameraRig, PlayerCamera, CAMERA_ORBIT_SENSITIVITY};
use crate::plugins::combat::DamagePopup;
use crate::plugins::config::graphics::RenderMode;
use crate::plugins::config::ClientConfig;
use crate::plugins::cos::RiderOf;
use crate::plugins::cursor::interactions::entity_select::HitProxyVolume;
use crate::plugins::hud::death::PlayerDeath;
use crate::plugins::hud::hide_all::{Away, Stays};
use crate::plugins::hud::layer;
use crate::plugins::nav::NavMeshRaycast;
use crate::plugins::player::Player;
use crate::scenes::SceneState;

const PHOTO_COMMAND: ChatCommand = ChatCommand {
    words: &["/photo"],
    case: Case::Any,
};

/// How far from the character the camera flies, unless it was further away to begin with: the
/// mode shows nothing that one could not see without it.
const REACH: f32 = 300.0;
/// How far above the ground it stays: what is nearer than 1 is not drawn.
const CLEARANCE: f32 = 3.0;
/// Units a second, and how many times that with Shift.
const SPEED: f32 = 60.0;
const FASTER: f32 = 4.0;
/// Up to straight up and down, where `look_at` no longer knows where up is.
const STEEPEST: f32 = 1.5;
/// Degrees, and how many a notch of the wheel is.
const FIELD_OF_VIEW: RangeInclusive<f32> = 15.0..=90.0;
const NOTCH: f32 = 5.0;
/// The seconds of the way back, and of the line with the keys.
const GLIDE: f32 = 0.4;
const HINT_STAYS: f32 = 4.0;
const HINT_FADES: f32 = 0.5;

const HINT: &str = "Mouse: turn    W A S D: fly    E / Q: up / down    Shift: faster    \
                    Wheel: field of view    Print Screen: picture    Esc: back";

/// What the hint says besides where the lens can focus.
const FOCUS_HINT: &str = "    F: focus on the middle";

/// The lens, in units of the world, of which a character is about 20 high. A large sensor with
/// the aperture open: with the usual field of view a far background is clearly soft behind a
/// character 40 units away.
const SENSOR: f32 = 0.5;
const APERTURE: f32 = 1.0;
/// The sky is no further away than this for the lens.
const FARTHEST: f32 = 10_000.0;
/// How far away something can be to focus on.
const FOCUS_REACH: f32 = 2_000.0;
/// The box of the own character, which has no volume to click.
const OWN_SIZE: Vec3 = Vec3::new(8.0, 20.0, 8.0);

#[derive(Default)]
pub struct PhotoPlugin;

impl Plugin for PhotoPlugin {
    fn build(&self, app: &mut App) {
        app.add_chat_command(PHOTO_COMMAND)
            .hold_hands_while(resource_exists::<Photo>)
            .add_observer(put_back)
            .add_observer(|_: On<Arrived>, mut commands: Commands| commands.trigger(Over))
            .add_systems(
                Update,
                (
                    // Each asks for itself: the mode may end in the first.
                    (fly, focus, keep_the_input)
                        .distributive_run_if(resource_exists::<Photo>)
                        .chain()
                        .before(FocusSystems::Confirm)
                        .before(FocusSystems::Close),
                    // Last, so that the key that starts the mode does not end it at once.
                    begin.run_if(not(resource_exists::<Photo>)),
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(OnExit(SceneState::GameWorld), |mut commands: Commands| {
                commands.trigger(Over)
            });
    }
}

/// From where the camera looks, and how.
#[derive(Clone, Copy)]
struct View {
    /// From the feet of the character.
    eye: Vec3,
    /// Its yaw and pitch. What it looks at is one unit away.
    rig: CameraRig,
    /// In radians.
    fov: f32,
}

impl View {
    fn of(camera: &Transform, feet: Vec3, fov: f32) -> Self {
        let outward = camera.back();
        Self {
            eye: camera.translation - feet,
            rig: CameraRig {
                distance: 1.0,
                yaw: outward.x.atan2(outward.z),
                pitch: outward.y.clamp(-1.0, 1.0).asin(),
            },
            fov,
        }
    }

    fn toward(&self, to: &Self, part: f32) -> Self {
        Self {
            eye: self.eye.lerp(to.eye, part),
            rig: self.rig.toward(&to.rig, part),
            fov: self.fov.lerp(to.fov, part),
        }
    }

    /// `turn` is in radians, as the mouse orbits the character.
    fn turn(&mut self, turn: Vec2) {
        self.rig.yaw -= turn.x;
        self.rig.pitch = (self.rig.pitch + turn.y).clamp(-STEEPEST, STEEPEST);
    }

    fn zoom(&mut self, notches: f32) {
        let degrees = self.fov.to_degrees() - notches * NOTCH;
        let degrees = degrees.clamp(*FIELD_OF_VIEW.start(), *FIELD_OF_VIEW.end());
        self.fov = degrees.to_radians();
    }

    /// Where the camera is `way` further: to the right, up and ahead.
    fn moved(&self, way: Vec3) -> Vec3 {
        let ahead = -self.rig.outward();
        let right = ahead.cross(Vec3::Y).normalize_or_zero();
        self.eye + right * way.x + Vec3::Y * way.y + ahead * way.z
    }
}

/// The mode is on.
#[derive(Resource)]
struct Photo {
    now: View,
    /// From where it set out and where it goes back to.
    home: View,
    seconds: f32,
    /// What is sharp, from the feet of the character. Everything is without it.
    sharp: Option<Vec3>,
    /// For how many seconds it has been on the way back.
    leaving: Option<f32>,
}

/// The mode ends now, without a way back.
#[derive(Event)]
struct Over;

/// The node over the whole screen.
#[derive(Component)]
struct Cover;

/// The line with the keys.
#[derive(Component)]
struct Hint;

/// Where the player's character stands. Who rides goes up and down with the gait, the ride does
/// not.
#[derive(SystemParam)]
struct Feet<'w, 's> {
    players: Query<'w, 's, (Entity, &'static Transform, Option<&'static RiderOf>), With<Player>>,
    rides: Query<'w, 's, &'static Transform>,
}

impl Feet<'_, '_> {
    fn find(&self) -> Option<(Entity, Vec3)> {
        let (player, at, rider) = self.players.single().ok()?;
        let ride = rider.and_then(|rider| self.rides.get(rider.0).ok());
        Some((player, ride.unwrap_or(at).translation))
    }
}

fn begin(
    keys: FixedKeys,
    mut used: MessageReader<ChatCommandUsed>,
    feet: Feet,
    cameras: Query<(&Transform, &Projection), With<PlayerCamera>>,
    ui_cameras: Query<Entity, With<Camera2d>>,
    death: Res<PlayerDeath>,
    (fonts, config): (Res<FontAssets>, Res<ClientConfig>),
    mut away: ResMut<Away>,
    mut commands: Commands,
) {
    let typed = used.read().filter(|used| PHOTO_COMMAND.owns(used)).count() > 0;
    let pressed = keys.pressed(FixedKey::HideHud).is_some() && keys.held(FixedKey::Shift);
    if !(typed || pressed) || away.scene || death.dead {
        return;
    }
    let (Some((_, feet)), Ok((camera, Projection::Perspective(lens)))) =
        (feet.find(), cameras.single())
    else {
        return;
    };
    let home = View::of(camera, feet, lens.fov);
    commands.insert_resource(Photo {
        now: home,
        home,
        seconds: 0.0,
        sharp: None,
        leaving: None,
    });
    away.photo = true;

    let all_over = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::FlexEnd,
        padding: UiRect::bottom(px(24)),
        ..default()
    };
    let takes_the_input = (TabGroup::modal(), TabIndex(0));
    let mut cover = commands.spawn((
        Name::from("Photo mode"),
        Cover,
        Stays,
        layer::SPLAT,
        takes_the_input,
        all_over,
    ));
    if let Some(camera) = ui_cameras.iter().next() {
        cover.insert(UiTargetCamera(camera));
    }
    let mut hint = HINT.to_owned();
    if can_focus(&config) {
        hint.push_str(FOCUS_HINT);
    }
    cover.with_child((
        Hint,
        Stays,
        Text::new(hint),
        TextFont {
            font: fonts.nine.clone().into(),
            font_size: FontSize::Px(14.0),
            ..default()
        },
        TextColor(Color::WHITE),
        TextShadow {
            offset: Vec2::ONE,
            color: Color::BLACK,
        },
    ));
}

/// The mouse of this frame.
#[derive(SystemParam)]
struct Mouse<'w, 's> {
    motion: MessageReader<'w, 's, MouseMotion>,
    wheel: MessageReader<'w, 's, MouseWheel>,
    pixels_per_line: Res<'w, MouseScrollPixelsPerLine>,
    config: Res<'w, ClientConfig>,
}

impl Mouse<'_, '_> {
    fn turn(&mut self) -> Vec2 {
        let input = &self.config.input;
        let way: Vec2 = self.motion.read().map(|motion| motion.delta).sum();
        let way = way * CAMERA_ORBIT_SENSITIVITY * input.camera_sensitivity;
        if input.camera_invert_y {
            return Vec2::new(way.x, -way.y);
        }
        way
    }

    fn notches(&mut self) -> f32 {
        let per_line = *self.pixels_per_line;
        let turns = self.wheel.read();
        turns.map(|turn| notches(turn.unit, turn.y, per_line)).sum()
    }
}

/// What ends the mode without the player.
#[derive(SystemParam)]
struct Interruptions<'w, 's> {
    hits: MessageReader<'w, 's, DamagePopup>,
    death: Res<'w, PlayerDeath>,
}

impl Interruptions<'_, '_> {
    fn come(&mut self, player: Entity) -> bool {
        self.hits.read().filter(|hit| hit.anchor == player).count() > 0 || self.death.dead
    }
}

fn fly(
    time: Res<Time>,
    mut mouse: Mouse,
    keys: TakenKeys,
    (esc, mut escape): (FocusKeys, ResMut<EscConsumed>),
    mut interruptions: Interruptions,
    away: Res<Away>,
    feet: Feet,
    ground: NavMeshRaycast,
    mut cameras: Query<&mut Projection, With<PlayerCamera>>,
    mut photo: ResMut<Photo>,
    mut commands: Commands,
) {
    let Some((player, feet)) = feet.find().filter(|_| !away.scene) else {
        commands.trigger(Over);
        return;
    };
    let secs = time.delta_secs();
    photo.seconds += secs;
    let key = keys.pressed(FixedKey::HideHud) && keys.held(FixedKey::Shift);
    // All of them are asked, so that the press and the hits are used up.
    let ends = [esc.esc() && escape.claim(), key, interruptions.come(player)];
    if photo.leaving.is_none() && ends.contains(&true) {
        photo.leaving = Some(0.0);
    }
    let (turn, notches) = (mouse.turn(), mouse.notches());

    let Photo { now, home, .. } = *photo;
    let view = if let Some(since) = &mut photo.leaving {
        *since += secs;
        if *since >= GLIDE {
            commands.trigger(Over);
            return;
        }
        now.toward(
            &home,
            EaseFunction::SmoothStep.sample_clamped(*since / GLIDE),
        )
    } else {
        let mut view = now;
        view.zoom(notches);
        // As far on the screen with every field of view.
        view.turn(turn * (view.fov / home.fov));
        let way = Vec3::new(
            keys.axis(
                [KeyCode::KeyA, KeyCode::ArrowLeft],
                [KeyCode::KeyD, KeyCode::ArrowRight],
            ),
            keys.axis([KeyCode::KeyQ; 2], [KeyCode::KeyE; 2]),
            keys.axis(
                [KeyCode::KeyS, KeyCode::ArrowDown],
                [KeyCode::KeyW, KeyCode::ArrowUp],
            ),
        );
        let faster = if keys.held(FixedKey::Shift) {
            FASTER
        } else {
            1.0
        };
        let eye = view.moved(way.normalize_or_zero() * SPEED * faster * secs);
        // Where there is no terrain, as in a dungeon, the character stands on the floor.
        let floor = ground.surface_height((feet + eye).xz());
        let floor = floor.map_or(0.0, |height| height - feet.y);
        view.eye = within(eye, floor, home.eye.length().max(REACH)).unwrap_or(now.eye);
        photo.now = view;
        view
    };

    commands.insert_resource(CameraTold {
        at: feet + view.eye - view.rig.outward(),
        from: view.rig,
    });
    set_fov(&mut cameras, view.fov);
}

/// `eye` above the `floor` and not further away than `reach`, if there is such a place.
fn within(eye: Vec3, floor: f32, reach: f32) -> Option<Vec3> {
    let mut eye = eye.clamp_length_max(reach);
    eye.y = eye.y.max(floor + CLEARANCE);
    // The ground may lift it out of reach.
    (eye.length() <= reach + 0.01).then_some(eye)
}

fn set_fov(cameras: &mut Query<&mut Projection, With<PlayerCamera>>, fov: f32) {
    for mut projection in cameras {
        if matches!(&*projection, Projection::Perspective(lens) if lens.fov != fov) {
            if let Projection::Perspective(lens) = &mut *projection {
                lens.fov = fov;
            }
        }
    }
}

/// Not in the look of the original.
fn can_focus(config: &ClientConfig) -> bool {
    config.graphics.render_mode != RenderMode::Vanilla
}

/// What the middle of the picture can show.
#[derive(SystemParam)]
struct Sights<'w, 's> {
    map: Obstacles<'w, 's>,
    figures: Query<'w, 's, &'static GlobalTransform, With<HitProxyVolume>>,
}

impl Sights<'_, '_> {
    /// How far away is what `ray` meets first. Of a figure it is the middle, so that all of it
    /// is sharp.
    fn distance(&self, ray: Ray3d, feet: Vec3) -> Option<f32> {
        let middle = feet + Vec3::Y * OWN_SIZE.y / 2.0;
        let own = Affine3A::from_scale_rotation_translation(OWN_SIZE, Quat::IDENTITY, middle);
        let others = self.figures.iter().map(|figure| figure.affine());
        let figures = others
            .chain([own])
            .filter_map(|figure| through(ray, figure));
        let map = self.map.nearest(ray, FOCUS_REACH).map(|hit| (hit, hit));
        let nearest = figures.chain(map).min_by_key(|(hit, _)| FloatOrd(*hit));
        nearest.map(|(_, middle)| middle)
    }
}

/// Where along `ray` the box of a figure begins, and where its middle is. `figure` makes it from
/// a box one unit wide.
fn through(ray: Ray3d, figure: Affine3A) -> Option<(f32, f32)> {
    let unit = Aabb3d::new(Vec3::ZERO, Vec3::splat(0.5));
    let hit = ray_aabb_intersection_3d(ray, &unit, &figure)?;
    let middle = (Vec3::from(figure.translation) - ray.origin).dot(*ray.direction);
    Some((hit, middle))
}

/// F makes sharp what is in the middle, and it stays so while the camera flies on. Where there is
/// nothing, as in the sky, everything is sharp again.
fn focus(
    keys: TakenKeys,
    config: Res<ClientConfig>,
    feet: Feet,
    sights: Sights,
    cameras: Query<(Entity, Has<DepthOfField>), With<PlayerCamera>>,
    mut photo: ResMut<Photo>,
    mut commands: Commands,
) {
    let (Some((_, feet)), Ok((camera, has_lens))) = (feet.find(), cameras.single()) else {
        return;
    };
    let eye = photo.now.eye;
    let Ok(ahead) = Dir3::new(-photo.now.rig.outward()) else {
        return;
    };
    if keys.went_down(KeyCode::KeyF) && can_focus(&config) {
        let distance = sights.distance(Ray3d::new(feet + eye, ahead), feet);
        photo.sharp = distance.map(|distance| eye + ahead * distance);
    }
    match photo.sharp.filter(|_| photo.leaving.is_none()) {
        Some(sharp) => {
            commands.entity(camera).insert(DepthOfField {
                focal_distance: (sharp - eye).dot(*ahead).max(1.0),
                sensor_height: SENSOR,
                aperture_f_stops: APERTURE,
                max_depth: FARTHEST,
                ..default()
            });
        }
        None if has_lens => {
            commands.entity(camera).remove::<DepthOfField>();
        }
        None => {}
    }
}

/// The keyboard and the mouse belong to the mode, and the line with the keys goes after a while
/// or for a picture.
fn keep_the_input(
    photo: Res<Photo>,
    keys: TakenKeys,
    covers: Query<Entity, With<Cover>>,
    hints: Query<(Entity, Has<FadeOut>), With<Hint>>,
    mut focus: ResMut<InputFocus>,
    mut enter: ResMut<EnterConsumed>,
    mut windows: Query<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut commands: Commands,
) {
    for cover in &covers {
        if focus.get() != Some(cover) {
            focus.set(cover, FocusCause::Navigated);
        }
    }
    // No dialog that nobody sees is confirmed.
    enter.claim();
    for (window, mut cursor) in &mut windows {
        hold_cursor(&mut cursor, window.focused);
    }
    for (hint, fades) in &hints {
        if keys.released(KeyCode::PrintScreen) {
            commands.entity(hint).despawn();
        } else if photo.seconds >= HINT_STAYS && !fades {
            commands.entity(hint).insert(FadeOut { secs: HINT_FADES });
        }
    }
}

fn hold_cursor(cursor: &mut Mut<CursorOptions>, held: bool) {
    if cursor.visible == held {
        cursor.visible = !held;
        cursor.grab_mode = if held {
            CursorGrabMode::Locked
        } else {
            CursorGrabMode::None
        };
    }
}

fn put_back(
    _: On<Over>,
    photo: Option<Res<Photo>>,
    covers: Query<Entity, With<Cover>>,
    lenses: Query<Entity, (With<PlayerCamera>, With<DepthOfField>)>,
    mut cameras: Query<&mut Projection, With<PlayerCamera>>,
    mut windows: Query<&mut CursorOptions, With<PrimaryWindow>>,
    mut focus: ResMut<InputFocus>,
    mut away: ResMut<Away>,
    mut commands: Commands,
) {
    let Some(photo) = photo else {
        return;
    };
    set_fov(&mut cameras, photo.home.fov);
    for camera in &lenses {
        commands.entity(camera).remove::<DepthOfField>();
    }
    for mut cursor in &mut windows {
        hold_cursor(&mut cursor, false);
    }
    for cover in &covers {
        if focus.get() == Some(cover) {
            focus.clear();
        }
        commands.entity(cover).despawn();
    }
    away.photo = false;
    commands.remove_resource::<Photo>();
    commands.remove_resource::<CameraTold>();
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::input::ButtonState;
    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::core::hands::Hands;
    use crate::plugins::hud::window_smoke::{hud_app, key};

    const FOV: f32 = 1.0;

    /// In the world with a camera behind the character, a tenth of a second a frame.
    fn app() -> App {
        let mut app = hud_app();
        let step = Duration::from_millis(100);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(step));
        app.world_mut().spawn((Player, Transform::default()));
        let lens = PerspectiveProjection {
            fov: FOV,
            ..default()
        };
        app.world_mut().spawn((
            PlayerCamera,
            Transform::from_xyz(0.0, 20.0, 40.0).looking_at(Vec3::Y * 14.0, Vec3::Y),
            Projection::Perspective(lens),
        ));
        app.update();
        app
    }

    fn toggle(app: &mut App) {
        key(app, KeyCode::ShiftLeft, ButtonState::Pressed);
        key(app, KeyCode::F12, ButtonState::Pressed);
        key(app, KeyCode::F12, ButtonState::Released);
        key(app, KeyCode::ShiftLeft, ButtonState::Released);
    }

    fn is_on(app: &App) -> bool {
        app.world().contains_resource::<Photo>()
    }

    fn eye(app: &App) -> Vec3 {
        app.world().resource::<Photo>().now.eye
    }

    fn fov(app: &mut App) -> f32 {
        let world = app.world_mut();
        let mut lenses = world.query_filtered::<&Projection, With<PlayerCamera>>();
        match lenses.single(world) {
            Ok(Projection::Perspective(lens)) => lens.fov,
            _ => panic!("the camera has a lens"),
        }
    }

    #[test]
    fn the_camera_flies_and_everything_is_put_back() {
        let mut app = app();
        toggle(&mut app);
        assert!(is_on(&app));
        assert!(app.world().contains_resource::<CameraTold>());
        assert!(!app.world().resource::<Hands>().are_free());
        assert!(app.world().resource::<Away>().photo);
        let before = eye(&app);
        key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
        key(&mut app, KeyCode::KeyW, ButtonState::Released);
        assert!(eye(&app).z < before.z, "ahead is toward the character");
        app.world_mut().resource_mut::<Photo>().now.zoom(3.0);
        app.update();
        assert!(fov(&mut app) < FOV);

        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        assert!(is_on(&app), "it glides back");
        for _ in 0..5 {
            app.update();
        }
        assert!(!is_on(&app));
        assert!(!app.world().contains_resource::<CameraTold>());
        assert!(!app.world().resource::<Away>().photo);
        assert!(app.world().resource::<InputFocus>().get().is_none());
        assert_eq!(fov(&mut app), FOV);
        app.update();
        assert!(app.world().resource::<Hands>().are_free());
    }

    #[test]
    fn the_command_starts_it_and_a_teleport_ends_it_at_once() {
        let mut app = app();
        app.world_mut().write_message(ChatCommandUsed {
            word: PHOTO_COMMAND.words[0],
            args: Vec::new(),
        });
        app.update();
        assert!(is_on(&app));
        app.world_mut().trigger(Arrived {
            region: 0,
            at: Vec3::ZERO,
        });
        app.update();
        assert!(!is_on(&app));
    }

    #[test]
    fn death_ends_it_and_the_dead_take_no_pictures() {
        let mut app = app();
        toggle(&mut app);
        app.world_mut().resource_mut::<PlayerDeath>().set_dead();
        for _ in 0..6 {
            app.update();
        }
        assert!(!is_on(&app));
        toggle(&mut app);
        assert!(!is_on(&app));
    }

    /// How far away the lens is focused after F, with the character in the middle.
    fn focused(app: &mut App, mode: RenderMode) -> Option<f32> {
        app.world_mut()
            .resource_mut::<ClientConfig>()
            .graphics
            .render_mode = mode;
        toggle(app);
        key(app, KeyCode::KeyF, ButtonState::Pressed);
        key(app, KeyCode::KeyF, ButtonState::Released);
        let world = app.world_mut();
        let mut lenses = world.query::<&DepthOfField>();
        lenses.single(world).ok().map(|lens| lens.focal_distance)
    }

    #[test]
    fn f_focuses_on_the_middle_until_the_mode_ends() {
        let mut app = app();
        let distance = focused(&mut app, RenderMode::Hybrid).expect("the lens is focused");
        assert!((39.0..43.0).contains(&distance), "{distance}");
        app.world_mut().trigger(Over);
        app.update();
        let world = app.world_mut();
        assert!(world.query::<&DepthOfField>().single(world).is_err());
    }

    #[test]
    fn the_look_of_the_original_has_no_lens() {
        assert_eq!(focused(&mut app(), RenderMode::Vanilla), None);
    }

    #[test]
    fn it_stays_in_reach_and_above_the_ground() {
        let far = within(Vec3::X * 500.0, -50.0, REACH).expect("there is a place");
        assert!((far.length() - REACH).abs() < 0.01);
        let low = within(Vec3::new(10.0, -20.0, 0.0), 5.0, REACH);
        assert_eq!(low, Some(Vec3::new(10.0, 5.0 + CLEARANCE, 0.0)));
        assert_eq!(within(Vec3::X * REACH, 200.0, REACH), None);
    }

    #[test]
    fn a_view_looks_where_the_camera_did() {
        let camera = Transform::from_xyz(30.0, 25.0, -40.0).looking_at(Vec3::Y * 14.0, Vec3::Y);
        let mut view = View::of(&camera, Vec3::ZERO, FOV);
        assert!(view.rig.outward().abs_diff_eq(*camera.back(), 1e-5));
        view.zoom(100.0);
        assert!((view.fov.to_degrees() - FIELD_OF_VIEW.start()).abs() < 1e-3);
        view.turn(Vec2::Y * 9.0);
        assert_eq!(view.rig.pitch, STEEPEST);
    }
}
