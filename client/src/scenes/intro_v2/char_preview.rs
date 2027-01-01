//! The character of the creation in front of the world. The camera of the world
//! goes its own way, so the character has one that sees nothing else, and its
//! picture lies over the world and under every window.
//!
//! The picture is not a second view of the window: the two would share one
//! texture, and the world in it would be tone-mapped twice.
//!
//! All places here are those of the original, on a stage of its own
//! [F OpenVSRO, e404152d5]. [`stage`] sets it into the world.

use std::f32::consts::FRAC_PI_4;

use bevy::camera::visibility::RenderLayers;
use bevy::camera::RenderTarget;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendState, RenderPipelineDescriptor, TextureFormat,
};
use bevy::shader::ShaderRef;
use bevy::ui::UiTargetCamera;
use bevy::window::PrimaryWindow;

use crate::assets::char_select_scene::{CameraShot, FlightKey};
use crate::plugins::camera::{main_view_render_settings, retarget_notify, CameraLayers};
use crate::plugins::config::ClientConfig;
use crate::plugins::environment::reflections::sky_reflection_env_light;
use crate::plugins::hud::layer;
use crate::plugins::player::body_shape::BodyShape;
use crate::plugins::shadow_circle;
use crate::plugins::world_origin::WorldOrigin;

use super::camera_flight::set_off;
use super::character_create::{
    creation_place, CharCreatePreview, CharCreateSelection, Gender, Race,
};
use super::chrome::{LOWER_BAR, UPPER_BAR_END};
use super::scene_data::ActiveCharSelectSceneV2;

/// Where the character stands.
const FEET: Vec3 = Vec3::new(3.0, 0.5, 0.0);
/// The BCRadius of the player characters of China in `characterdata`, for the shadow.
const RADIUS: u32 = 4;
/// What the camera looks at, and from how far, with all of the character in the
/// picture and close to its face. The face is that much higher on a taller one.
const REST: (Vec3, f32) = (Vec3::new(0.5, 9.8, 0.0), 28.5);
const MAN_FACE: Vec3 = Vec3::new(2.0, 15.0, 0.0);
const WOMAN_FACE: Vec3 = Vec3::new(2.0, 14.0, 0.0);
const FACE_DISTANCE: f32 = 11.0;
const PITCH: f32 = 0.2;
const FOV: f32 = FRAC_PI_4;
/// How high the highest head of hair reaches, on the men of China: measured in the
/// hair meshes of the user's `Data.pk2`.
const TALLEST: f32 = 19.3;
/// Ours: what [`whole_figure`] leaves free at each bar, as a share of the screen's
/// height.
const AIR: f32 = 0.025;
/// How long the camera takes from one to the other.
const ZOOM_SECS: f32 = 1.0;

/// How the player looks at the character. It is no part of the character, which
/// is built anew for other gear.
#[derive(Resource, Default)]
pub struct CharCreatePreviewView {
    /// How far it is turned, in radians, and how fast it turns, in one second.
    yaw: f32,
    speed: f32,
    pub zoomed_in: bool,
}

/// Ours (`scenes.whole_figure`): the look of [`REST`] from so far that the tallest
/// character fits between the bars; at the original's distance the upper one covers
/// the crown. It is the same for all, or the height slider would seem to do nothing.
fn whole_figure() -> (Vec3, f32) {
    // How much a line of sight rises over one unit of ground, at a share of the
    // screen's height.
    let rise = |share: f32| (((1.0 - 2.0 * share) * (FOV / 2.0).tan()).atan() - PITCH).tan();
    let (upper, lower) = (rise(UPPER_BAR_END + AIR), rise(LOWER_BAR - AIR));
    let top = FEET.y + TALLEST * BodyShape(4).height();
    // The toes stand in front of the heels, so the ground counts from 0.
    let ground = top / (upper - lower);
    let distance = ground / PITCH.cos();
    let (rest, rest_distance) = REST;
    let point = Vec3::new(
        // as far right of the middle as from there
        FEET.x - (FEET.x - rest.x) * distance / rest_distance,
        top - ground * (upper + PITCH.tan()),
        rest.z,
    );
    (point, distance)
}

impl CharCreatePreviewView {
    /// What a click on a button adds to the speed.
    pub const PUSH: f32 = 50.0_f32.to_radians();
    /// Slower than this it stands still.
    const LEAST: f32 = 30.0_f32.to_radians();
    /// The share of its speed that it loses in a second.
    const DRAG: f32 = 0.5;

    pub fn push(&mut self, by: f32) {
        self.speed += by;
    }

    fn advance(&mut self, secs: f32) {
        let lost = self.speed * (Self::DRAG * secs).min(1.0);
        self.yaw += (self.speed - lost / 2.0) * secs;
        self.speed -= lost;
        if self.speed.abs() < Self::LEAST {
            self.speed = 0.0;
        }
    }

    /// Where the camera goes on `stage`; `whole` is `scenes.whole_figure`.
    fn shot(&self, selection: &CharCreateSelection, stage: &CameraShot, whole: bool) -> CameraShot {
        let (point, distance) = if self.zoomed_in {
            let face = match selection.gender {
                Gender::Male => MAN_FACE,
                Gender::Female => WOMAN_FACE,
            };
            let taller = Vec3::new(1.0, selection.shape.height(), 1.0);
            (face * taller, FACE_DISTANCE)
        } else if whole {
            whole_figure()
        } else {
            REST
        };
        CameraShot {
            point: on_stage(stage, point),
            pitch: PITCH,
            yaw: stage.yaw,
            distance,
        }
    }

    /// Where the character stands on `stage`.
    pub fn figure(&self, stage: &CameraShot) -> Transform {
        Transform::from_translation(on_stage(stage, FEET))
            .with_rotation(Quat::from_rotation_y(self.yaw - stage.yaw))
    }
}

/// Where the stage is, and from what side it is looked at. It stands where the
/// camera of the world does, for the sky and the animations go by that one, and
/// is looked at like the lineup, so the sun falls on the character as it does
/// there.
pub fn stage(
    scene: &ActiveCharSelectSceneV2,
    origin: &WorldOrigin,
    race: Race,
) -> Option<CameraShot> {
    Some(CameraShot {
        point: origin.to_render(creation_place(scene, race).sro()),
        ..scene.0.row_shot(origin.0)?
    })
}

/// A place of the original's stage in render space, which is its mirror image.
fn on_stage(stage: &CameraShot, place: Vec3) -> Vec3 {
    stage.point + Quat::from_rotation_y(-stage.yaw) * (place * Vec3::new(-1.0, 1.0, 1.0))
}

/// The picture of the character. What is half covered in it is already darkened
/// by that, and an [`ImageNode`] would darken it once more: hair and edges would
/// get a dark seam.
#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct PreviewPicture {
    #[texture(0)]
    #[sampler(1)]
    picture: Handle<Image>,
}

impl UiMaterial for PreviewPicture {
    fn fragment_shader() -> ShaderRef {
        "shaders/char_preview.wesl".into()
    }

    fn specialize(descriptor: &mut RenderPipelineDescriptor, _: UiMaterialKey<Self>) {
        let fragment = descriptor.fragment.iter_mut();
        for target in fragment.flat_map(|it| &mut it.targets).flatten() {
            target.blend = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        }
    }
}

/// The camera of the character, and where it is or flies to.
#[derive(Component)]
pub struct PreviewCamera(CameraShot);

/// What [`open_preview`] made.
#[derive(Component)]
pub struct PreviewPart;

fn new_picture(images: &mut Assets<Image>, size: UVec2) -> Handle<Image> {
    let format = TextureFormat::Bgra8UnormSrgb;
    let size = size.max(UVec2::ONE);
    images.add(Image::new_target_texture(size.x, size.y, format, None))
}

/// `OnEnter(CharacterCreate)`, once there is a selection.
#[allow(clippy::too_many_arguments)]
pub fn open_preview(
    view: Res<CharCreatePreviewView>,
    selection: Res<CharCreateSelection>,
    scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    config: Res<ClientConfig>,
    window: Query<&Window, With<PrimaryWindow>>,
    ui_camera: Query<Entity, With<Camera2d>>,
    mut images: ResMut<Assets<Image>>,
    mut pictures: ResMut<Assets<PreviewPicture>>,
    mut commands: Commands,
) {
    let (Ok(window), Some(ui_camera), Some(stage)) = (
        window.single(),
        ui_camera.iter().next(),
        stage(&scene, &origin, selection.race),
    ) else {
        return;
    };
    let picture = new_picture(&mut images, window.physical_size());
    let shot = view.shot(&selection, &stage, config.scenes.whole_figure);
    let mut camera = commands.spawn((
        PreviewPart,
        PreviewCamera(shot),
        Name::from("Character Create Camera"),
        Camera3d::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(Color::NONE),
            order: -1,
            ..default()
        },
        RenderTarget::from(picture.clone()),
        Projection::Perspective(PerspectiveProjection {
            fov: FOV,
            near: 1.0,
            far: 120.0,
            ..default()
        }),
        RenderLayers::layer(CameraLayers::Creation.into()),
        config.graphics.msaa.to_msaa(),
        main_view_render_settings(&config),
        shot,
        shot.pose(),
    ));
    if config.graphics.sky_reflections {
        camera.insert(sky_reflection_env_light(&mut images));
    }
    commands.spawn((
        PreviewPart,
        Name::from("Character Create Picture"),
        UiTargetCamera(ui_camera),
        layer::STAGE,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        MaterialNode(pictures.add(PreviewPicture { picture })),
        Pickable::IGNORE,
    ));
}

/// Ours (`scenes.creation_shadow`): the round shadow of the game under the
/// character, which would seem to float over the world behind it.
/// `OnEnter(CharacterCreate)`, after [`open_preview`].
#[allow(clippy::too_many_arguments)]
pub fn lay_shadow(
    selection: Res<CharCreateSelection>,
    scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    config: Res<ClientConfig>,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    if !(config.scenes.creation_shadow && config.graphics.shadows.circle) {
        return;
    }
    let Some(stage) = stage(&scene, &origin, selection.race) else {
        return;
    };
    let edge = shadow_circle::edge(RADIUS);
    commands.spawn((
        PreviewPart,
        Name::from("Character Create Shadow"),
        Mesh3d(meshes.add(Plane3d::default().mesh().size(edge, edge))),
        MeshMaterial3d(materials.add(shadow_circle::shade(&asset_server))),
        Transform::from_translation(on_stage(&stage, FEET)),
        RenderLayers::layer(CameraLayers::Creation.into()),
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

pub fn close_preview(parts: Query<Entity, With<PreviewPart>>, mut commands: Commands) {
    for part in &parts {
        commands.entity(part).despawn();
    }
}

/// Keeps the picture as large as the window.
pub fn fit_picture(
    window: Query<&Window, With<PrimaryWindow>>,
    mut camera: Query<(&mut RenderTarget, &mut Projection), With<PreviewCamera>>,
    node: Query<&MaterialNode<PreviewPicture>>,
    mut images: ResMut<Assets<Image>>,
    mut pictures: ResMut<Assets<PreviewPicture>>,
) {
    let (Ok(window), Ok((mut target, mut projection)), Ok(node)) =
        (window.single(), camera.single_mut(), node.single())
    else {
        return;
    };
    let size = window.physical_size();
    let shown = pictures.get(&node.0).and_then(|it| images.get(&it.picture));
    if size.min_element() == 0 || shown.is_none_or(|image| image.size() == size) {
        return;
    }
    let picture = new_picture(&mut images, size);
    *target = RenderTarget::from(picture.clone());
    retarget_notify(&mut projection);
    if let Some(mut material) = pictures.get_mut(&node.0) {
        material.picture = picture;
    }
}

/// Lets the character turn on.
pub fn turn_preview(
    time: Res<Time>,
    selection: Res<CharCreateSelection>,
    scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    mut view: ResMut<CharCreatePreviewView>,
    mut preview: Query<&mut Transform, With<CharCreatePreview>>,
) {
    if view.speed == 0.0 {
        return;
    }
    view.advance(time.delta_secs());
    if let Some(stage) = stage(&scene, &origin, selection.race) {
        for mut transform in &mut preview {
            transform.rotation = view.figure(&stage).rotation;
        }
    }
}

/// Sends the camera from where it is to where it should be now.
pub fn aim_preview(
    view: Res<CharCreatePreviewView>,
    selection: Res<CharCreateSelection>,
    scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    config: Res<ClientConfig>,
    mut camera: Query<(Entity, &CameraShot, &mut PreviewCamera)>,
    mut commands: Commands,
) {
    let (Ok((camera, here, mut goal)), Some(stage)) =
        (camera.single_mut(), stage(&scene, &origin, selection.race))
    else {
        return;
    };
    let shot = view.shot(&selection, &stage, config.scenes.whole_figure);
    if goal.0 != shot {
        goal.0 = shot;
        let keys = [(0.0, *here), (ZOOM_SECS, shot)];
        let keys = keys.map(|(secs, shot)| FlightKey { secs, shot });
        set_off(&mut commands, camera, keys.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAGE: CameraShot = CameraShot {
        point: Vec3::new(100.0, 50.0, -20.0),
        pitch: 0.1,
        yaw: 3.0,
        distance: 30.0,
    };

    /// The panels are on the left, so it stands right of the middle. A body looks
    /// along its own -Z.
    #[test]
    fn the_character_stands_on_the_right_and_faces_the_camera() {
        let view = CharCreatePreviewView::default();
        let camera = view
            .shot(&CharCreateSelection::default(), &STAGE, false)
            .pose();
        let figure = view.figure(&STAGE);
        let there = figure.translation - camera.translation;
        assert!((there.dot(*camera.right()) - 2.5).abs() < 1e-3);
        assert!(there.dot(*camera.forward()) > 20.0);
        assert!(figure.forward().dot(*camera.forward()) < -0.9);
    }

    /// Where a place of the stage is on the screen, as shares of its height: to the
    /// right of the middle, and down from the top.
    fn on_screen(whole: bool, place: Vec3) -> (f32, f32) {
        let view = CharCreatePreviewView::default();
        let camera = view.shot(&CharCreateSelection::default(), &STAGE, whole);
        let seen = camera.pose().to_matrix().inverse();
        let seen = seen.transform_point3(on_stage(&STAGE, place));
        let half = -seen.z * (FOV / 2.0).tan();
        (seen.x / half / 2.0, (1.0 - seen.y / half) / 2.0)
    }

    #[test]
    fn the_whole_figure_stands_between_the_bars() {
        let crown = FEET + Vec3::Y * TALLEST * BodyShape(4).height();
        let (_, top) = on_screen(true, crown);
        assert!((top - UPPER_BAR_END - AIR).abs() < 1e-3, "{top}");
        let (x, heels) = on_screen(true, FEET);
        assert!(
            heels < LOWER_BAR - AIR && heels > LOWER_BAR - 2.0 * AIR,
            "{heels}"
        );
        let (_, original) = on_screen(false, crown);
        assert!(original < UPPER_BAR_END, "the original covers the crown");
        let (original, _) = on_screen(false, FEET);
        assert!((x - original).abs() < 0.01, "{x} {original}");
    }

    #[test]
    fn a_push_turns_it_for_a_while() {
        let mut view = CharCreatePreviewView::default();
        view.push(CharCreatePreviewView::PUSH);
        view.advance(0.1);
        assert!(view.yaw > 0.0 && view.speed < CharCreatePreviewView::PUSH);
        for _ in 0..20 {
            view.advance(0.1);
        }
        let rest = view.yaw;
        view.advance(0.1);
        assert_eq!((view.speed, view.yaw), (0.0, rest));

        view.push(CharCreatePreviewView::PUSH);
        view.push(-CharCreatePreviewView::PUSH);
        view.advance(0.1);
        assert_eq!(view.yaw, rest, "one push takes back the other");
    }

    #[test]
    fn close_up_the_camera_is_at_the_face() {
        let view = CharCreatePreviewView {
            zoomed_in: true,
            ..default()
        };
        let height = |shape: u8| {
            let selection = CharCreateSelection {
                shape: BodyShape(shape),
                ..default()
            };
            view.shot(&selection, &STAGE, true).point.y - STAGE.point.y
        };
        assert!(height(0x24) > height(0x20), "a taller one has it higher");
        assert!((height(0x22) - 15.0).abs() < 2.0);
    }
}
