//! The frame in which the loading picture goes looks in every direction.
//!
//! Bevy builds a render pipeline when a camera first sees a mesh that needs it.
//! The world is already drawn behind the loading picture, but only what stands in
//! front of the camera, so the first turn paid for the rest with a hitch. For one
//! visibility check the player's camera therefore gets a frustum that holds
//! everything. It is the same camera, so the pipelines have the keys the game asks
//! for later. Where pipelines are built within the frame (macOS), the loading
//! picture stands until they are done.

use bevy::camera::primitives::Frustum;
use bevy::camera::visibility::VisibilitySystems;
use bevy::light::SimulationLightSystems;
use bevy::prelude::*;
use bevy::shape::{HalfSpace, ViewFrustum};

use crate::plugins::camera::PlayerCamera;
use crate::scenes::game_scene::{dismiss_loading_overlay_when_ready, GameLoadingOverlay};

/// How far the wide frustum reaches: past anything the world streams in.
const EVERYWHERE: f32 = 1.0e9;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        PostUpdate,
        (
            widen
                .after(dismiss_loading_overlay_when_ready)
                .after(VisibilitySystems::UpdateFrusta)
                .before(VisibilitySystems::CheckVisibility),
            // the lights are sorted into the camera's real frustum
            narrow
                .after(VisibilitySystems::CheckVisibility)
                .before(SimulationLightSystems::AssignLightsToClusters),
        )
            .run_if(any_component_removed::<GameLoadingOverlay>),
    );
}

/// `Frustum::default()` would hold nothing: its planes have no normal.
fn everywhere() -> Frustum {
    let plane = HalfSpace::new(Vec3::X.extend(EVERYWHERE));
    Frustum(ViewFrustum {
        half_spaces: [plane; 6],
    })
}

fn widen(mut cameras: Query<&mut Frustum, With<PlayerCamera>>) {
    for mut frustum in &mut cameras {
        *frustum = everywhere();
    }
}

/// Bevy computes a frustum again only when the camera moves.
fn narrow(mut cameras: Query<(&GlobalTransform, &Projection, &mut Frustum), With<PlayerCamera>>) {
    for (place, projection, mut frustum) in &mut cameras {
        *frustum = projection.compute_frustum(place);
    }
}

#[cfg(test)]
mod tests {
    use bevy::camera::primitives::Aabb;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::math::Affine3A;

    use super::*;

    #[test]
    fn the_wide_look_holds_what_stands_behind_the_camera() {
        let mut world = World::new();
        let camera = world
            .spawn((
                PlayerCamera,
                GlobalTransform::default(),
                Projection::default(),
                Frustum::default(),
            ))
            .id();
        // the camera looks along -Z
        let sees = |world: &World, z: f32| {
            let house = Aabb::from_min_max(Vec3::splat(-1.0), Vec3::splat(1.0));
            let place = Affine3A::from_translation(Vec3::new(0.0, 0.0, z));
            let frustum = world.get::<Frustum>(camera).expect("no frustum");
            frustum.intersects_obb(&house, &place, true, true)
        };

        world.run_system_once(widen).expect("widen failed");
        assert!(sees(&world, -50.0) && sees(&world, 50.0));

        world.run_system_once(narrow).expect("narrow failed");
        assert!(sees(&world, -50.0) && !sees(&world, 50.0));
    }
}
