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
//! buttons orbit the camera around it via [`PaperDollYaw`].

use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::RenderTarget;
use bevy::light::AmbientLight;
use bevy::math::Vec3A;
use bevy::prelude::*;
use bevy::ui::Pressed;
use packets::agent::character_data::CharacterStats;

use crate::plugins::animation_culling::AnimationHeld;
use crate::plugins::camera::CameraLayers;
use crate::plugins::dynamic_resource_loader::{
    hang_item, MirroredResource, PendingItemAttachment, PreferredAnimationGroup, UnloadedResource,
};
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::inventory::{Inventory, EQUIP_SLOT_COUNT};
use crate::plugins::player::body_shape::BodyShape;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::util::mesh::{camera_on_mirrored, mirrored, needs_winding_reversal};

/// Render-target resolution (2x the ~102x300 UI slot, aspect preserved).
pub const RT_W: u32 = 204;
pub const RT_H: u32 = 600;
const FOV: f32 = 0.5;
/// Extra view height around the body box.
const MARGIN: f32 = 1.15;
/// Where the clone is parked, relative to the player at spawn time: far below
/// the world so streaming meshes never flash into the main camera's view.
const CLONE_OFFSET: Vec3 = Vec3::new(0.0, -400.0, 0.0);

/// The paper-doll's render-target image, sampled by the UI view node.
#[derive(Resource)]
pub struct PaperDollTarget(pub Handle<Image>);

/// Camera orbit angle set by the rotate buttons (radians; 0 = front).
#[derive(Resource, Default)]
pub struct PaperDollYaw(pub f32);

/// A button that turns the character while it is held, by this many radians in a
/// second.
#[derive(Component)]
pub struct TurnsPaperDoll(pub f32);

impl TurnsPaperDoll {
    /// [F OpenVSRO, e404152d5: `CIFEquipment::OnRotateLeft`, 0.0015 in a
    /// millisecond].
    pub const SPEED: f32 = 1.5;
}

pub fn turn_paperdoll(
    time: Res<Time>,
    held: Query<&TurnsPaperDoll, With<Pressed>>,
    mut yaw: ResMut<PaperDollYaw>,
) {
    for turns in &held {
        yaw.0 += turns.0 * time.delta_secs();
    }
}

/// The UI node showing the render target (in the equipment panel).
#[derive(Component)]
pub struct PaperDollView;

/// What a character looks like below its equipment: the characterdata row of its model, and its
/// body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Looks {
    pub model: u32,
    pub shape: BodyShape,
}

impl Looks {
    pub fn of(character: &CharacterStats) -> Self {
        Self {
            model: character.ref_id,
            shape: BodyShape(character.scale),
        }
    }
}

/// The looks that the player tries on (`hud::appearance_change`). The clone has them instead of
/// the character's own.
#[derive(Resource, Default, PartialEq)]
pub struct TriedLooks(pub Option<Looks>);

/// The display-only character clone; carries the model and the equipment ref ids it was
/// built with so changes of these trigger a rebuild.
#[derive(Component)]
pub struct PaperDollClone {
    model: u32,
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
pub fn equipment_refs(inventory: &Inventory) -> Vec<u32> {
    let equipped = (0..EQUIP_SLOT_COUNT).filter_map(|slot| inventory.get(slot));
    let costumes = inventory.avatar_slots.iter().flatten();
    equipped.chain(costumes).map(|item| item.ref_id).collect()
}

/// A character that is only looked at: the same assembly recipe as
/// `game_scene::spawn_selected_player`, minus the gameplay markers — body resource from the
/// characterdata ref, one pending attachment per equipped item, stand animation by default.
pub fn spawn_double(
    looks: Looks,
    equipment: &[u32],
    transform: Transform,
    tables: &Tables,
    asset_server: &AssetServer,
    commands: &mut Commands,
) -> Option<Entity> {
    let char_row = tables.character_data.get(&(looks.model as i32))?;
    // Mirrored like the body it echoes (`util::mesh`). Without this the doll
    // renders the opposite handedness to the character standing next to it and
    // to the char-select preview it is modelled on — the equipped weapon shows
    // in the wrong hand.
    let transform = mirrored(transform);
    let mut double = commands.spawn((
        // stand stance fallback; the equipped weapon overrides it below
        PreferredAnimationGroup("sword".to_string()),
        transform,
        looks.shape,
        Visibility::default(),
    ));
    if needs_winding_reversal(&transform.to_matrix()) {
        double.insert(MirroredResource);
    }
    if let Some(path) = char_row.resource_path() {
        double.insert(UnloadedResource(asset_server.load(path)));
    }
    let double = double.id();
    for item_ref in equipment {
        let Some(item_row) = tables.item_data.get(&(*item_ref as i32)) else {
            continue;
        };
        if let Some(group) = item_row.animation_group() {
            commands
                .entity(double)
                .insert(PreferredAnimationGroup(group.to_string()));
        }
        hang_item(commands, asset_server, tables, double, item_row);
    }
    Some(double)
}

/// Build (and on equipment changes rebuild) the paper-doll clone.
///
/// One of the other sex wears nothing of the character's [F OpenVSRO, e404152d5:
/// `CIFChangePlayerModel::SelectPlayerModel`].
#[allow(clippy::too_many_arguments)]
pub fn maintain_paperdoll_clone(
    target: Option<Res<PaperDollTarget>>,
    players: Query<(&CharacterInfo, &Inventory, &Transform), With<Player>>,
    mut clones: Query<(Entity, &PaperDollClone, &mut BodyShape)>,
    tried: Res<TriedLooks>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let char_data = &tables.character_data;
    if target.is_none() {
        return;
    }
    let Ok((info, inventory, player_transform)) = players.single() else {
        return;
    };
    let Some(stats) = &info.stats else {
        return;
    };
    let looks = tried.0.unwrap_or(Looks::of(stats));
    let sex = |model: u32| char_data.get(&(model as i32)).and_then(|row| row.gender());
    let equipment = if sex(looks.model) == sex(stats.ref_id) {
        equipment_refs(inventory)
    } else {
        Vec::new()
    };
    if let Ok((entity, clone, mut shape)) = clones.single_mut() {
        if clone.model == looks.model && clone.equipment == equipment {
            shape.set_if_neq(looks.shape);
            return;
        }
        commands.entity(entity).despawn();
    }

    let spot = Transform::from_translation(player_transform.translation + CLONE_OFFSET);
    let Some(clone) = spawn_double(
        looks,
        &equipment,
        spot,
        &tables,
        &asset_server,
        &mut commands,
    ) else {
        return;
    };
    commands.entity(clone).insert((
        PaperDollClone {
            model: looks.model,
            equipment: equipment.clone(),
        },
        Name::from("Paper Doll Clone"),
    ));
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
            RenderTarget::from(target.unwrap().0.clone()),
            Projection::Perspective(PerspectiveProjection {
                fov: FOV,
                near: 0.5,
                far: 120.0,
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
    // effect particles (item glows) render by layer too
    meshes: Query<
        Option<&RenderLayers>,
        Or<(With<Mesh3d>, With<crate::plugins::effects::EffectVisual>)>,
    >,
    mut commands: Commands,
) {
    let doll_layer = RenderLayers::layer(CameraLayers::PaperDoll.into());
    for root in clones.iter() {
        for entity in children.iter_descendants(root) {
            match meshes.get(entity) {
                Ok(Some(layers)) if *layers == doll_layer => {}
                Ok(_) => {
                    // try_insert: a particle may go in the same frame
                    commands.entity(entity).try_insert(doll_layer.clone());
                }
                Err(_) => {}
            }
        }
    }
}

/// Frame the clone's full body whenever its mesh set changes, and pose the camera by
/// that, by the yaw and by the clone's height. Mesh-set signature instead of measured
/// height because skinned meshes sway with the stand animation.
pub fn aim_paperdoll_camera(
    state: Res<InventoryState>,
    tried: Res<TriedLooks>,
    yaw: Res<PaperDollYaw>,
    clones: Query<&GlobalTransform, With<PaperDollClone>>,
    children: Query<&Children>,
    meshes: Query<(&GlobalTransform, &Aabb, &InheritedVisibility), With<Mesh3d>>,
    mut cameras: Query<(&ChildOf, &mut Transform, &mut PaperDollAim), With<PaperDollCamera>>,
) {
    if !state.open && tried.0.is_none() {
        return;
    }
    for (child_of, mut transform, mut aim) in cameras.iter_mut() {
        let clone = child_of.parent();
        let Ok(clone_gt) = clones.get(clone) else {
            continue;
        };

        let mut signature = 0u64;
        for entity in children.iter_descendants(clone) {
            if let Ok((_, _, visibility)) = meshes.get(entity) {
                if visibility.get() {
                    signature ^= entity.to_bits();
                }
            }
        }
        if signature == 0 {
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
            aim.distance = height * MARGIN * 0.5 / (FOV * 0.5).tan();
        }

        // orbit pose: in front of the body (it faces -Z), rotated by yaw. The body
        // scales its camera too, which would hide its height.
        let height = clone_gt.scale().y;
        let offset = Quat::from_rotation_y(yaw.0) * Vec3::new(0.0, 0.0, -aim.distance);
        let pose = camera_on_mirrored((aim.focus + offset) / height, aim.focus / height);
        transform.set_if_neq(pose);
    }
}

/// Render and animate the paper-doll only while the inventory window is open or the
/// player tries looks on. Compared every frame rather than on changes of these, so a
/// clone rebuilt while the window is closed (an equipment change) starts out held.
///
/// The camera of a new clone waits until it is [`Dressed`], and the window shows the
/// clone before until then: an image that no camera draws into stays as it is.
pub fn update_paperdoll_activity(
    state: Res<InventoryState>,
    tried: Res<TriedLooks>,
    mut cameras: Query<(&ChildOf, &mut Camera), With<PaperDollCamera>>,
    clones: Query<(Entity, Has<AnimationHeld>), With<PaperDollClone>>,
    dressed: Query<(), With<Dressed>>,
    mut commands: Commands,
) {
    let is_shown = state.open || tried.0.is_some();
    for (clone, mut camera) in cameras.iter_mut() {
        let is_active = is_shown && dressed.contains(clone.parent());
        if camera.is_active != is_active {
            camera.is_active = is_active;
        }
    }
    for (clone, held) in &clones {
        match (is_shown, held) {
            (true, true) => {
                commands.entity(clone).remove::<AnimationHeld>();
            }
            (false, false) => {
                commands.entity(clone).insert(AnimationHeld);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::test_row;
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::textdata::ClientCharacterData;

    #[test]
    fn the_character_turns_as_long_as_an_arrow_is_held() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<PaperDollYaw>()
            .add_systems(Update, turn_paperdoll);
        let left = TurnsPaperDoll(-TurnsPaperDoll::SPEED);
        let arrow = app.world_mut().spawn((left, Pressed)).id();
        let mut turned = |held: bool| {
            if !held {
                app.world_mut().entity_mut(arrow).remove::<Pressed>();
            }
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_millis(500));
            app.update();
            app.world().resource::<PaperDollYaw>().0
        };
        assert_eq!([turned(true), turned(true)], [-0.75, -1.5]);
        assert_eq!(turned(false), -1.5);
    }

    #[test]
    fn a_clone_is_shown_when_it_wears_everything() {
        let mut app = hud_app();
        app.world_mut().resource_mut::<InventoryState>().open = true;
        let clone = PaperDollClone {
            model: 0,
            equipment: vec![],
        };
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

    /// Those of the other sex are without the things of the character, whose model is 1907.
    #[test]
    fn the_clone_has_the_looks_that_are_tried_on() {
        let bodies = [(1907, "1"), (1908, "1"), (1920, "0")].map(|(model, sex)| {
            let mut row = vec![String::from("0"); 105];
            row[58] = sex.into();
            (model, test_row(row))
        });
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_asset::<SroResource>()
        .insert_resource(PaperDollTarget(Handle::default()))
        .insert_resource(Tables {
            character_data: ClientCharacterData::from_table(CharacterData(bodies.into())),
            ..default()
        })
        .add_systems(Update, maintain_paperdoll_clone);
        let empty = bytes::Bytes::from_static(&[0; 60]);
        let mut stats = CharacterStats::try_from(empty).unwrap();
        stats.ref_id = 1907;
        let info = CharacterInfo {
            stats: Some(stats),
            ..default()
        };
        let mut worn = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        worn.slots[1] = Some(stack(99, 1));
        let player = (Player, info, worn, Transform::default());
        app.world_mut().spawn(player);

        let mut shown = |tried: Option<(u32, u8)>| {
            let looks = tried.map(|(model, shape)| Looks {
                model,
                shape: BodyShape(shape),
            });
            app.insert_resource(TriedLooks(looks));
            app.update();
            let mut clones = app.world_mut().query::<(&PaperDollClone, &BodyShape)>();
            let (clone, shape) = clones.single(app.world()).expect("one clone");
            (clone.model, clone.equipment.len(), shape.0)
        };
        assert_eq!(shown(Some((1908, 0x40))), (1908, 1, 0x40));
        assert_eq!(shown(Some((1908, 0x44))), (1908, 1, 0x44));
        assert_eq!(shown(Some((1920, 0x44))), (1920, 0, 0x44));
        assert_eq!(shown(None), (1907, 1, 0));
    }
}
