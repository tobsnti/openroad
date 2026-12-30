//! The Sun's shadow cascades are laid around the character, not the lens.
//!
//! Bevy measures cascade bounds as view depth from the camera
//! (`bevy_light::cascade`), and our camera sits 40 to 400 units behind the
//! character (`CameraRig::distance`, 150 at the start). A reach counted from
//! the lens leaves him outside every cascade at the start zoom (120 against
//! 150), so `graphics.shadows.distance` counts from him: the first cascade ends
//! half of it past him, the last all of it, and both move with the zoom. The
//! near end stays at Bevy's minimum distance, so a camera that a wall pushes in
//! still has him inside the first cascade.
//!
//! The cascade count is the one the Sun was spawned with: changing it on a
//! live light panics in `check_dir_light_mesh_visibility` (issue #207).

use bevy::light::{CascadeShadowConfig, CascadeShadowConfigBuilder};
use bevy::prelude::*;

use crate::plugins::camera::CameraRig;
use crate::plugins::config::ClientConfig;
use crate::plugins::environment::Sun;

/// `count` cascades for a camera `zoom` units from the character, reaching
/// `reach` units past him.
pub fn cascades(count: usize, reach: f32, zoom: f32) -> CascadeShadowConfig {
    // Bevy's builder asserts that the bounds rise.
    let reach = reach.max(1.0);
    CascadeShadowConfigBuilder {
        num_cascades: count,
        first_cascade_far_bound: zoom + reach / 2.0,
        maximum_distance: zoom + reach,
        ..default()
    }
    .build()
}

/// Keeps the Sun's cascades on the zoom and on `graphics.shadows.distance`.
/// Compared by value: the rig's change flag also fires for yaw and pitch.
pub fn follow_the_zoom(
    rig: Res<CameraRig>,
    config: Res<ClientConfig>,
    mut sun: Query<&mut CascadeShadowConfig, With<Sun>>,
) {
    for mut current in &mut sun {
        let wanted = cascades(
            current.bounds.len(),
            config.graphics.shadows.distance,
            rig.distance,
        );
        if current.bounds != wanted.bounds {
            *current = wanted;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped example, as everywhere else in the tree: `ClientConfig` has
    /// no `Default`.
    fn test_config() -> ClientConfig {
        ClientConfig::from_file(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../config.example")
                .to_str()
                .expect("the example path is utf-8"),
        )
        .expect("config.example.yaml matches ClientConfig")
    }

    #[test]
    fn the_character_stands_in_the_first_cascade_at_every_zoom() {
        for zoom in [40.0, 150.0, 400.0] {
            for count in 1..=4 {
                let shadow = cascades(count, 120.0, zoom);
                assert_eq!(shadow.bounds.len(), count);
                assert!(shadow.minimum_distance < zoom && zoom < shadow.bounds[0]);
                assert!((shadow.bounds[count - 1] - (zoom + 120.0)).abs() < 0.01);
            }
        }
    }

    #[test]
    fn the_cascades_follow_the_zoom_and_keep_their_count() {
        let mut app = App::new();
        app.insert_resource(test_config())
            .init_resource::<CameraRig>()
            .add_systems(Update, follow_the_zoom);
        let sun = app.world_mut().spawn((Sun, cascades(2, 120.0, 150.0))).id();

        app.world_mut().resource_mut::<CameraRig>().distance = 400.0;
        app.update();

        let world = app.world();
        let reach = world.resource::<ClientConfig>().graphics.shadows.distance;
        let sun = world
            .get::<CascadeShadowConfig>(sun)
            .expect("the Sun keeps its cascades");
        assert_eq!(sun.bounds, cascades(2, reach, 400.0).bounds);
    }
}
