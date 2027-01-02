//! The nav meshes the client has loaded: its answers to the walking rules
//! ([`NavMeshes`]) and the cursor ray cast at them.

use bevy::ecs::system::SystemParam;
use bevy::math::Affine3A;
use bevy::prelude::*;

use super::dungeon::ActiveDungeonNav;
use super::{NavLocation, NavObjectGrid, NavStep};
use crate::assets::bms::navmesh::BmsNavMesh;
use crate::assets::bms::BmsAsset;
use crate::assets::nvm::{NvmAsset, JMXVNVM};
use crate::plugins::map::terrain::{TerrainNavMeshData, REGION_SIZE};
use crate::plugins::net::entities::Door;
use crate::plugins::player::structure::SiegeStructure;
use sro_nav::{ray_hits_aabb, ray_triangle_intersection, to_local, Circle, NavMeshes, Step, Walk};

/// How far along the ray (in world units) a nav mesh hit is searched for.
const MAX_CAST_DISTANCE: f32 = 100_000.0;
/// Step size (world units) for marching the ray across a region's height field.
/// Half the height map's 20-unit sample spacing, so no sample cell is skipped.
const MARCH_STEP: f32 = 10.0;
/// Bisection iterations refining the crossing found by the march (10 halvings of
/// a `MARCH_STEP` bracket → sub-centimeter precision).
const REFINE_ITERATIONS: u32 = 10;

/// The walkable (object-level) nav meshes of a spawned map object. Attached to
/// the resource root entity by `SpawnResource` (commands/mod.rs) whenever any of
/// the object's `.bms` meshes carries a nav mesh section, so bridges, stairs and
/// building floors are cast against in world space via the entity's transform.
#[derive(Component)]
pub struct ObjectNavMesh(pub Vec<Handle<BmsAsset>>);

/// A place that is a zone of a floor: of a ship, whose doors are nothing but that. While this is
/// there, nobody comes into the zones that have the place's name.
#[derive(Component)]
pub struct ShutPlace(pub String);

/// Result of a ray cast against the nav mesh (terrain height field or a map
/// object's walkable triangle mesh).
#[allow(dead_code)]
pub struct NavMeshHit {
    /// World-space point where the ray meets the nav mesh surface.
    pub point: Vec3,
    /// Distance from the ray origin to `point`.
    pub distance: f32,
    /// World-space normal of the surface at the hit. `Vec3::Y` for terrain;
    /// the triangle plane normal for objects.
    pub normal: Vec3,
    pub surface: NavMeshSurface,
}

#[allow(dead_code)]
pub enum NavMeshSurface {
    Terrain {
        /// The terrain region entity whose height field was hit.
        region: Entity,
        /// Index into that region's `quad_cell_list.items` of the cell containing
        /// the hit, or `None` if the point lies on the height field but outside
        /// every nav cell (i.e. not walkable).
        cell: Option<usize>,
    },
    Object {
        /// The object resource entity (carries [`ObjectNavMesh`]) that was hit.
        object: Entity,
    },
}

impl NavMeshHit {
    /// Whether a character could stand at the hit point: inside a terrain nav
    /// cell, or anywhere on an object's walkable nav mesh.
    pub fn is_walkable(&self) -> bool {
        match &self.surface {
            NavMeshSurface::Terrain { cell, .. } => cell.is_some(),
            NavMeshSurface::Object { .. } => true,
        }
    }
}

/// Casts rays against the nav meshes of all loaded terrain regions.
///
/// Add it as a system param and cast any world-space ray — e.g. the cursor ray
/// that `move_cursor` (cursor/mod.rs) refreshes every frame:
///
/// ```ignore
/// fn my_system(cursor_camera: Query<&GameCursorCamera>, nav: NavMeshRaycast) {
///     let Some(ray) = cursor_camera.single().ok().and_then(|c| c.cursor_ray) else { return };
///     if let Some(hit) = nav.cast(&ray) { /* hit.point */ }
/// }
/// ```
#[derive(SystemParam)]
pub struct NavMeshRaycast<'w, 's> {
    regions: Query<
        'w,
        's,
        (
            Entity,
            &'static TerrainNavMeshData,
            &'static GlobalTransform,
        ),
    >,
    nav_meshes: Res<'w, Assets<NvmAsset>>,
    objects: Query<'w, 's, (Entity, &'static ObjectNavMesh, &'static GlobalTransform)>,
    bms_meshes: Res<'w, Assets<BmsAsset>>,
    /// Broad phase over `objects`. Optional so tests and tools work without the
    /// plugin that maintains it; absent means "consider every object".
    object_grid: Option<Res<'w, NavObjectGrid>>,
    /// Dungeon extras (collision circles) while a dungeon interior is active;
    /// block meshes themselves are ordinary [`ObjectNavMesh`] objects.
    dungeon: Option<Res<'w, ActiveDungeonNav>>,
    /// The structures of fortresses. The mesh of one is on its body, a child of it.
    structures: Query<'w, 's, &'static SiegeStructure>,
    /// The same for the doors of a world.
    doors: Query<'w, 's, (), With<Door>>,
    shut_places: Query<'w, 's, &'static ShutPlace>,
    owners: Query<'w, 's, &'static ChildOf>,
}

impl NavMeshRaycast<'_, '_> {
    /// Nearest intersection of `ray` with the nav mesh — the terrain height
    /// field of any loaded region, or the walkable triangle mesh of any loaded
    /// map object (bridge decks, stairs, ...). Returns `None` on a full miss.
    pub fn cast(&self, ray: &Ray3d) -> Option<NavMeshHit> {
        let mut best: Option<NavMeshHit> = None;

        for (entity, nav_mesh_data, transform) in self.regions.iter() {
            let Some(nav_mesh) = self.nav_meshes.get(&nav_mesh_data.0) else {
                continue;
            };
            let origin = transform.translation();

            let Some((distance, local)) = raycast_height_map(ray, origin, nav_mesh) else {
                continue;
            };
            if best.as_ref().is_some_and(|b| b.distance <= distance) {
                continue;
            }

            // Only open cells count: `NavMeshHit::is_walkable` keys off this,
            // and reporting a solid cell as a hit let click-to-move target the
            // inside of walls. An ice sheet is the exception — walkable whatever
            // the bed cell beneath it does (see `terrain_walkable_at`), so its
            // cell is kept unfiltered to mark the hit standable.
            let open_cells = nav_mesh.quad_cell_list.open_cell_count.max(0) as usize;
            let on_ice = nav_mesh.is_ice_at(local.x, local.y);
            let cell = nav_mesh
                .cell_at(local)
                .filter(|index| on_ice || *index < open_cells);

            best = Some(NavMeshHit {
                point: ray.origin + *ray.direction * distance,
                distance,
                normal: Vec3::Y,
                surface: NavMeshSurface::Terrain {
                    region: entity,
                    cell,
                },
            });
        }

        for (entity, object_nav, transform) in self.objects.iter() {
            for handle in &object_nav.0 {
                let Some(bms) = self.bms_meshes.get(handle) else {
                    continue;
                };
                let Some(nav) = &bms.navmesh else { continue };

                let Some(hit) = raycast_object_nav_mesh(ray, transform, nav) else {
                    continue;
                };
                if best.as_ref().is_some_and(|b| b.distance <= hit.distance) {
                    continue;
                }
                best = Some(NavMeshHit {
                    surface: NavMeshSurface::Object { object: entity },
                    ..hit
                });
            }
        }

        best
    }

    /// Like [`cast`](Self::cast), but only returns hits a character could
    /// actually stand on (inside a terrain nav cell, or on an object nav mesh).
    pub fn cast_walkable(&self, ray: &Ray3d) -> Option<NavMeshHit> {
        self.cast(ray).filter(NavMeshHit::is_walkable)
    }

    /// [`Walk::step`] through the loaded world.
    pub fn step(&self, from: Vec3, to_xz: Vec2, location: NavLocation) -> NavStep {
        match Walk(self).step(from, to_xz, location.into()) {
            Step::Blocked => NavStep::Blocked,
            Step::Unknown => NavStep::Unknown,
            Step::Moved { position, location } => NavStep::Moved {
                position,
                location: location.into(),
            },
        }
    }

    /// [`Walk::path`] through the loaded world.
    pub fn path(&self, from: Vec3, location: NavLocation, to: Vec3) -> Vec<Vec3> {
        Walk(self).path(from, location.into(), to)
    }

    /// [`Walk::resolve_location`] in the loaded world.
    pub fn resolve_location(&self, position: Vec3) -> NavLocation {
        Walk(self).resolve_location(position).into()
    }

    /// [`Walk::ground`] in the loaded world.
    pub fn ground(
        &self,
        xz: Vec2,
        reference_y: f32,
        location: NavLocation,
    ) -> Option<(f32, NavLocation)> {
        let (height, location) = Walk(self).ground(xz, reference_y, location.into())?;
        Some((height, location.into()))
    }

    /// [`Walk::surface_height`] in the loaded world.
    pub fn surface_height(&self, world_xz: Vec2) -> Option<f32> {
        Walk(self).surface_height(world_xz)
    }

    /// Whether map objects came, went or moved since the calling system last
    /// ran. Always true without the index that would know.
    pub fn objects_changed(&self) -> bool {
        self.object_grid
            .as_ref()
            .is_none_or(|grid| grid.is_changed())
    }
}

impl NavMeshes for NavMeshRaycast<'_, '_> {
    type Region = JMXVNVM;
    type Object = Entity;

    // Every loaded region: there are a few dozen at most.
    fn regions(&self, _min: Vec2, _max: Vec2) -> impl Iterator<Item = (Vec3, &JMXVNVM)> {
        self.regions
            .iter()
            .filter_map(|(_, nav_mesh_data, transform)| {
                let nav_mesh = self.nav_meshes.get(&nav_mesh_data.0)?;
                Some((transform.translation(), &**nav_mesh))
            })
    }

    fn height(region: &JMXVNVM, local: Vec2) -> f32 {
        // Not the raw terrain height: over a frozen lake the surface is
        // the ice sheet, so a mover stands on it rather than on the bed
        // underneath (see `JMXVNVM::walkable_height_at`).
        region.walkable_height_at(local.x, local.y)
    }

    fn is_open(region: &JMXVNVM, local: Vec2) -> bool {
        // A frozen plane is walkable regardless of the terrain cell
        // openness beneath it: you can cross a lake's ice even where its
        // bed is deep, closed water. Open water keeps nobody out: half of all
        // ways that the vSRO server let a mover go touch it, at the height of
        // the bed [V capture, peer vSRO].
        region.is_ice_at(local.x, local.y) || region.is_walkable_at(local)
    }

    fn walls(region: &JMXVNVM, min: Vec2, max: Vec2) -> impl Iterator<Item = (Vec2, Vec2)> {
        region
            .blocked_edges_near(min, max)
            .filter(|(flag, _)| flag.is_blocked())
            .map(|(_, line)| line)
    }

    // Via [`NavObjectGrid`] when it is available and the full set otherwise.
    fn objects(&self, min: Vec2, max: Vec2) -> impl Iterator<Item = Entity> {
        let near: Box<dyn Iterator<Item = Entity> + '_> = match &self.object_grid {
            Some(grid) => Box::new(grid.candidates_in_bounds(min, max)),
            None => Box::new(self.objects.iter().map(|(entity, _, _)| entity)),
        };
        near
    }

    fn object(&self, object: Entity) -> Option<(Affine3A, impl Iterator<Item = &BmsNavMesh>)> {
        let (_, object_nav, transform) = self.objects.get(object).ok()?;
        let meshes = object_nav
            .0
            .iter()
            .filter_map(|handle| self.bms_meshes.get(handle)?.navmesh.as_ref());
        Some((transform.affine(), meshes))
    }

    fn shut(&self, object: Entity) -> u64 {
        let own = match self.owners.get(object).map(ChildOf::parent) {
            // All of a door is shut. The mesh of a structure's own model is one zone.
            Ok(owner) if self.doors.contains(owner) => u64::MAX,
            Ok(owner) => {
                let structure = self.structures.get(owner);
                structure.is_ok_and(SiegeStructure::is_shut).into()
            }
            Err(_) => 0,
        };
        let zones = |place: &ShutPlace| {
            let object = self.object(object).into_iter();
            let meshes = object.flat_map(|(_, meshes)| meshes);
            meshes.fold(0, |all, mesh| all | mesh.zones_of_place(&place.0))
        };
        let places = self.shut_places.iter().map(zones);
        places.fold(own, |all, zones| all | zones)
    }

    fn circles(&self) -> impl Iterator<Item = Circle> {
        let dungeon = self.dungeon.iter();
        dungeon.flat_map(|it| it.data.circles()).copied()
    }
}

/// Nearest crossing of `ray` with one region's *walkable* surface, as (distance
/// along ray, region-local hit position). Marches the ray through the region's
/// XZ footprint and bisects the first above→below transition.
///
/// The surface is `walkable_height_at`, not the raw terrain: over a frozen lake
/// the cursor must land on the ice sheet, not on the bed underneath it — a click
/// there was resolving to the terrain point the ray reached *through* the ice,
/// so the player walked to the wrong XZ.
fn raycast_height_map(ray: &Ray3d, origin: Vec3, nav_mesh: &JMXVNVM) -> Option<(f32, Vec2)> {
    let (t_enter, t_exit) = region_footprint_range(ray, origin)?;

    let above = |t: f32| {
        let p = ray.origin + *ray.direction * t;
        let local = to_local(origin, p);
        p.y > nav_mesh.walkable_height_at(local.x, local.y)
    };

    // A hit is a transition from above the surface to below it; a ray starting
    // below the terrain (underground) can't hit its top side.
    if !above(t_enter) {
        return None;
    }

    let mut t_above = t_enter;
    let mut t = t_enter;
    loop {
        t = (t + MARCH_STEP).min(t_exit);
        if above(t) {
            if t >= t_exit {
                return None;
            }
            t_above = t;
            continue;
        }

        // Crossed the surface between t_above and t: bisect.
        let mut lo = t_above;
        let mut hi = t;
        for _ in 0..REFINE_ITERATIONS {
            let mid = (lo + hi) / 2.0;
            if above(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let t_hit = (lo + hi) / 2.0;
        let local = to_local(origin, ray.origin + *ray.direction * t_hit);
        return Some((t_hit, local));
    }
}

/// Nearest intersection of `ray` with one object instance's walkable nav mesh
/// triangles, in world space. The returned `surface` holds a placeholder
/// entity — the caller fills in the real one.
fn raycast_object_nav_mesh(
    ray: &Ray3d,
    transform: &GlobalTransform,
    nav: &BmsNavMesh,
) -> Option<NavMeshHit> {
    let inverse: Affine3A = transform.affine().inverse();
    let local_origin = inverse.transform_point3(ray.origin);
    let local_dir = inverse.transform_vector3(*ray.direction);

    // Cheap reject against the nav mesh's own bounding box (object-local
    // space), padded only for f32 slop. Not the visual mesh box
    // (`bms.bounding_box`): the nav mesh routinely reaches past the drawn
    // geometry, so culling against the visual box dropped reachable ground.
    let pad = Vec3::splat(5.0);
    if !ray_hits_aabb(
        local_origin,
        local_dir,
        nav.bounds.0 - pad,
        nav.bounds.1 + pad,
    ) {
        return None;
    }

    let mut best: Option<(f32, Vec3)> = None; // (local t, unnormalized local normal)
    for cell in &nav.cells {
        let (a, b, c) = nav.cell_triangle(cell);
        let Some(t) = ray_triangle_intersection(local_origin, local_dir, a, b, c) else {
            continue;
        };
        if best.map_or(true, |(best_t, _)| t < best_t) {
            best = Some((t, (b - a).cross(c - a)));
        }
    }
    let (t, local_normal) = best?;

    let point = transform.transform_point(local_origin + local_dir * t);
    let distance = point.distance(ray.origin);
    if distance > MAX_CAST_DISTANCE {
        return None;
    }
    // The instance transforms are yaw + translation + an X mirror, so plain
    // vector transform is fine for normals — but the mirror flips winding, so
    // force the walkable surface to face up.
    let mut normal = transform
        .affine()
        .transform_vector3(local_normal)
        .normalize_or_zero();
    if normal.y < 0.0 {
        normal = -normal;
    }

    Some(NavMeshHit {
        point,
        distance,
        normal,
        surface: NavMeshSurface::Object {
            object: Entity::PLACEHOLDER,
        },
    })
}

/// Range of distances along `ray` that lie over the region's XZ footprint
/// (world X in `[origin.x - REGION_SIZE, origin.x]`, world Z in
/// `[origin.z, origin.z + REGION_SIZE]`), clipped to `[0, MAX_CAST_DISTANCE]`.
fn region_footprint_range(ray: &Ray3d, origin: Vec3) -> Option<(f32, f32)> {
    let mut t_enter = 0.0_f32;
    let mut t_exit = MAX_CAST_DISTANCE;

    let slabs = [
        (
            ray.origin.x,
            ray.direction.x,
            origin.x - REGION_SIZE,
            origin.x,
        ),
        (
            ray.origin.z,
            ray.direction.z,
            origin.z,
            origin.z + REGION_SIZE,
        ),
    ];
    for (start, dir, min, max) in slabs {
        if dir.abs() < 1e-8 {
            if start < min || start > max {
                return None;
            }
            continue;
        }
        let (t0, t1) = ((min - start) / dir, (max - start) / dir);
        let (t0, t1) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
        t_enter = t_enter.max(t0);
        t_exit = t_exit.min(t1);
        if t_enter > t_exit {
            return None;
        }
    }

    Some((t_enter, t_exit))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::assets::bms::mesh::JMXVBMS;
    use crate::assets::bms::navmesh::{NavCell, NavEdge, NavVertex, OutlineLookupGrid};
    use crate::assets::bms::vertex::VertexData;
    use crate::assets::nvm::nav_mesh_edge_flag::NavMeshEdgeFlag;
    use crate::assets::textdata::characterdata::StructureKind;
    use crate::plugins::nav::dungeon;
    use packets::agent::entity_spawn::STRUCTURE_OPEN;

    /// `NavEdge::src_cell`/`dst_cell` sentinel for "no cell on this side".
    const NO_CELL: u16 = 0xFFFF;
    const BLOCKED: u8 = 3;
    const PASSABLE: u8 = 0;
    /// `Underpass` (bit 4): the fall-off boundary of an elevated walkable
    /// surface — a bridge railing, a stair side. Blocked from the inside only.
    const UNDERPASS: u8 = 16;

    /// A flat 40x40 deck at object-local y = 0, as two triangles, ringed by four
    /// outline edges. `blocked_side` marks the +x border as a wall so both the
    /// "walk off" and "walk into a wall" cases can be driven from one mesh.
    ///
    /// Vertex layout (local XZ), triangles (0,1,2) and (0,2,3):
    /// ```text
    ///   3 ---- 2      -z
    ///   |    / |      ^
    ///   |  /   |      |
    ///   0 ---- 1      +---> +x
    /// ```
    fn deck_navmesh(blocked_side: bool) -> BmsNavMesh {
        deck_navmesh_with_side(if blocked_side { BLOCKED } else { PASSABLE })
    }

    /// [`deck_navmesh`] with an arbitrary flag on the +x border.
    fn deck_navmesh_with_side(side_flag: u8) -> BmsNavMesh {
        let corner = |x: f32, z: f32| NavVertex {
            position: Vec3::new(x, 0.0, z),
            bisector_index: 0,
        };
        let edge = |src: u16, dst: u16, flag: u8| NavEdge {
            src_vertex: src,
            dst_vertex: dst,
            // Outline edges have walkable area on one side only.
            src_cell: 0,
            dst_cell: NO_CELL,
            flag: NavMeshEdgeFlag(flag),
            event_zone: None,
        };

        BmsNavMesh {
            vertices: vec![
                corner(-20.0, -20.0),
                corner(20.0, -20.0),
                corner(20.0, 20.0),
                corner(-20.0, 20.0),
            ],
            cells: vec![
                NavCell {
                    vertices: [0, 1, 2],
                    flag: 0,
                    event_zone: None,
                },
                NavCell {
                    vertices: [0, 2, 3],
                    flag: 0,
                    event_zone: None,
                },
            ],
            outline_edges: vec![
                // +x border: the wall under test.
                edge(1, 2, side_flag),
                // The other three borders are plain walk-off boundaries.
                edge(2, 3, PASSABLE),
                edge(3, 0, PASSABLE),
                edge(0, 1, PASSABLE),
            ],
            inline_edges: vec![NavEdge {
                src_vertex: 0,
                dst_vertex: 2,
                src_cell: 0,
                dst_cell: 1,
                flag: NavMeshEdgeFlag(PASSABLE),
                event_zone: None,
            }],
            events: Vec::new(),
            outline_lookup: OutlineLookupGrid {
                origin: Vec2::ZERO,
                width: 0,
                height: 0,
                cells: Vec::new(),
            },
            // Matches the corner vertices above.
            bounds: (Vec3::new(-20.0, 0.0, -20.0), Vec3::new(20.0, 0.0, 20.0)),
            index: None,
        }
        // The broad phase the loader builds, so the tests walk the same
        // indexed paths the game does.
        .with_index()
    }

    fn deck_bms(blocked_side: bool) -> JMXVBMS {
        deck_bms_with_side(if blocked_side { BLOCKED } else { PASSABLE })
    }

    fn deck_bms_with_side(side_flag: u8) -> JMXVBMS {
        JMXVBMS {
            name: "test deck".to_string(),
            vertex_data: VertexData {
                vertices: Vec::new(),
                lightmap_path: None,
                new_vertex_data: None,
            },
            indices: Vec::new(),
            bounding_box: (Vec3::new(-20.0, 0.0, -20.0), Vec3::new(20.0, 0.0, 20.0)),
            navmesh: Some(deck_navmesh_with_side(side_flag)),
            material: String::new(),
            bone_data: None,
        }
    }

    /// App with the asset collections `NavMeshRaycast` needs, plus one deck
    /// object placed with the real map-object instance transform: an X mirror
    /// (`scale.x = -1`) combined with a yaw, which is what makes world-space
    /// side tests unsafe (see `nav::edges`).
    ///
    /// The deck sits at world y = `deck_y`; no terrain region is spawned, so
    /// `surface_height` finds nothing and the terrain path yields `Unknown` —
    /// which is exactly what the bridge test needs to distinguish.
    pub fn app_with_deck(deck_y: f32, yaw: f32, blocked_side: bool) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();

        let handle = app
            .world_mut()
            .resource_mut::<Assets<BmsAsset>>()
            .add(deck_bms(blocked_side));

        let transform = Transform::from_matrix(Mat4::from_scale_rotation_translation(
            Vec3::new(-1.0, 1.0, 1.0),
            Quat::from_rotation_y(yaw),
            Vec3::new(0.0, deck_y, 0.0),
        ));
        let object = app
            .world_mut()
            .spawn((
                ObjectNavMesh(vec![handle]),
                GlobalTransform::from(transform),
            ))
            .id();

        (app, object)
    }

    /// Runs `step` through a one-shot system so the `SystemParam` is built the
    /// same way it is in the real schedule.
    fn run_step(app: &mut App, from: Vec3, to_xz: Vec2, location: NavLocation) -> NavStep {
        let mut system =
            IntoSystem::into_system(move |nav: NavMeshRaycast| nav.step(from, to_xz, location));
        system.initialize(app.world_mut());
        system
            .run((), app.world_mut())
            .expect("nav step system ran")
    }

    fn run_resolve(app: &mut App, position: Vec3) -> NavLocation {
        let mut system =
            IntoSystem::into_system(move |nav: NavMeshRaycast| nav.resolve_location(position));
        system.initialize(app.world_mut());
        system
            .run((), app.world_mut())
            .expect("nav resolve system ran")
    }

    fn run_ground(
        app: &mut App,
        xz: Vec2,
        reference_y: f32,
        location: NavLocation,
    ) -> Option<(f32, NavLocation)> {
        let mut system = IntoSystem::into_system(move |nav: NavMeshRaycast| {
            nav.ground(xz, reference_y, location)
        });
        system.initialize(app.world_mut());
        system
            .run((), app.world_mut())
            .expect("nav ground system ran")
    }

    /// The stairs regression: a mover tracked as `Terrain` that walks under an
    /// object surface within a step of its feet must BOARD it. `ground()` used
    /// to be a one-way ratchet (terrain → object was impossible), so every
    /// remote entity — mounts included — sank through staircases.
    #[test]
    fn ground_boards_an_object_surface_within_a_step() {
        // Deck at y = 10, mover walking on "terrain" at y = 0: 10 units up is
        // within STAND_TOLERANCE (20), i.e. a step up onto a stair tread.
        let (mut app, object) = app_with_deck(10.0, 0.0, false);

        let grounded = run_ground(&mut app, Vec2::new(0.0, 0.0), 0.0, NavLocation::Terrain);

        assert_eq!(
            grounded,
            Some((10.0, NavLocation::OnObject { object })),
            "a terrain mover must board a surface within a step of its feet"
        );
    }

    /// The bound on that: a deck far overhead (a bridge you are walking under)
    /// must NOT capture the mover. With no terrain region spawned there is no
    /// surface left to report, which is exactly how we tell "did not board"
    /// apart from "boarded".
    #[test]
    fn ground_does_not_board_a_deck_overhead() {
        let (mut app, _object) = app_with_deck(100.0, 0.0, false);

        let grounded = run_ground(&mut app, Vec2::new(0.0, 0.0), 0.0, NavLocation::Terrain);

        assert_eq!(
            grounded, None,
            "a deck {} units up is out of STAND_TOLERANCE and must be ignored",
            100
        );
    }

    /// Walking off a deck with nothing under it reports no surface rather than
    /// freezing at the old height — the `or_else` re-resolution path.
    #[test]
    fn ground_leaves_an_object_when_its_mesh_ends() {
        let (mut app, object) = app_with_deck(100.0, 0.0, false);

        // Still on the deck (the mesh spans ±20 in local XZ).
        assert_eq!(
            run_ground(
                &mut app,
                Vec2::new(0.0, 10.0),
                100.0,
                NavLocation::OnObject { object }
            ),
            Some((100.0, NavLocation::OnObject { object })),
        );
        // Past its edge: no terrain in this world, so nothing is found.
        assert_eq!(
            run_ground(
                &mut app,
                Vec2::new(0.0, 400.0),
                100.0,
                NavLocation::OnObject { object }
            ),
            None,
        );
    }

    /// The bridge regression: a mover on a deck keeps walking along it and stays
    /// `OnObject`. No terrain exists in this world at all, so if the step were
    /// resolved against the terrain it could only come back `Unknown`.
    #[test]
    fn walks_along_a_deck_without_consulting_terrain() {
        let (mut app, object) = app_with_deck(100.0, 0.0, false);

        let from = Vec3::new(0.0, 100.0, 0.0);
        let step = run_step(
            &mut app,
            from,
            Vec2::new(0.0, 10.0),
            NavLocation::OnObject { object },
        );

        match step {
            NavStep::Moved { position, location } => {
                assert_eq!(location, NavLocation::OnObject { object });
                assert!(
                    (position.y - 100.0).abs() < 1e-3,
                    "expected to stay on the deck at y=100, got {}",
                    position.y
                );
            }
            other => panic!("expected to stay on the deck, got {other:?}"),
        }
    }

    /// A blocked outline edge stops the step instead of transferring — and the
    /// identical walk over the same border with the flag cleared does not, so
    /// the assertion is about the flag rather than about the geometry.
    #[test]
    fn blocked_outline_edge_stops_the_mover() {
        // Local +x is world -x under the mirror, so walk towards world -x.
        let from = Vec3::new(0.0, 100.0, 0.0);
        let to = Vec2::new(-30.0, 0.0);

        let (mut app, object) = app_with_deck(100.0, 0.0, true);
        assert_eq!(
            run_step(&mut app, from, to, NavLocation::OnObject { object }),
            NavStep::Blocked
        );

        let (mut app, object) = app_with_deck(100.0, 0.0, false);
        assert_ne!(
            run_step(&mut app, from, to, NavLocation::OnObject { object }),
            NavStep::Blocked,
            "an unblocked border must let the mover walk off"
        );
    }

    /// An `Underpass` outline edge is a railing: standing on the deck, the
    /// mover cannot walk off over it, even though it carries no block bits.
    ///
    /// This is the bridge report — a mover on `ruin_takla_tembrig_01` walked
    /// straight off the side railings onto the terrain hundreds of units below.
    /// Measured, the railing edges are all `Underpass`; the fix blocks a
    /// crossing of one from the surface the mover stands on. A plain passable
    /// border on the same deck must still let the mover walk off, so the fix
    /// can't be "block every outline edge".
    #[test]
    fn underpass_outline_edge_holds_the_mover_on_the_deck() {
        // Local +x is world -x under the mirror, so walk towards world -x.
        let from = Vec3::new(0.0, 100.0, 0.0);
        let to = Vec2::new(-30.0, 0.0);

        // Mark the +x border (outline edge 0) Underpass; the other three borders
        // stay plain passable walk-off edges.
        let mut bms = deck_bms(false);
        bms.navmesh.as_mut().unwrap().outline_edges[0].flag = NavMeshEdgeFlag(UNDERPASS);

        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();
        let handle = app.world_mut().resource_mut::<Assets<BmsAsset>>().add(bms);
        let transform = Transform::from_matrix(Mat4::from_scale_rotation_translation(
            Vec3::new(-1.0, 1.0, 1.0),
            Quat::IDENTITY,
            Vec3::new(0.0, 100.0, 0.0),
        ));
        let object = app
            .world_mut()
            .spawn((
                ObjectNavMesh(vec![handle]),
                GlobalTransform::from(transform),
            ))
            .id();

        assert_eq!(
            run_step(&mut app, from, to, NavLocation::OnObject { object }),
            NavStep::Blocked,
            "crossing an Underpass railing from the deck must be blocked",
        );

        // Walking towards local -x (world +x) crosses a plain passable border,
        // which must still let the mover leave the deck.
        assert_ne!(
            run_step(
                &mut app,
                from,
                Vec2::new(30.0, 0.0),
                NavLocation::OnObject { object }
            ),
            NavStep::Blocked,
            "a plain passable border on the same deck must still let the mover off",
        );
    }

    /// Walking off a passable outline edge leaves the object. With no terrain
    /// under it there is nothing to land on, so the step reports `Unknown` —
    /// crucially not `Blocked`, which would trap the mover.
    #[test]
    fn walking_off_a_passable_outline_edge_is_not_blocked() {
        let (mut app, object) = app_with_deck(100.0, 0.0, false);

        let step = run_step(
            &mut app,
            Vec3::new(0.0, 100.0, 0.0),
            Vec2::new(0.0, 40.0),
            NavLocation::OnObject { object },
        );
        assert_eq!(step, NavStep::Unknown);
    }

    /// A location naming a despawned object must recover, not panic: regions
    /// despawn their object children when they stream out.
    #[test]
    fn stale_object_location_recovers() {
        let (mut app, object) = app_with_deck(100.0, 0.0, false);
        app.world_mut().despawn(object);

        let step = run_step(
            &mut app,
            Vec3::new(0.0, 100.0, 0.0),
            Vec2::new(0.0, 10.0),
            NavLocation::OnObject { object },
        );
        assert_eq!(step, NavStep::Unknown);
    }

    /// Resolution is geometric: standing at deck height finds the deck, and
    /// standing far above it finds nothing (there is no terrain here).
    #[test]
    fn resolve_location_finds_the_deck_by_height() {
        let (mut app, object) = app_with_deck(100.0, 0.0, false);

        assert_eq!(
            run_resolve(&mut app, Vec3::new(0.0, 100.0, 0.0)),
            NavLocation::OnObject { object }
        );
        assert_eq!(
            run_resolve(&mut app, Vec3::new(0.0, 500.0, 0.0)),
            NavLocation::Unresolved
        );
    }

    /// Spawn a second deck into an existing test world at `deck_y`.
    pub fn add_deck(app: &mut App, deck_y: f32) -> Entity {
        let handle = app
            .world_mut()
            .resource_mut::<Assets<BmsAsset>>()
            .add(deck_bms(false));
        app.world_mut()
            .spawn((
                ObjectNavMesh(vec![handle]),
                GlobalTransform::from(Transform::from_xyz(0.0, deck_y, 0.0)),
            ))
            .id()
    }

    /// The dungeon stacked-floor rule: two overlapping decks 200 units apart
    /// (jinsi-style storeys, each its own DOF block / nav object) — a mover
    /// resolves to the floor nearest its own height, in both directions.
    /// This is the mechanism that keeps a character on the upper storey from
    /// snapping down through it (and vice versa).
    #[test]
    fn stacked_decks_resolve_to_the_nearest_floor() {
        let (mut app, lower) = app_with_deck(0.0, 0.0, false);
        let upper = add_deck(&mut app, 200.0);

        assert_eq!(
            run_resolve(&mut app, Vec3::new(0.0, 5.0, 0.0)),
            NavLocation::OnObject { object: lower }
        );
        assert_eq!(
            run_resolve(&mut app, Vec3::new(0.0, 195.0, 0.0)),
            NavLocation::OnObject { object: upper }
        );
        // Between floors, out of STAND_TOLERANCE of both: no surface claims it.
        assert_eq!(
            run_resolve(&mut app, Vec3::new(0.0, 100.0, 0.0)),
            NavLocation::Unresolved
        );
    }

    /// DOF collision circles (`Flag & 2` props) veto a step on any surface:
    /// walking into or through one blocks, skirting past it doesn't.
    #[test]
    fn dungeon_collision_circles_block_steps() {
        use dungeon::{ActiveDungeonNav, DungeonNavData};

        let (mut app, object) = app_with_deck(0.0, 0.0, false);
        app.insert_resource(ActiveDungeonNav {
            region_id: 0x8001,
            data: DungeonNavData::from_circles(vec![Circle {
                center: Vec2::new(0.0, 8.0),
                y: 0.0,
                radius: 3.0,
            }]),
            block_of_entity: Default::default(),
        });

        let from = Vec3::new(0.0, 0.0, 0.0);
        let location = NavLocation::OnObject { object };
        // Straight into the circle: blocked before the mesh is even asked.
        assert_eq!(
            run_step(&mut app, from, Vec2::new(0.0, 12.0), location),
            NavStep::Blocked
        );
        // Skirting past outside the radius still walks.
        assert!(matches!(
            run_step(&mut app, from, Vec2::new(8.0, 12.0), location),
            NavStep::Moved { .. }
        ));
    }

    /// The same walk under a yawed, X-mirrored instance transform. The mirror
    /// inverts every cross product, so a side test done in world space would
    /// silently flip: this pins that the object path stays in object-local
    /// space.
    #[test]
    fn mirrored_and_yawed_instance_behaves_the_same() {
        let yaw = std::f32::consts::FRAC_PI_4;
        let (mut app, object) = app_with_deck(100.0, yaw, true);

        // Walk towards the deck centre from just inside a passable border: must
        // stay on the deck regardless of the instance's orientation.
        let step = run_step(
            &mut app,
            Vec3::new(0.0, 100.0, 0.0),
            Vec2::new(1.0, 1.0),
            NavLocation::OnObject { object },
        );
        match step {
            NavStep::Moved { location, .. } => {
                assert_eq!(location, NavLocation::OnObject { object })
            }
            other => panic!("expected to stay on the deck, got {other:?}"),
        }
    }

    /// A region whose terrain is flat at `height`, spawned at the world origin.
    /// Its footprint is world x in [-1920, 0], z in [0, 1920] (see `to_local`).
    pub fn spawn_flat_terrain(app: &mut App, height: f32) -> Entity {
        spawn_flat_terrain_with_plane(app, height, None)
    }

    /// Same region, optionally covered by one plane type at one plane height.
    fn spawn_flat_terrain_with_plane(
        app: &mut App,
        height: f32,
        plane: Option<(crate::assets::nvm::plane_type::PlaneType, f32)>,
    ) -> Entity {
        use crate::assets::nvm::height_map::HeightMap;
        use crate::assets::nvm::nav_cell_quad::{
            NavCellQuad, NavCellQuadList, ObjectIndices, Rect,
        };
        use crate::assets::nvm::plane_height_map::PlaneHeightMap;
        use crate::assets::nvm::plane_type_map::PlaneTypeMap;

        let nav = JMXVNVM {
            object_list: Default::default(),
            // Cells tile the region without overlapping, stored open-first:
            // two open strips either side of a solid one over local x
            // 1000..1200 — a wall footprint with no blocked edge fencing it.
            quad_cell_list: NavCellQuadList {
                items: vec![
                    NavCellQuad {
                        rectangle: Rect {
                            min: Vec2::ZERO,
                            max: Vec2::new(1000.0, REGION_SIZE),
                        },
                        object_indices: ObjectIndices(Vec::new()),
                    },
                    NavCellQuad {
                        rectangle: Rect {
                            min: Vec2::new(1200.0, 0.0),
                            max: Vec2::splat(REGION_SIZE),
                        },
                        object_indices: ObjectIndices(Vec::new()),
                    },
                    NavCellQuad {
                        rectangle: Rect {
                            min: Vec2::new(1000.0, 0.0),
                            max: Vec2::new(1200.0, REGION_SIZE),
                        },
                        object_indices: ObjectIndices(Vec::new()),
                    },
                ],
                open_cell_count: 2,
            },
            global_edge_list: Default::default(),
            internal_edge_list: Default::default(),
            tile_map: Default::default(),
            height_map: HeightMap::flat(height),
            plane_type_map: PlaneTypeMap(
                plane
                    .iter()
                    .map(|(kind, _)| kind.clone())
                    .cycle()
                    .take(36)
                    .collect(),
            ),
            plane_height_map: PlaneHeightMap(
                plane.iter().map(|(_, h)| *h).cycle().take(36).collect(),
            ),
            blocked_edges: None,
        };
        let handle = app.world_mut().resource_mut::<Assets<NvmAsset>>().add(nav);
        app.world_mut()
            .spawn((TerrainNavMeshData(handle), GlobalTransform::IDENTITY))
            .id()
    }

    /// The meadow before Jangan's south gate: at (1200, 600) in region 24744 the
    /// land is at -29.89, under a plane of water at -20.
    #[test]
    fn water_keeps_nobody_out() {
        use crate::assets::nvm::plane_type::PlaneType;

        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();
        spawn_flat_terrain_with_plane(&mut app, -29.89, Some((PlaneType::Water, -20.0)));

        let from = Vec3::new(-500.0, -29.89, 500.0);
        let to = Vec2::new(-540.0, 500.0);
        let step = run_step(&mut app, from, to, NavLocation::Unresolved);
        let NavStep::Moved { position, location } = step else {
            panic!("{step:?}")
        };
        assert!(position.distance(from.with_x(-540.0)) < 0.01, "{position}");
        assert_eq!(location, NavLocation::Terrain);
    }

    /// Solid ground stops a mover even with no blocked edge fencing it off.
    ///
    /// Blocked edges are supposed to bound solid regions, but their coverage
    /// can't be relied on — this is how movers walked into walls whose edges
    /// didn't catch them. The cells are the authoritative signal: every tile
    /// the data flags blocked belongs to a cell past `open_cell_count`.
    #[test]
    fn a_closed_terrain_cell_stops_the_mover() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();
        spawn_flat_terrain(&mut app, 0.0);

        // The solid cell spans local x 1000..1200; local x is measured back
        // from the region origin (world x = -local x here), so it covers world
        // x -1200..-1000.
        let from = Vec3::new(-980.0, 0.0, 500.0);
        assert_eq!(
            run_step(
                &mut app,
                from,
                Vec2::new(-1020.0, 500.0),
                NavLocation::Terrain
            ),
            NavStep::Blocked,
            "stepping into a closed cell must be refused"
        );

        // Stepping the other way, staying in the open cell, is fine.
        assert!(matches!(
            run_step(
                &mut app,
                from,
                Vec2::new(-940.0, 500.0),
                NavLocation::Terrain
            ),
            NavStep::Moved {
                location: NavLocation::Terrain,
                ..
            }
        ));
    }

    /// An object surface below the terrain captures the mover: the object wins
    /// whenever one resolves, and the terrain is only the fallback.
    ///
    /// This test asserted the opposite until the height competition was
    /// removed. `prefer_height` took the *higher* surface, which meant any
    /// object authored below the ground it meets was unreachable — bridge decks
    /// sitting a few units under their own abutment among them, which is the
    /// bug that forced the change.
    ///
    /// The cost is real and deliberate: a tree or building whose nav mesh sits
    /// under walkable ground now drags a mover down onto it. The only thing
    /// bounding that is [`STAND_TOLERANCE`] — the object's surface has to be
    /// within 20 units of the feet to be a candidate at all. If buried meshes
    /// turn out to capture movers in practice, the fix is a better membership
    /// signal (cell adjacency), not a height comparison: height cannot tell a
    /// sunken bridge deck from a buried tree.
    #[test]
    fn an_object_below_the_terrain_captures_the_mover() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();

        spawn_flat_terrain(&mut app, 100.0);

        // A deck 15 units below the ground, inside STAND_TOLERANCE (20).
        let handle = app
            .world_mut()
            .resource_mut::<Assets<BmsAsset>>()
            .add(deck_bms(false));
        let object = app
            .world_mut()
            .spawn((
                ObjectNavMesh(vec![handle]),
                GlobalTransform::from(Transform::from_matrix(
                    Mat4::from_scale_rotation_translation(
                        Vec3::new(-1.0, 1.0, 1.0),
                        Quat::IDENTITY,
                        Vec3::new(-100.0, 85.0, 100.0),
                    ),
                )),
            ))
            .id();

        let from = Vec3::new(-100.0, 100.0, 100.0);
        match run_step(
            &mut app,
            from,
            Vec2::new(-105.0, 100.0),
            NavLocation::Terrain,
        ) {
            NavStep::Moved { position, location } => {
                assert_eq!(location, NavLocation::OnObject { object });
                assert!(
                    (position.y - 85.0).abs() < 1e-3,
                    "expected to stand on the deck at y=85, got {}",
                    position.y
                );
            }
            other => panic!("expected to land on the deck, got {other:?}"),
        }
    }

    /// The converse: a deck *above* the terrain but within stepping range still
    /// captures the mover, so ramps and stair treads keep working.
    #[test]
    fn a_steppable_object_above_the_terrain_still_captures_the_mover() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();

        spawn_flat_terrain(&mut app, 100.0);

        let handle = app
            .world_mut()
            .resource_mut::<Assets<BmsAsset>>()
            .add(deck_bms(false));
        let object = app
            .world_mut()
            .spawn((
                ObjectNavMesh(vec![handle]),
                GlobalTransform::from(Transform::from_matrix(
                    Mat4::from_scale_rotation_translation(
                        Vec3::new(-1.0, 1.0, 1.0),
                        Quat::IDENTITY,
                        Vec3::new(-100.0, 110.0, 100.0),
                    ),
                )),
            ))
            .id();

        let from = Vec3::new(-100.0, 100.0, 100.0);
        match run_step(
            &mut app,
            from,
            Vec2::new(-105.0, 100.0),
            NavLocation::Terrain,
        ) {
            NavStep::Moved { position, location } => {
                assert_eq!(location, NavLocation::OnObject { object });
                assert!((position.y - 110.0).abs() < 1e-3, "got {}", position.y);
            }
            other => panic!("expected to step up onto the deck, got {other:?}"),
        }
    }

    /// A building's wall must stop a mover walking on the terrain outside it.
    ///
    /// This is the trap that made "walk into a building and get stuck": the
    /// terrain path tested only terrain edges, so movers passed straight
    /// through the wall, were then resolved onto the building's own nav mesh,
    /// and found that same outline blocking every direction back out.
    #[test]
    fn an_object_wall_blocks_a_mover_on_the_terrain() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();

        // Flat, fully walkable terrain — nothing here blocks on its own.
        spawn_flat_terrain(&mut app, 100.0);

        // A floor at ground level whose local +x border is a wall. Under the
        // mirror that border lands at world x = -120, with the floor spanning
        // world x in [-120, -80].
        let handle = app
            .world_mut()
            .resource_mut::<Assets<BmsAsset>>()
            .add(deck_bms(true));
        app.world_mut().spawn((
            ObjectNavMesh(vec![handle]),
            GlobalTransform::from(Transform::from_matrix(
                Mat4::from_scale_rotation_translation(
                    Vec3::new(-1.0, 1.0, 1.0),
                    Quat::IDENTITY,
                    Vec3::new(-100.0, 100.0, 100.0),
                ),
            )),
        ));

        // Walk from outside (x = -130) towards the wall at x = -120.
        let from = Vec3::new(-130.0, 100.0, 100.0);
        assert_eq!(
            run_step(
                &mut app,
                from,
                Vec2::new(-110.0, 100.0),
                NavLocation::Terrain
            ),
            NavStep::Blocked,
            "the building wall must keep the mover out"
        );

        // ...and walking away from it is still fine.
        assert!(matches!(
            run_step(
                &mut app,
                from,
                Vec2::new(-140.0, 100.0),
                NavLocation::Terrain
            ),
            NavStep::Moved { .. }
        ));
    }

    /// Two decks meet at a seam, and a third overlaps the same XZ area slightly
    /// closer to the mover's feet. Height proximity alone would hand the mover
    /// to the decoy; the coincident outline edge is what identifies the real
    /// continuation. This is the relation `.nvm` LinkEdge encodes, recovered
    /// geometrically.
    #[test]
    fn transfer_prefers_the_object_meeting_the_exited_seam() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();

        let handle = app
            .world_mut()
            .resource_mut::<Assets<BmsAsset>>()
            .add(deck_bms(false));

        // Mirror only, no yaw: a local point (lx, _, lz) lands at world
        // (tx - lx, ty, tz + lz), so a deck at tx spans world x in
        // [tx - 20, tx + 20].
        let place = |x: f32, z: f32, y: f32| {
            GlobalTransform::from(Transform::from_matrix(
                Mat4::from_scale_rotation_translation(
                    Vec3::new(-1.0, 1.0, 1.0),
                    Quat::IDENTITY,
                    Vec3::new(x, y, z),
                ),
            ))
        };

        // The mover walks at y = 100.4, a little above the decks it is on.
        let feet_y = 100.4;

        // Deck A: the mover starts here, spanning world x in [-20, 20].
        let a = app
            .world_mut()
            .spawn((ObjectNavMesh(vec![handle.clone()]), place(0.0, 0.0, 100.0)))
            .id();
        // Deck B: the real continuation, meeting A exactly at world x = -20.
        // Its surface is 0.4 below the feet.
        let b = app
            .world_mut()
            .spawn((
                ObjectNavMesh(vec![handle.clone()]),
                place(-40.0, 0.0, 100.0),
            ))
            .id();
        // Decoy: covers the same destination and sits exactly at the feet, so
        // it wins on height proximity outright — but it is shifted in z, so its
        // outline does not meet A's. Only the seam test can tell them apart.
        let decoy = app
            .world_mut()
            .spawn((ObjectNavMesh(vec![handle]), place(-40.0, 15.0, feet_y)))
            .id();

        // Walk from deck A across the shared border towards world -x.
        let step = run_step(
            &mut app,
            Vec3::new(0.0, feet_y, 0.0),
            Vec2::new(-25.0, 0.0),
            NavLocation::OnObject { object: a },
        );

        match step {
            NavStep::Moved { location, .. } => {
                assert_eq!(
                    location,
                    NavLocation::OnObject { object: b },
                    "expected the seam-matching deck, not the nearer decoy {decoy:?}"
                );
            }
            other => panic!("expected a transfer onto the next deck, got {other:?}"),
        }
    }

    /// A Global outline edge is a portal to another object. With nothing on
    /// the far side it is a wall — the mover must not drop off the end of a
    /// span — and with a neighbour meeting the seam the mover crosses onto it.
    #[test]
    fn a_global_edge_is_a_wall_until_a_neighbour_meets_it() {
        const GLOBAL: u8 = 8;
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();

        // Mirror only, no yaw: the deck's local +x border lands at world
        // x = tx - 20.
        let place = |x: f32| {
            GlobalTransform::from(Transform::from_matrix(
                Mat4::from_scale_rotation_translation(
                    Vec3::new(-1.0, 1.0, 1.0),
                    Quat::IDENTITY,
                    Vec3::new(x, 0.0, 0.0),
                ),
            ))
        };
        let global_side = app
            .world_mut()
            .resource_mut::<Assets<BmsAsset>>()
            .add(deck_bms_with_side(GLOBAL));
        let deck = app
            .world_mut()
            .spawn((ObjectNavMesh(vec![global_side.clone()]), place(0.0)))
            .id();

        let from = Vec3::new(-15.0, 0.0, 0.0);
        let across = Vec2::new(-25.0, 0.0);
        let on_deck = NavLocation::OnObject { object: deck };
        assert_eq!(
            run_step(&mut app, from, across, on_deck),
            NavStep::Blocked,
            "a Global edge with nothing beyond it must hold the mover"
        );

        // The next span, spanning world x in [-60, -20]: its local -x border
        // lands on world x = -20, meeting the first deck's Global edge.
        let next = app
            .world_mut()
            .spawn((ObjectNavMesh(vec![global_side]), place(-40.0)))
            .id();
        match run_step(&mut app, from, across, on_deck) {
            NavStep::Moved { location, .. } => {
                assert_eq!(location, NavLocation::OnObject { object: next });
            }
            other => panic!("expected to cross onto the next span, got {other:?}"),
        }
    }

    /// Terrain plus one deck placed with the real mirror transform, spanning
    /// world x in [-120, -80] at `deck_y`. Movers approach from x = -130, so a
    /// step to x = -110 crosses the deck's outline at x = -120.
    fn app_with_terrain_and_deck(terrain_y: f32, deck_y: f32) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();
        spawn_flat_terrain(&mut app, terrain_y);

        let handle = app
            .world_mut()
            .resource_mut::<Assets<BmsAsset>>()
            .add(deck_bms(false));
        let object = app
            .world_mut()
            .spawn((
                ObjectNavMesh(vec![handle]),
                GlobalTransform::from(Transform::from_matrix(
                    Mat4::from_scale_rotation_translation(
                        Vec3::new(-1.0, 1.0, 1.0),
                        Quat::IDENTITY,
                        Vec3::new(-100.0, deck_y, 100.0),
                    ),
                )),
            ))
            .id();

        (app, object)
    }

    /// Walking across a deck's outline boards it even when the deck sits
    /// further above the feet than [`STAND_TOLERANCE`].
    ///
    /// The bridge report: entry used to be decided only by height proximity,
    /// so a deck 25 units up was never even a candidate and the mover kept
    /// walking on the terrain underneath.
    #[test]
    fn crossing_an_outline_boards_a_deck_beyond_stand_tolerance() {
        let (mut app, object) = app_with_terrain_and_deck(100.0, 125.0);

        match run_step(
            &mut app,
            Vec3::new(-130.0, 100.0, 100.0),
            Vec2::new(-110.0, 100.0),
            NavLocation::Terrain,
        ) {
            NavStep::Moved { position, location } => {
                assert_eq!(location, NavLocation::OnObject { object });
                assert!((position.y - 125.0).abs() < 1e-3, "got {}", position.y);
            }
            other => panic!("expected to board the deck, got {other:?}"),
        }
    }

    /// The body of a gate has the mesh and is a child of the gate. Whoever stands in a shut
    /// one may leave it.
    #[test]
    fn a_shut_gate_keeps_people_out_and_not_in() {
        let outside = Vec3::new(-130.0, 100.0, 100.0);
        let inside = Vec3::new(-110.0, 100.0, 100.0);
        for state in [0, STRUCTURE_OPEN] {
            let (mut app, object) = app_with_terrain_and_deck(100.0, 100.0);
            let gate = SiegeStructure::new(46, state, StructureKind::Gate);
            let gate = app.world_mut().spawn(gate).id();
            app.world_mut().entity_mut(object).insert(ChildOf(gate));

            let entered = run_step(&mut app, outside, inside.xz(), NavLocation::Terrain);
            assert_eq!(matches!(entered, NavStep::Blocked), state == 0);
            let on_it = NavLocation::OnObject { object };
            let left = run_step(&mut app, inside, outside.xz(), on_it);
            assert!(matches!(left, NavStep::Moved { .. }));
        }
    }

    /// The body of a door is there only while it is shut.
    #[test]
    fn the_body_of_a_door_keeps_people_out() {
        let (mut app, object) = app_with_terrain_and_deck(100.0, 100.0);
        let (zone, is_open) = (236, false);
        let door = app.world_mut().spawn(Door { zone, is_open }).id();
        app.world_mut().entity_mut(object).insert(ChildOf(door));

        let outside = Vec3::new(-130.0, 100.0, 100.0);
        let inside = Vec2::new(-110.0, 100.0);
        let entered = run_step(&mut app, outside, inside, NavLocation::Terrain);
        assert!(matches!(entered, NavStep::Blocked));
    }

    /// The floor of a ship has its doors as zones of its own mesh.
    #[test]
    fn a_shut_place_keeps_people_out_of_its_zone() {
        for (place, is_shut) in [("POS_DOOR_1", false), ("POS_DOOR_2", true)] {
            let (mut app, object) = app_with_terrain_and_deck(100.0, 100.0);
            let mut deck = deck_bms(false);
            let mesh = deck.navmesh.as_mut().unwrap();
            mesh.events = ["pos_door_1_r000", "pos_door_2_r090"]
                .map(str::to_owned)
                .into();
            for cell in &mut mesh.cells {
                cell.event_zone = Some(0x41);
            }
            let mut meshes = app.world_mut().resource_mut::<Assets<BmsAsset>>();
            let deck = ObjectNavMesh(vec![meshes.add(deck)]);
            app.world_mut().entity_mut(object).insert(deck);
            app.world_mut().spawn(ShutPlace(place.to_owned()));

            let outside = Vec3::new(-130.0, 100.0, 100.0);
            let inside = Vec2::new(-110.0, 100.0);
            let entered = run_step(&mut app, outside, inside, NavLocation::Terrain);
            assert_eq!(matches!(entered, NavStep::Blocked), is_shut);
        }
    }

    /// A deck authored just *below* the ground it meets still wins once the
    /// mover crosses its outline. `prefer_height` would hand this to the
    /// terrain — it prefers the higher surface — and the mover would ride the
    /// terrain down instead of following the deck.
    #[test]
    fn crossing_an_outline_beats_terrain_sitting_slightly_higher() {
        let (mut app, object) = app_with_terrain_and_deck(100.0, 99.5);

        match run_step(
            &mut app,
            Vec3::new(-130.0, 100.0, 100.0),
            Vec2::new(-110.0, 100.0),
            NavLocation::Terrain,
        ) {
            NavStep::Moved { position, location } => {
                assert_eq!(location, NavLocation::OnObject { object });
                assert!((position.y - 99.5).abs() < 1e-3, "got {}", position.y);
            }
            other => panic!("expected to board the deck, got {other:?}"),
        }
    }

    /// A deck sunk well below the terrain it meets is still boarded when the
    /// mover crosses its outline.
    ///
    /// `prefer_height` takes the *higher* surface, so the terrain used to win
    /// this outright no matter how the mover got there — a bridge whose deck is
    /// authored a few units under its own abutment could never be stepped onto,
    /// and the mover walked down the terrain under it instead. Crossing the
    /// outline is the membership test; height only reads off the surface.
    #[test]
    fn crossing_an_outline_boards_a_deck_sunk_below_the_terrain() {
        // 50 below the ground: past both STAND_TOLERANCE and MAX_STEP_UP, so
        // neither the old candidacy gate nor the old step-up gate would let the
        // mover on. Still within OBJECT_BLOCK_Y_BAND, so the outline is a door.
        let (mut app, object) = app_with_terrain_and_deck(100.0, 50.0);

        match run_step(
            &mut app,
            Vec3::new(-130.0, 100.0, 100.0),
            Vec2::new(-110.0, 100.0),
            NavLocation::Terrain,
        ) {
            NavStep::Moved { position, location } => {
                assert_eq!(location, NavLocation::OnObject { object });
                assert!((position.y - 50.0).abs() < 1e-3, "got {}", position.y);
            }
            other => panic!("expected to board the sunken deck, got {other:?}"),
        }
    }

    /// Passing under an overhead deck must not capture the mover: its outline
    /// is crossed in XZ, but it is a storey up, not a door.
    ///
    /// This is the guard that replaced the `MAX_STEP_UP` gate on the entry
    /// path — the storey filter on the outline edge, not a height comparison.
    #[test]
    fn crossing_under_an_overhead_deck_stays_on_the_terrain() {
        let (mut app, _) = app_with_terrain_and_deck(100.0, 250.0);

        match run_step(
            &mut app,
            Vec3::new(-130.0, 100.0, 100.0),
            Vec2::new(-110.0, 100.0),
            NavLocation::Terrain,
        ) {
            NavStep::Moved { position, location } => {
                assert_eq!(location, NavLocation::Terrain);
                assert!((position.y - 100.0).abs() < 1e-3, "got {}", position.y);
            }
            other => panic!("expected to keep walking underneath, got {other:?}"),
        }
    }

    /// Walking off a deck lands on the terrain and stays there. The outline
    /// edge crossed on the way out is the same one crossed on the way in, so
    /// without excluding the object being left the mover would re-board it
    /// every step and never get off.
    #[test]
    fn leaving_a_deck_does_not_immediately_re_enter_it() {
        let (mut app, object) = app_with_terrain_and_deck(100.0, 100.0);

        // Start on the deck at world x = -110 and walk out past its x = -120
        // border onto the ground.
        match run_step(
            &mut app,
            Vec3::new(-110.0, 100.0, 100.0),
            Vec2::new(-130.0, 100.0),
            NavLocation::OnObject { object },
        ) {
            NavStep::Moved { location, .. } => {
                assert_eq!(location, NavLocation::Terrain);
            }
            other => panic!("expected to step off onto the terrain, got {other:?}"),
        }
    }

    /// A deck whose walkable nav mesh reaches well past the visual mesh box is
    /// still found by every nav query.
    ///
    /// `JMXVBMS::bounding_box` is the *visual* mesh's AABB, read from the file
    /// header; a map object's nav mesh routinely extends past its drawn
    /// geometry (a bridge deck reaches beyond its planks). The queries used to
    /// cull nav triangles against the visual box, so a mover standing over nav
    /// ground that lay outside it was rejected before a single triangle was
    /// tested — `resolve_location` returned `Terrain` on a bridge, and the
    /// mover stood at terrain height inside the deck. Culling against
    /// [`BmsNavMesh::bounds`] fixes it. Observed on `cj_bridgetree`, whose nav
    /// mesh is ~345 units wide in X where its visual box is ~30.
    #[test]
    fn nav_mesh_reaching_past_the_visual_box_is_still_found() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<NvmAsset>()
        .init_asset::<BmsAsset>();

        // The deck's nav mesh spans local XZ [-20, 20], but the visual box is a
        // 2x2 sliver at the origin — far smaller than the walkable area, as on
        // the real bridge. The old cull would reject everything beyond it.
        let mut bms = deck_bms(false);
        bms.bounding_box = (Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 1.0));
        let handle = app.world_mut().resource_mut::<Assets<BmsAsset>>().add(bms);
        let object = app
            .world_mut()
            .spawn((
                ObjectNavMesh(vec![handle]),
                GlobalTransform::from(Transform::from_xyz(0.0, 100.0, 0.0)),
            ))
            .id();

        // Stand at local (15, 15): inside the nav mesh, well outside the visual
        // box. This is the point the old cull dropped.
        let here = Vec3::new(15.0, 100.0, 15.0);
        assert_eq!(
            run_resolve(&mut app, here),
            NavLocation::OnObject { object },
            "a position over the deck's nav mesh but outside its visual box \
             must resolve onto the deck, not fall through to the terrain",
        );
    }
}
