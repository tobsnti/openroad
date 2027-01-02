//! What stands between the character and the camera: the camera sits before it, not
//! behind it [F OpenVSRO, e404152d5].

use bevy::camera::primitives::Aabb;
use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::math::FloatOrd;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::picking::mesh_picking::ray_cast::{ray_aabb_intersection_3d, Backfaces};
use bevy::prelude::*;
use bevy::shape::Aabb3d;

use crate::assets::o2::MapObject;
use crate::plugins::cursor::pickable_mesh_picking::intersect_mesh;
use crate::plugins::dungeon::{ActiveDungeon, DungeonBlock};
use crate::plugins::nav::NavMeshRaycast;

/// A part of a thing that does not stop the camera, as the leaves of a tree.
#[derive(Component)]
pub struct SeeThrough;

type Part = (
    Entity,
    &'static Aabb,
    &'static GlobalTransform,
    &'static Mesh3d,
    &'static InheritedVisibility,
);
type Solid = (
    Without<SkinnedMesh>,
    Without<NotShadowCaster>,
    Without<SeeThrough>,
);

/// The things of the map, the rooms of a dungeon and the ground, for a ray to the
/// camera.
#[derive(SystemParam)]
pub struct Obstacles<'w, 's> {
    parts: Query<'w, 's, Part, Solid>,
    parents: Query<'w, 's, &'static ChildOf>,
    things: Query<'w, 's, (), With<MapObject>>,
    rooms: Query<'w, 's, &'static DungeonBlock>,
    dungeon: Option<Res<'w, ActiveDungeon>>,
    meshes: Res<'w, Assets<Mesh>>,
    ground: NavMeshRaycast<'w, 's>,
}

impl Obstacles<'_, '_> {
    /// `line`, the way from `eye` to the camera, up to what stands in it.
    pub fn free(&self, eye: Vec3, line: Vec3) -> Vec3 {
        let Ok((direction, length)) = Dir3::new_and_length(line) else {
            return line;
        };
        match self.nearest(Ray3d::new(eye, direction), length) {
            Some(hit) => direction * before(hit),
            None => line,
        }
    }

    /// How far along `ray` a thing of the map or the ground is, if nearer than `length`.
    pub fn nearest(&self, ray: Ray3d, length: f32) -> Option<f32> {
        let ground = self.ground.cast(&ray).map(|hit| hit.distance);
        let hits = self.thing(ray, length).into_iter().chain(ground);
        hits.min_by(f32::total_cmp).filter(|hit| *hit < length)
    }

    /// How far along `ray` a thing of the map stands, if nearer than `length`.
    fn thing(&self, ray: Ray3d, length: f32) -> Option<f32> {
        let mut near: Vec<(FloatOrd, Entity)> = self
            .parts
            .iter()
            .filter_map(|(part, aabb, at, _, visible)| {
                let reach = length + (aabb.center.abs() + aabb.half_extents).length();
                let far = at.translation().distance_squared(ray.origin) > reach * reach;
                if far || !visible.get() {
                    return None;
                }
                let aabb = Aabb3d::new(aabb.center, aabb.half_extents);
                let distance = ray_aabb_intersection_3d(ray, &aabb, &at.affine())?;
                (distance < length).then_some((FloatOrd(distance), part))
            })
            .filter(|(_, part)| self.is_of_the_map(*part))
            .collect();
        near.sort_unstable_by_key(|(distance, _)| *distance);
        let mut nearest = None;
        for (box_at, part) in near {
            if nearest.is_some_and(|hit| box_at.0 > hit) {
                break;
            }
            let hit = self.parts.get(part).ok().and_then(|(_, _, at, mesh, _)| {
                let mesh = self.meshes.get(&mesh.0)?;
                intersect_mesh(mesh, &at.affine(), ray, Backfaces::Include)
            });
            let hits = nearest.into_iter().chain(hit.map(|hit| hit.distance));
            nearest = hits.min_by(f32::total_cmp);
        }
        nearest
    }

    /// In a dungeon only the room the character is in counts, not the rooms next to
    /// it and not what stands in it [F OpenVSRO, e404152d5].
    fn is_of_the_map(&self, part: Entity) -> bool {
        let mut above = self.parents.iter_ancestors(part);
        let Some(dungeon) = &self.dungeon else {
            return above.any(|entity| self.things.contains(entity));
        };
        // A part hangs under its resource, and that of a room under the block.
        let room = above.nth(1).and_then(|entity| self.rooms.get(entity).ok());
        room.is_some_and(|room| dungeon.current_block == Some(room.index))
    }
}

/// How far from the character the camera sits when something stands `hit` from it.
fn before(hit: f32) -> f32 {
    (hit - (hit / 2.0).min(5.0)).max(0.01)
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::SystemState;

    use super::*;
    use crate::assets::bms::BmsAsset;
    use crate::assets::nvm::NvmAsset;

    /// The way to a camera 100 ahead when a wall stands 50 ahead. `part` is a part
    /// of it, and hangs under what `thing` makes.
    fn past_a_wall(part: impl Bundle, thing: impl FnOnce(&mut World) -> Entity) -> Vec3 {
        let mut world = World::new();
        world.init_resource::<Assets<NvmAsset>>();
        world.init_resource::<Assets<BmsAsset>>();
        let mut meshes = Assets::<Mesh>::default();
        let wall = meshes.add(Cuboid::new(30.0, 30.0, 2.0));
        world.insert_resource(meshes);
        let thing = thing(&mut world);
        world.entity_mut(thing).with_child((
            Mesh3d(wall),
            Aabb::from_min_max(Vec3::new(-15.0, -15.0, -1.0), Vec3::new(15.0, 15.0, 1.0)),
            GlobalTransform::from_xyz(0.0, 0.0, 51.0),
            InheritedVisibility::VISIBLE,
            part,
        ));
        let mut state: SystemState<Obstacles> = SystemState::new(&mut world);
        let obstacles = state.get(&world).expect("the parameters build");
        obstacles.free(Vec3::ZERO, Vec3::Z * 100.0)
    }

    fn of_the_map(world: &mut World) -> Entity {
        let thing = world.spawn(MapObject {
            id: 0,
            position: Vec3::ZERO,
            is_static: true,
            yaw: 0.0,
            uid: 0,
            short_0: 0,
            is_big: false,
            is_struct: false,
            region_id: 0,
        });
        thing.id()
    }

    /// The resource of room 4, while the character is in room `here`.
    fn a_room(world: &mut World, here: usize) -> Entity {
        world.insert_resource(ActiveDungeon {
            region_id: 0x8001,
            root: Entity::PLACEHOLDER,
            dof: Handle::default(),
            current_block: Some(here),
        });
        let block = world.spawn(DungeonBlock { index: 4 }).id();
        world.spawn(ChildOf(block)).id()
    }

    #[test]
    fn the_camera_sits_before_a_wall() {
        let way = past_a_wall((), of_the_map);
        assert!(way.abs_diff_eq(Vec3::Z * 45.0, 1e-3), "{way}");
    }

    #[test]
    fn leaves_and_what_a_character_carries_do_not_stop_it() {
        assert_eq!(past_a_wall(SeeThrough, of_the_map), Vec3::Z * 100.0);
        let carried = |world: &mut World| world.spawn_empty().id();
        assert_eq!(past_a_wall((), carried), Vec3::Z * 100.0);
    }

    #[test]
    fn in_a_dungeon_only_the_room_of_the_character_stops_it() {
        let way = past_a_wall((), |world| a_room(world, 4));
        assert!(way.abs_diff_eq(Vec3::Z * 45.0, 1e-3), "{way}");
        assert_eq!(past_a_wall((), |world| a_room(world, 3)), Vec3::Z * 100.0);
        let lamp = |world: &mut World| {
            let room = a_room(world, 4);
            world.spawn(ChildOf(room)).id()
        };
        assert_eq!(past_a_wall((), lamp), Vec3::Z * 100.0);
    }

    #[test]
    fn near_a_wall_it_sits_halfway() {
        assert_eq!(before(3.0), 1.5);
        assert_eq!(before(50.0), 45.0);
        assert_eq!(before(0.0), 0.01);
    }
}
