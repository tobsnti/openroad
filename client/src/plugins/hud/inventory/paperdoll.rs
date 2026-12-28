//! Live full-body paper-doll for the equipment panel.
//!
//! Idea: instead of pointing a camera at the live player (whose run/attack
//! animations would play in the preview), a display-only CLONE of the
//! character is assembled the same data-driven way as the player and the
//! char-select previews (body `UnloadedResource` + `PendingItemAttachment`
//! children from the equipped items) and parked far below the world, where
//! only the offscreen paper-doll camera (a child of the clone, rendering the
//! PaperDoll layer into a target texture the UI samples) can see it. With no
//! movement input the clone idles in the stand animation — the vanilla look.
//! Its meshes are re-tagged onto the PaperDoll layer as they stream in, so
//! the main camera never renders them. The clone is rebuilt whenever the
//! equipment slots of the player's [`Inventory`] change, and the rotate
//! buttons orbit the camera around it.
//!
//! Each window that shows the character has a [`Doll`] with a clone of its own.

use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::RenderTarget;
use bevy::light::AmbientLight;
use bevy::math::Vec3A;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::ui::Pressed;

use crate::assets::textdata::characterdata::CharacterDataRow;
use crate::plugins::animation_culling::AnimationHeld;
use crate::plugins::camera::CameraLayers;
use crate::plugins::dynamic_resource_loader::{
    hang_item, MirroredResource, PendingItemAttachment, PreferredAnimationGroup, UnloadedResource,
};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::inventory::{Inventory, EQUIP_SLOT_COUNT};
use crate::plugins::player::body_shape::BodyShape;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::util::mesh::{camera_on_mirrored, mirrored, needs_winding_reversal};

const FOV: f32 = 0.5;
/// How far the camera of a clone sees. Two clones stand further apart.
const FAR: f32 = 120.0;

/// A picture of the player's character, on the UI node that shows it. The
/// character is drawn as long as the node takes room.
#[derive(Component)]
pub struct Doll {
    pub image: Handle<Image>,
    /// Camera orbit angle set by the rotate buttons (radians; 0 = front).
    pub yaw: f32,
    /// How many times as high as the body the picture is.
    margin: f32,
    /// Where the clone is parked, relative to the player at spawn time: far
    /// below the world so streaming meshes never flash into the main camera's
    /// view.
    depth: f32,
}

impl Doll {
    pub fn in_equipment(images: &mut Assets<Image>) -> Self {
        // 2x the ~102x300 UI slot, aspect preserved
        Self::new(images, (204, 600), 1.15, 400.0)
    }

    fn new(images: &mut Assets<Image>, size: (u32, u32), margin: f32, depth: f32) -> Self {
        let format = TextureFormat::Bgra8UnormSrgb;
        let image = Image::new_target_texture(size.0, size.1, format, None);
        Self {
            image: images.add(image),
            yaw: 0.0,
            margin,
            depth,
        }
    }
}

/// A button that turns a [`Doll`] while it is held.
#[derive(Component)]
pub struct TurnsPaperDoll {
    pub doll: Entity,
    /// In radians a second.
    pub speed: f32,
}

impl TurnsPaperDoll {
    /// [F OpenVSRO, e404152d5: `CIFEquipment::OnRotateLeft`, 0.0015 in a
    /// millisecond].
    pub const SPEED: f32 = 1.5;
}

pub fn turn_paperdoll(
    time: Res<Time>,
    held: Query<&TurnsPaperDoll, With<Pressed>>,
    mut dolls: Query<&mut Doll>,
) {
    for turns in &held {
        if let Ok(mut doll) = dolls.get_mut(turns.doll) {
            doll.yaw += turns.speed * time.delta_secs();
        }
    }
}

/// The display-only character clone of a [`Doll`]; carries the equipment ref
/// ids it was built with so equipment changes trigger a rebuild.
#[derive(Component)]
pub struct PaperDollClone {
    doll: Entity,
    equipment: Vec<u32>,
}

/// A clone that wears everything.
#[derive(Component)]
pub struct Dressed;

#[derive(Component)]
pub struct PaperDollCamera;

/// Last framing, kept so yaw changes re-pose without re-measuring.
#[derive(Component, Default)]
pub struct PaperDollAim {
    signature: u64,
    focus: Vec3,
    distance: f32,
}

/// The ref ids the clone should wear: what is equipped (wire slots 0..12), and the
/// costumes.
fn equipment_refs(inventory: &Inventory) -> Vec<u32> {
    let equipped = (0..EQUIP_SLOT_COUNT).filter_map(|slot| inventory.get(slot));
    let costumes = inventory.avatar_slots.iter().flatten();
    equipped.chain(costumes).map(|item| item.ref_id).collect()
}

/// Build (and on equipment changes rebuild) the clone of each doll: the same
/// assembly recipe as `game_scene::spawn_selected_player`, minus the gameplay
/// markers — body resource from the player's characterdata ref, one pending
/// attachment per equipped item, stand animation by default.
pub fn maintain_paperdoll_clone(
    dolls: Query<(Entity, &Doll)>,
    players: Query<(&CharacterInfo, &Inventory, &Transform), With<Player>>,
    clones: Query<(Entity, &PaperDollClone)>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (entity, clone) in &clones {
        if !dolls.contains(clone.doll) {
            commands.entity(entity).despawn();
        }
    }
    let Ok((info, inventory, player_transform)) = players.single() else {
        return;
    };
    let Some(stats) = &info.stats else {
        return;
    };
    let Some(body) = tables.character_data.get(&(stats.ref_id as i32)) else {
        return;
    };
    let equipment = equipment_refs(inventory);
    for (doll, look) in &dolls {
        match clones.iter().find(|(_, clone)| clone.doll == doll) {
            Some((_, clone)) if clone.equipment == equipment => continue,
            Some((entity, _)) => commands.entity(entity).despawn(),
            None => {}
        }
        let equipment = equipment.clone();
        let clone = PaperDollClone { doll, equipment };
        let body = (body, BodyShape(stats.scale));
        let place = player_transform.translation - Vec3::Y * look.depth;
        let picture = RenderTarget::from(look.image.clone());
        spawn_clone(
            &mut commands,
            &asset_server,
            &tables,
            clone,
            body,
            place,
            picture,
        );
    }
}

fn spawn_clone(
    commands: &mut Commands,
    asset_server: &AssetServer,
    tables: &Tables,
    clone: PaperDollClone,
    (body, shape): (&CharacterDataRow, BodyShape),
    place: Vec3,
    picture: RenderTarget,
) {
    // Mirrored like the body it echoes (`util::mesh`). Without this the doll
    // renders the opposite handedness to the character standing next to it and
    // to the char-select preview it is modelled on — the equipped weapon shows
    // in the wrong hand.
    let transform = mirrored(Transform::from_translation(place));
    let equipment = clone.equipment.clone();
    let mut clone_cmd = commands.spawn((
        clone,
        Name::from("Paper Doll Clone"),
        // stand stance fallback; the equipped weapon overrides it below
        PreferredAnimationGroup("sword".to_string()),
        transform,
        shape,
        Visibility::default(),
    ));
    if needs_winding_reversal(&transform.to_matrix()) {
        clone_cmd.insert(MirroredResource);
    }
    if let Some(path) = body.resource_path() {
        clone_cmd.insert(UnloadedResource(asset_server.load(path)));
    }
    let clone = clone_cmd.id();
    for item_ref in &equipment {
        let Some(item_row) = tables.item_data.get(&(*item_ref as i32)) else {
            continue;
        };
        if let Some(group) = item_row.animation_group() {
            commands
                .entity(clone)
                .insert(PreferredAnimationGroup(group.to_string()));
        }
        hang_item(commands, asset_server, tables, clone, item_row);
    }
    // the camera rig hangs off the clone and dies with it on rebuilds
    let camera = commands
        .spawn((
            PaperDollCamera,
            Name::from("Paper Doll Camera"),
            Camera3d::default(),
            Camera {
                clear_color: ClearColorConfig::Custom(Color::NONE),
                order: -2, // before the portrait (-1), main (0) and UI
                is_active: false,
                ..default()
            },
            picture,
            Projection::Perspective(PerspectiveProjection {
                fov: FOV,
                near: 0.5,
                far: FAR,
                ..default()
            }),
            RenderLayers::layer(CameraLayers::PaperDoll.into()),
            PaperDollAim::default(),
            Transform::default(),
            AmbientLight {
                color: Color::WHITE,
                brightness: 500.0,
                ..default()
            },
            ChildOf(clone),
        ))
        .id();
    // headlight: identity transform -> shines wherever the camera looks
    commands.spawn((
        DirectionalLight {
            illuminance: 3_000.0,
            ..default()
        },
        RenderLayers::layer(CameraLayers::PaperDoll.into()),
        ChildOf(camera),
    ));
    debug!(
        "inventory: paper-doll clone built ({} equipped items)",
        equipment.len()
    );
}

/// Marks a clone as [`Dressed`] once its body is there and none of its items waits for a
/// model. The mark counts from the next frame on, when [`tag_paperdoll_meshes`] has had
/// what was put on last.
pub fn mark_dressed_paperdoll(
    clones: Query<
        Entity,
        (
            With<PaperDollClone>,
            Without<UnloadedResource>,
            Without<Dressed>,
        ),
    >,
    items: Query<(&PendingItemAttachment, &ChildOf)>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let waits = |item: &PendingItemAttachment| {
        // one without a model is left out, as on the character itself
        let loads = asset_server.recursive_dependency_load_state(&item.0);
        !loads.is_failed()
    };
    for clone in &clones {
        let mut its = items.iter().filter(|(_, on)| on.parent() == clone);
        if !its.any(|(item, _)| waits(item)) {
            // try_insert: the clone may go in the same frame, for new equipment
            commands.entity(clone).try_insert(Dressed);
        }
    }
}

/// Move every clone mesh onto the PaperDoll layer (exclusively) as it streams
/// in, hiding the clone from the main camera.
#[allow(clippy::type_complexity)]
pub fn tag_paperdoll_meshes(
    clones: Query<Entity, With<PaperDollClone>>,
    children: Query<&Children>,
    // instanced effect particles (item glows) render by layer too
    meshes: Query<
        Option<&RenderLayers>,
        Or<(
            With<Mesh3d>,
            With<crate::plugins::effects::instanced::EffectInstanced>,
        )>,
    >,
    mut commands: Commands,
) {
    let doll_layer = RenderLayers::layer(CameraLayers::PaperDoll.into());
    for root in clones.iter() {
        for entity in children.iter_descendants(root) {
            match meshes.get(entity) {
                Ok(Some(layers)) if *layers == doll_layer => {}
                Ok(_) => {
                    commands.entity(entity).insert(doll_layer.clone());
                }
                Err(_) => {}
            }
        }
    }
}

/// Frame the clone's full body whenever its mesh set changes, and re-pose on
/// yaw changes. Mesh-set signature instead of measured height because skinned
/// meshes sway with the stand animation.
pub fn aim_paperdoll_camera(
    dolls: Query<(Ref<Doll>, &ComputedNode)>,
    clones: Query<(&PaperDollClone, &GlobalTransform)>,
    children: Query<&Children>,
    meshes: Query<(&GlobalTransform, &Aabb, &InheritedVisibility), With<Mesh3d>>,
    mut cameras: Query<(&ChildOf, &mut Transform, &mut PaperDollAim), With<PaperDollCamera>>,
) {
    for (child_of, mut transform, mut aim) in cameras.iter_mut() {
        let clone = child_of.parent();
        let Ok((of, clone_gt)) = clones.get(clone) else {
            continue;
        };
        let Ok((doll, node)) = dolls.get(of.doll) else {
            continue;
        };
        if node.is_empty() {
            continue;
        }

        let mut signature = 0u64;
        for entity in children.iter_descendants(clone) {
            if let Ok((_, _, visibility)) = meshes.get(entity) {
                if visibility.get() {
                    signature ^= entity.to_bits();
                }
            }
        }
        if signature == 0 || (signature == aim.signature && !doll.is_changed()) {
            continue;
        }

        if signature != aim.signature {
            // combined bounding box of the visible body meshes, in clone space
            let to_clone = clone_gt.affine().inverse();
            let mut min = Vec3A::splat(f32::MAX);
            let mut max = Vec3A::splat(f32::MIN);
            for entity in children.iter_descendants(clone) {
                let Ok((mesh_gt, aabb, visibility)) = meshes.get(entity) else {
                    continue;
                };
                if !visibility.get() {
                    continue;
                }
                let to_local = to_clone * mesh_gt.affine();
                for i in 0..8 {
                    let corner = Vec3A::from(aabb.center)
                        + Vec3A::from(aabb.half_extents)
                            * Vec3A::new(
                                if i & 1 == 0 { -1.0 } else { 1.0 },
                                if i & 2 == 0 { -1.0 } else { 1.0 },
                                if i & 4 == 0 { -1.0 } else { 1.0 },
                            );
                    let p = to_local.transform_point3a(corner);
                    min = min.min(p);
                    max = max.max(p);
                }
            }
            if min.y >= max.y {
                // AABBs not ready yet — leave the signature unset so we retry
                continue;
            }
            let height = (max.y - min.y).max(0.2);
            aim.signature = signature;
            aim.focus = Vec3::from((min + max) * 0.5);
            aim.distance = height * doll.margin * 0.5 / (FOV * 0.5).tan();
        }

        // orbit pose: in front of the body (it faces -Z), rotated by yaw. The body
        // scales its camera too, which would hide its height.
        let height = clone_gt.scale().y;
        let offset = Quat::from_rotation_y(doll.yaw) * Vec3::new(0.0, 0.0, -aim.distance);
        *transform = camera_on_mirrored((aim.focus + offset) / height, aim.focus / height);
    }
}

/// Render and animate a clone only while its [`Doll`] is to be seen. Compared
/// every frame, so a clone rebuilt while the window is closed (an equipment
/// change) starts out held.
///
/// The camera of a new clone waits until it is [`Dressed`], and the window shows the
/// clone before until then: an image that no camera draws into stays as it is.
pub fn update_paperdoll_activity(
    dolls: Query<&ComputedNode, With<Doll>>,
    mut cameras: Query<(&ChildOf, &mut Camera), With<PaperDollCamera>>,
    clones: Query<(Entity, &PaperDollClone, Has<AnimationHeld>, Has<Dressed>)>,
    mut commands: Commands,
) {
    let shown = |clone: &PaperDollClone| {
        let node = dolls.get(clone.doll);
        node.is_ok_and(|node| !node.is_empty())
    };
    for (on, mut camera) in cameras.iter_mut() {
        let clone = clones.get(on.parent());
        let is_active = clone.is_ok_and(|(_, clone, _, dressed)| dressed && shown(clone));
        if camera.is_active != is_active {
            camera.is_active = is_active;
        }
    }
    for (entity, clone, held, _) in &clones {
        match (shown(clone), held) {
            (true, true) => {
                commands.entity(entity).remove::<AnimationHeld>();
            }
            (false, false) => {
                commands.entity(entity).insert(AnimationHeld);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::plugins::hud::window_smoke::hud_app;

    #[test]
    fn the_character_turns_as_long_as_an_arrow_is_held() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .add_systems(Update, turn_paperdoll);
        let doll = Doll::in_equipment(&mut Assets::default());
        let doll = app.world_mut().spawn(doll).id();
        let speed = -TurnsPaperDoll::SPEED;
        let left = TurnsPaperDoll { doll, speed };
        let arrow = app.world_mut().spawn((left, Pressed)).id();
        let mut turned = |held: bool| {
            if !held {
                app.world_mut().entity_mut(arrow).remove::<Pressed>();
            }
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_millis(500));
            app.update();
            app.world().get::<Doll>(doll).unwrap().yaw
        };
        assert_eq!([turned(true), turned(true)], [-0.75, -1.5]);
        assert_eq!(turned(false), -1.5);
    }

    #[test]
    fn a_clone_is_shown_when_it_wears_everything() {
        let mut app = hud_app();
        let doll = Doll::in_equipment(&mut Assets::default());
        let on_screen = ComputedNode {
            size: Vec2::ONE,
            ..default()
        };
        let doll = app.world_mut().spawn((doll, on_screen)).id();
        let equipment = vec![];
        let clone = PaperDollClone { doll, equipment };
        let clone = app.world_mut().spawn(clone).id();
        let resting = Camera {
            is_active: false,
            ..default()
        };
        let camera = (PaperDollCamera, resting, ChildOf(clone));
        let camera = app.world_mut().spawn(camera).id();
        let armour = (PendingItemAttachment(Handle::default()), ChildOf(clone));
        let armour = app.world_mut().spawn(armour).id();
        let shown = |app: &mut App| {
            app.update();
            app.world().get::<Camera>(camera).unwrap().is_active
        };
        let while_it_loads = [shown(&mut app), shown(&mut app)];
        assert_eq!(while_it_loads, [false, false]);
        app.world_mut().despawn(armour);
        let after = [shown(&mut app), shown(&mut app)];
        assert_eq!(after, [false, true]);
    }
}
