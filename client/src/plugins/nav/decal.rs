use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

use crate::plugins::cursor::interactions::entity_select::HoveredEntity;
use crate::plugins::cursor::{pointer_over_ui, Carried, GameCursorCamera};
use crate::plugins::hud::death::player_is_dead;
use crate::plugins::hud::stall::model::is_at_a_stall;
use crate::plugins::nav::NavMeshRaycast;
use crate::plugins::player::motion_lock::MoveOrders;
use crate::plugins::player::{ahead, Player};

/// World-space edge length of the cursor decal.
const CURSOR_DECAL_SIZE: f32 = 16.0;
/// Quads per side of a decal grid. The nav height map samples every 20 units,
/// so even a large decal stays smooth at this resolution.
const DECAL_RESOLUTION: usize = 16;
/// Lift above the nav mesh surface to avoid z-fighting with the terrain.
const DECAL_LIFT: f32 = 0.3;
/// How far a decal's target must move before the decal follows — draping
/// re-projects the whole vertex grid on every transform write, so don't chase
/// sub-unit jitter of a standing target.
pub const FOLLOW_EPSILON: f32 = 0.25;

pub struct NavMeshDecalPlugin;

impl Plugin for NavMeshDecalPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<super::NavObjectGrid>()
            // PostUpdate: needs this frame's propagated GlobalTransforms.
            .add_systems(
                PostUpdate,
                super::index::rebuild_nav_object_grid
                    .after(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(Startup, spawn_cursor_decal)
            // Chained so draping sees the transform written this frame, not last
            // frame's — otherwise the heights would lag one click behind.
            .add_systems(
                Update,
                (
                    // Don't move while the player is dead (#142 input lock) or while
                    // it stands at a stall.
                    place_decal_on_click
                        .run_if(not(player_is_dead))
                        .run_if(not(is_at_a_stall)),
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

/// Marks the decal shown at the last clicked nav mesh point (the move-target
/// circle). Hidden until the first click.
#[derive(Component)]
struct CursorDecal;

fn spawn_cursor_decal(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Name::from("Nav Mesh Cursor Decal"),
        NavMeshDecal {
            size: CURSOR_DECAL_SIZE,
        },
        CursorDecal,
        Mesh3d(meshes.add(decal_mesh())),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color_texture: Some(asset_server.load("media://effect/select_01.ddj")),
            unlit: true,
            // Silkroad effect textures glow on a black background; switch to
            // AlphaMode::Blend if the texture turns out to carry real alpha.
            alpha_mode: AlphaMode::Add,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        // The mesh is rewritten every frame, so its baked Aabb is meaningless.
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

/// On left click, sends the player to the cursor's nav mesh contact point, moves the decal
/// there and shows it. A click where nobody can stand does nothing. One into the sky, or where
/// no land is loaded, sends the player that way and leaves the decal where it was.
fn place_decal_on_click(
    buttons: Res<ButtonInput<MouseButton>>,
    cursor_cameras: Query<&GameCursorCamera>,
    (hovered, hover_map, ui_nodes): (Res<HoveredEntity>, Res<HoverMap>, Query<(), With<Node>>),
    nav_raycast: NavMeshRaycast,
    carried: Query<(), With<Carried>>,
    mut put_down: RemovedComponents<Carried>,
    mut move_orders: MoveOrders,
    players: Query<&Transform, (With<Player>, Without<CursorDecal>)>,
    mut decals: Query<(&mut Transform, &mut Visibility), With<CursorDecal>>,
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
            move_orders.go_to(ahead(player.translation, *ray.direction));
        }
        return;
    };
    if !hit.is_walkable() {
        return;
    }

    // Whether it's applied locally (sandbox) or sent to the server (in-game) is
    // decided downstream. The decal moves mid-cast as well, so the player sees
    // the click was taken.
    move_orders.go_to(hit.point);

    for (mut transform, mut visibility) in decals.iter_mut() {
        transform.translation = hit.point;
        *visibility = Visibility::Visible;
    }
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
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<HoverMap>()
            .init_resource::<HoveredEntity>()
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
