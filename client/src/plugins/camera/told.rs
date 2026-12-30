//! Where the camera is while a scene of a quest plays, see `features::scene`.

use bevy::prelude::*;

use super::{CameraRig, PlayerCamera};

/// While it is there the camera does not follow the character.
#[derive(Resource, Clone, Copy)]
pub struct CameraTold {
    /// What it looks at.
    pub at: Vec3,
    pub from: CameraRig,
}

pub(super) fn obey(told: Res<CameraTold>, mut cameras: Query<&mut Transform, With<PlayerCamera>>) {
    let eye = told.at + told.from.outward() * told.from.distance;
    for mut camera in &mut cameras {
        *camera = Transform::from_translation(eye).looking_at(told.at, Vec3::Y);
    }
}
