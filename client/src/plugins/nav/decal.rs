use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

use super::ring::{lay_ring, spawn_ring, Ring};
use super::way::{end_way, go_on, SetOut, WayAround};
use crate::core::hands::hands_are_free;
use crate::plugins::cues::Cue;
use crate::plugins::cursor::interactions::entity_select::HoveredEntity;
use crate::plugins::cursor::{pointer_over_ui, Carried, GameCursorCamera};
use crate::plugins::hud::death::player_is_dead;
use crate::plugins::nav::NavMeshRaycast;
use crate::plugins::player::motion_lock::MoveOrders;
use crate::plugins::player::{ahead, Player};
use crate::scenes::SceneState;

/// Quads per side of a decal grid. The nav height map samples every 20 units,
/// so even a large decal stays smooth at this resolution.
const DECAL_RESOLUTION: usize = 16;
/// Lift above the nav mesh surface to avoid z-fighting with the terrain.
pub const DECAL_LIFT: f32 = 0.3;
/// How far a decal's target must move before the decal follows — draping
/// re-projects the whole vertex grid on every transform write, so don't chase
/// sub-unit jitter of a standing target.
pub const FOLLOW_EPSILON: f32 = 0.25;

pub struct NavMeshDecalPlugin;

impl Plugin for NavMeshDecalPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<super::NavObjectGrid>()
            .init_resource::<Ring>()
            .add_message::<Cue>()
            .init_resource::<WayAround>()
            // PostUpdate: needs this frame's propagated GlobalTransforms.
            .add_systems(
                PostUpdate,
                super::index::rebuild_nav_object_grid
                    .after(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(Startup, spawn_ring)
            .add_systems(
                OnExit(SceneState::GameWorld),
                |mut ring: ResMut<Ring>, mut way: ResMut<WayAround>| {
                    *ring = Ring::Nowhere;
                    way.end();
                },
            )
            // Chained so draping sees the transform written this frame, not last
            // frame's — otherwise the heights would lag one click behind.
            .add_systems(
                Update,
                (
                    // Don't move while the player is dead (#142 input lock) or while
                    // its hands are busy.
                    place_decal_on_click
                        .run_if(not(player_is_dead))
                        .run_if(hands_are_free),
                    (end_way, go_on)
                        .chain()
                        .run_if(in_state(SceneState::GameWorld)),
                    lay_ring,
                    drape_decals,
                )
                    .chain(),
            );
    }
}

/// A textured `size` x `size` quad grid whose vertices are re-draped onto the
/// walkable nav mesh surface (terrain height field or object nav meshes like
/// bridge decks) around the entity's translation every frame, so the texture
/// deforms with the surface like a projected decal.
///
/// Spawn one with [`decal_mesh`] as its `Mesh3d`; `drape_decals` does the rest.
/// The entity must be top-level (draping reads its `Transform` directly).
#[derive(Component)]
pub struct NavMeshDecal {
    pub size: f32,
}

/// On left click, sends the player to the cursor's nav mesh contact point, around what stands
/// in between, and lays the ring there. A click where nobody can stand only has a sound. One
/// into the sky, or where no land is loaded, sends the player that way, and the ring is gone.
fn place_decal_on_click(
    buttons: Res<ButtonInput<MouseButton>>,
    cursor_cameras: Query<&GameCursorCamera>,
    (hovered, hover_map, ui_nodes): (Res<HoveredEntity>, Res<HoverMap>, Query<(), With<Node>>),
    nav_raycast: NavMeshRaycast,
    carried: Query<(), With<Carried>>,
    mut put_down: RemovedComponents<Carried>,
    (mut move_orders, mut set_out): (MoveOrders, SetOut),
    players: Query<&Transform, With<Player>>,
    mut ring: ResMut<Ring>,
    mut cues: MessageWriter<Cue>,
    mut began_taken: Local<bool>,
) {
    // The window it came from may have put it down before this system ran.
    let carrying = put_down.read().count() > 0 || !carried.is_empty();
    let taken = carrying || hovered.0.is_some() || pointer_over_ui(hover_map, ui_nodes);
    if !clicked_ground(&buttons, taken, &mut began_taken) {
        return;
    }

    let mut rays = cursor_cameras.iter().filter_map(|camera| camera.cursor_ray);
    let Some(ray) = rays.next() else {
        return;
    };
    let Some(hit) = nav_raycast.cast(&ray) else {
        if let Ok(player) = players.single() {
            set_out.way.end();
            move_orders.go_to(ahead(player.translation, *ray.direction));
            *ring = Ring::Nowhere;
        }
        return;
    };
    if !hit.is_walkable() {
        cues.write(Cue::NoWay);
        return;
    }

    // Whether it's applied locally (sandbox) or sent to the server (in-game) is
    // decided downstream. The ring moves mid-cast as well, so the player sees
    // the click was taken.
    move_orders.go_to(set_out.to(hit.point, &nav_raycast));
    *ring = Ring::Goal(hit.point);
}

/// Whether a left click on the ground ends this frame. `taken` says that the cursor is on an
/// entity, which the click selects or attacks, or on a window, or carries something, which it
/// puts down.
///
/// An attack reacts to the press and walking to the release (same edge as
/// cursor/interactions/terrain.rs), so what the press was taken for counts as well: a cursor
/// that slipped off the monster must not walk away from the attack, and a box that closed on
/// the click must not leave the click to the ground under it.
fn clicked_ground(buttons: &ButtonInput<MouseButton>, taken: bool, began_taken: &mut bool) -> bool {
    if buttons.just_pressed(MouseButton::Left) {
        *began_taken = taken;
    }
    buttons.just_released(MouseButton::Left) && !std::mem::take(began_taken) && !taken
}

/// Re-drapes a decal's grid onto the walkable surface around it whenever the
/// decal moves. The decal center's height picks between stacked surfaces, so a
/// decal placed on a bridge deck follows the deck while one placed below follows
/// the ground. The grid's resolution is read back from its vertex count, so each
/// decal keeps the one [`decal_grid`] built it with.
///
/// Gated on `Changed<Transform>`: the walkable surface is static, so a decal
/// that hasn't moved re-projects to the exact same vertices — draping it
/// every frame was ~8 ms of wasted nav raycasts (one per grid vertex) while the
/// move-target circle sat still. `place_decal_on_click` is chained before this
/// and writes the transform on the click frame, so the drape still lands the
/// same frame the decal is placed.
fn drape_decals(
    decals: Query<(&NavMeshDecal, &Transform, &Visibility, &Mesh3d), Changed<Transform>>,
    mut meshes: ResMut<Assets<Mesh>>,
    nav_raycast: NavMeshRaycast,
) {
    for (decal, transform, visibility, mesh3d) in decals.iter() {
        if *visibility == Visibility::Hidden {
            continue;
        }
        let Some(mut mesh) = meshes.get_mut(&mesh3d.0) else {
            continue;
        };

        let center = transform.translation;
        let quads = mesh.count_vertices().isqrt() - 1;
        let step = decal.size / quads as f32;
        let half = decal.size / 2.0;

        // Resolve the surface once, at the centre, and drape every vertex
        // against it. Per-vertex resolution would let vertices either side of a
        // deck edge pick different surfaces and tear the decal in half; this
        // way the decal belongs to whatever the centre sits on, and vertices
        // that overhang fall back to the terrain.
        let center_location = nav_raycast.resolve_location(center);

        let mut positions = Vec::with_capacity((quads + 1) * (quads + 1));
        for gz in 0..=quads {
            for gx in 0..=quads {
                let local_x = gx as f32 * step - half;
                let local_z = gz as f32 * step - half;
                let world_y = nav_raycast
                    .ground(
                        Vec2::new(center.x + local_x, center.z + local_z),
                        center.y,
                        center_location,
                    )
                    .map_or(center.y, |(height, _)| height);
                positions.push([local_x, world_y + DECAL_LIFT - center.y, local_z]);
            }
        }
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    }
}

/// Flat `DECAL_RESOLUTION`² quad grid, see [`decal_grid`].
pub fn decal_mesh() -> Mesh {
    decal_grid(DECAL_RESOLUTION)
}

/// Flat `quads`² quad grid with UVs spanning the full texture; positions are
/// overwritten by `drape_decals` whenever the decal moves.
pub fn decal_grid(quads: usize) -> Mesh {
    let verts_per_side = quads + 1;
    let mut positions = Vec::with_capacity(verts_per_side * verts_per_side);
    let mut uvs = Vec::with_capacity(verts_per_side * verts_per_side);
    for gz in 0..verts_per_side {
        for gx in 0..verts_per_side {
            positions.push([0.0_f32, 0.0, 0.0]);
            uvs.push([gx as f32 / quads as f32, gz as f32 / quads as f32]);
        }
    }

    let mut indices = Vec::with_capacity(quads * quads * 6);
    for gz in 0..quads as u32 {
        for gx in 0..quads as u32 {
            let i = gz * verts_per_side as u32 + gx;
            let below = i + verts_per_side as u32;
            indices.extend_from_slice(&[i, below, i + 1, i + 1, below, below + 1]);
        }
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        // MAIN_WORLD keeps the CPU copy so positions can be rewritten each frame.
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        vec![[0.0_f32, 1.0, 0.0]; verts_per_side * verts_per_side],
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

#[cfg(test)]
mod tests {
    use bevy::mesh::VertexAttributeValues;
    use bevy::picking::backend::HitData;
    use bevy::picking::pointer::PointerId;

    use super::*;
    use crate::plugins::nav::raycast::tests::app_with_deck;
    use crate::plugins::player::PlayerMoveOrder;

    /// Where a click along `ray` sends the player, who is 40 off to the side. If it is
    /// `on_window`, it closes one.
    fn click(ray: Ray3d, on_window: bool) -> Vec<Vec3> {
        let (mut app, _) = app_with_deck(0.0, 0.0, false);
        app.add_message::<PlayerMoveOrder>()
            .add_message::<Cue>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<HoverMap>()
            .init_resource::<HoveredEntity>()
            .init_resource::<Ring>()
            .init_resource::<WayAround>()
            .init_resource::<Time>()
            .add_systems(Update, place_decal_on_click);
        let world = app.world_mut();
        world.spawn((Player, Transform::from_xyz(40.0, 0.0, 0.0)));
        let cursor_ray = Some(ray);
        world.spawn(GameCursorCamera { cursor_ray });
        let window = world.spawn(Node::default()).id();
        let hits = on_window.then(|| (window, HitData::new(window, 0.0, None, None)));
        let mut hover = world.resource_mut::<HoverMap>();
        hover.insert(PointerId::Mouse, hits.into_iter().collect());
        let mut buttons = world.resource_mut::<ButtonInput<MouseButton>>();
        buttons.press(MouseButton::Left);
        app.update();
        let world = app.world_mut();
        world.despawn(window);
        let mut buttons = world.resource_mut::<ButtonInput<MouseButton>>();
        buttons.clear();
        buttons.release(MouseButton::Left);
        app.update();
        let mut orders = app.world_mut().resource_mut::<Messages<PlayerMoveOrder>>();
        orders.drain().map(|order| order.0).collect()
    }

    #[test]
    fn a_click_that_closes_a_window_is_no_step() {
        let ground = Ray3d::new(Vec3::new(5.0, 10.0, 3.0), Dir3::NEG_Y);
        assert_eq!(click(ground, false).len(), 1);
        assert!(click(ground, true).is_empty());
    }

    #[test]
    fn a_click_into_the_sky_leads_that_way() {
        let up = Dir3::new(Vec3::new(0.0, 1.0, -1.0)).unwrap();
        let sky = Ray3d::new(Vec3::new(5.0, 10.0, 3.0), up);
        let [goal] = click(sky, false)[..] else {
            panic!("one order");
        };
        let that_way = ahead(Vec3::X * 40.0, Vec3::NEG_Z);
        assert!(goal.distance(that_way) < 1.0, "{goal}");
    }

    #[test]
    fn a_click_on_an_entity_or_with_something_carried_is_no_step() {
        for (pressed, released, step) in [
            (false, false, true),
            (true, false, false),
            (false, true, false),
            (true, true, false),
        ] {
            let mut buttons = ButtonInput::default();
            let mut began_taken = false;
            buttons.press(MouseButton::Left);
            assert!(!clicked_ground(&buttons, pressed, &mut began_taken));
            buttons.clear();
            buttons.release(MouseButton::Left);
            assert_eq!(
                clicked_ground(&buttons, released, &mut began_taken),
                step,
                "pressed on something: {pressed}, released on something: {released}"
            );
            assert!(!began_taken, "the next click starts afresh");
        }
    }

    /// A decal built on a coarser grid is draped on that grid, not on the move
    /// circle's: four quads a side are 25 vertices, the outer ones on its edge.
    #[test]
    fn a_coarse_grid_is_draped_on_its_own_resolution() {
        let (mut app, _) = app_with_deck(0.0, 0.0, false);
        app.init_asset::<Mesh>().add_systems(Update, drape_decals);
        let grid = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(decal_grid(4));
        app.world_mut().spawn((
            NavMeshDecal { size: 8.0 },
            Mesh3d(grid.clone()),
            Transform::default(),
            Visibility::Visible,
        ));
        app.update();

        let meshes = app.world().resource::<Assets<Mesh>>();
        let draped = meshes
            .get(&grid)
            .and_then(|mesh| mesh.attribute(Mesh::ATTRIBUTE_POSITION));
        let Some(VertexAttributeValues::Float32x3(positions)) = draped else {
            panic!("the grid was draped");
        };
        assert_eq!(positions.len(), 25);
        assert_eq!((positions[0][0], positions[24][2]), (-4.0, 4.0));
    }
}
