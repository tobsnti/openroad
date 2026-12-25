//! What the game does about an error that no system and no command handled.
//!
//! Bevy's own answer to nearly all of them is a panic. Here the common one is a
//! command for an entity that left in the same frame: the server takes a
//! character away while a system marks it. That is no reason to end a game.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use bevy::ecs::error::{BevyError, ErrorContext};
use bevy::prelude::*;

/// The places already named in the log. A system that fails, fails every frame.
static NAMED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Logs the first error of each place and goes on. A panic stays a panic.
///
/// Only the game itself uses this. The tests and the headless netcheck, which
/// the regression drives, end at the first error.
pub fn log_and_go_on(mut error: BevyError, ctx: ErrorContext) {
    if let Some(payload) = error.take_payload() {
        std::panic::resume_unwind(payload);
    }
    let place = ctx.to_string();
    let mut named = NAMED.lock().unwrap_or_else(PoisonError::into_inner);
    if !named.contains(&place) {
        error!("{place}: {error}");
        named.insert(place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component)]
    struct Mark;

    #[derive(Resource, Default)]
    struct Frames(u32);

    fn game() -> App {
        let mut app = App::new();
        app.set_error_handler(log_and_go_on);
        app
    }

    #[test]
    fn a_command_for_an_entity_that_left_ends_no_game() {
        fn mark_one_that_leaves(mut commands: Commands) {
            let gone = commands.spawn_empty().id();
            commands.entity(gone).despawn();
            commands.entity(gone).insert(Mark);
        }
        let mut app = game();
        app.init_resource::<Frames>().add_systems(
            Update,
            (mark_one_that_leaves, |mut frames: ResMut<Frames>| {
                frames.0 += 1;
            })
                .chain(),
        );
        app.update();
        app.update();
        assert_eq!(app.world().resource::<Frames>().0, 2);
    }

    #[test]
    #[should_panic(expected = "out of step")]
    fn a_panic_stays_a_panic() {
        let mut app = game();
        app.add_systems(Update, || panic!("out of step"));
        app.update();
    }
}
