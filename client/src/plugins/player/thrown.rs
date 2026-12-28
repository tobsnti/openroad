//! A body that a hit threw, or that leaps, slides to where that put it.
//!
//! The server tells the place with the hit or the leap alone, not with a walk. So the body goes
//! there in equal parts, as long as its fall plays or its leap takes, and turns nowhere.

use bevy::prelude::*;

use super::PlayerCommands;
use crate::plugins::net::entities::{NeedsGroundSnap, RemoteMovement};

/// A body that slides to `to`, where it is in `left` seconds.
#[derive(Component)]
pub(crate) struct Thrown {
    pub to: Vec3,
    pub left: f32,
}

/// Each body that slides goes on, and walks nowhere.
pub(super) fn slide_thrown(
    mut commands: Commands,
    time: Res<Time>,
    mut player: ResMut<PlayerCommands>,
    mut bodies: Query<(
        Entity,
        &mut Thrown,
        &mut Transform,
        Option<&mut RemoteMovement>,
    )>,
) {
    let passed = time.delta_secs();
    for (body, mut thrown, mut transform, movement) in &mut bodies {
        let there = passed >= thrown.left;
        let part = if there { 1.0 } else { passed / thrown.left };
        transform.translation = transform.translation.lerp(thrown.to, part);
        thrown.left -= passed;
        match movement {
            Some(mut movement) => movement.target = None,
            None => player.stop(),
        }
        if there {
            let mut body = commands.entity(body);
            let server_y = Some(thrown.to.y);
            body.try_remove::<Thrown>()
                .try_insert(NeedsGroundSnap { server_y });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    #[test]
    fn a_thrown_body_slides_in_equal_parts_and_walks_no_more() {
        let mut world = World::new();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_millis(500));
        world.insert_resource(time);
        world.init_resource::<PlayerCommands>();
        let walks = RemoteMovement {
            target: Some(Vec3::Z),
            ..default()
        };
        let thrown = Thrown {
            to: Vec3::X * 20.0,
            left: 1.0,
        };
        let body = world.spawn((Transform::default(), walks, thrown)).id();
        let mut slide = || {
            world.run_system_once(slide_thrown).unwrap();
            let body = world.entity(body);
            let target = body.get::<RemoteMovement>().unwrap().target;
            let x = body.get::<Transform>().unwrap().translation.x;
            (x, target, body.contains::<Thrown>())
        };
        assert_eq!(slide(), (10.0, None, true));
        assert_eq!(slide(), (20.0, None, false));
    }
}
