//! How long the fight that the player is in still lasts, on the left of the minimap: the original's
//! `CIFTimerWnd` [F OpenVSRO, e404152d5].
//!
//! Idea: its file has a picture for each digit. Every second they are changed, and nothing else.

use std::time::Duration;

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use sro_textdata::media_path;

use crate::plugins::hud::layer;
use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::modal_dialog::plate_node;
use crate::scenes::SceneState;

const FILE: &str = "media://resinfo/iftimerwnd.txt";
const SECTION: &str = "Create";

// Its controls, by their `ID`: from the tens of the minutes to the last digit.
const DIGITS: [i32; 4] = [1, 2, 4, 5];
const COLON: i32 = 3;

const SIZE: (f32, f32) = (120.0, 55.0);
/// From the right edge of the screen, which is how wide the minimap is, and from its top.
const RIGHT: f32 = 129.0;
const TOP: f32 = 68.0;

/// The time that is left. `None` out of a fight.
#[derive(Resource, Default)]
pub struct MatchClock(Option<Timer>);

impl MatchClock {
    pub fn start(&mut self, left: Duration) {
        self.0 = Some(Timer::new(left, TimerMode::Once));
    }

    pub fn stop(&mut self) {
        self.0 = None;
    }

    #[cfg(test)]
    pub(crate) fn left(&self) -> Option<Duration> {
        self.0.as_ref().map(Timer::remaining)
    }
}

/// The clock on the screen: its digits, and the seconds that they show.
#[derive(Component)]
struct Face {
    digits: [Entity; 4],
    shown: Option<u64>,
}

fn sync_face(
    clock: Res<MatchClock>,
    faces: Query<Entity, With<Face>>,
    cameras: Query<Entity, With<Camera2d>>,
    mut boxes: MessageBoxes,
) {
    if clock.0.is_none() {
        for face in &faces {
            boxes.commands.entity(face).despawn();
        }
        return;
    }
    if !faces.is_empty() {
        return;
    }
    let is_ours = |id: i32| id == COLON || DIGITS.contains(&id);
    let controls = boxes.controls_in(FILE, SECTION, &DIGITS);
    let (Some(controls), Ok(camera)) = (controls, cameras.single()) else {
        return;
    };
    let place = plate_node((RIGHT, TOP, SIZE.0, SIZE.1));
    let face = boxes.commands.spawn((
        Name::from("Match Clock"),
        Node {
            left: Val::Auto,
            right: place.left,
            ..place
        },
        layer::STANDING,
        UiTargetCamera(camera),
        Pickable::IGNORE,
        DespawnOnExit(SceneState::GameWorld),
    ));
    let face = face.id();
    let drawn = boxes.draw_on(face, &controls, is_ours);
    boxes.commands.entity(face).insert(Face {
        digits: DIGITS.map(|id| drawn.by_id[&id]),
        shown: None,
    });
}

fn run(
    time: Res<Time>,
    mut clock: ResMut<MatchClock>,
    mut faces: Query<&mut Face>,
    mut boxes: MessageBoxes,
) {
    let Some(timer) = &mut clock.0 else {
        return;
    };
    timer.tick(time.delta());
    let left = timer.remaining().as_secs();
    for mut face in &mut faces {
        if face.shown == Some(left) {
            continue;
        }
        face.shown = Some(left);
        let (minutes, seconds) = (left / 60, left % 60);
        let digits = [minutes / 10, minutes % 10, seconds / 10, seconds % 10];
        for (control, digit) in face.digits.into_iter().zip(digits) {
            let picture = media_path(&format!("interface/timer/timer_{digit}.ddj"));
            boxes.picture(control, picture);
        }
    }
}

pub struct MatchClockPlugin;

impl Plugin for MatchClockPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MatchClock>().add_systems(
            Update,
            (sync_face, run)
                .chain()
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::*;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes_in};

    /// The digits on the screen, by the names of their pictures.
    fn shown(app: &mut App) -> Option<String> {
        let mut digits = String::new();
        for id in DIGITS {
            let world = app.world_mut();
            let digit = control(world, id)?;
            let path = world.get::<ImageNode>(digit)?.image.path()?.to_string();
            let path = path.strip_prefix("media://interface/timer/timer_")?;
            digits.push_str(path.strip_suffix(".ddj")?);
        }
        Some(digits)
    }

    fn pass(app: &mut App, seconds: u64) {
        let time = Duration::from_secs(seconds);
        app.world_mut().resource_mut::<Time>().advance_by(time);
        app.update();
    }

    #[test]
    fn the_clock_counts_down_to_nothing_and_goes_with_the_fight() {
        let mut app = box_app();
        app.add_plugins((StatesPlugin, MatchClockPlugin))
            .insert_state(SceneState::GameWorld)
            .init_resource::<Time>();
        let mut clock = app.world_mut().resource_mut::<MatchClock>();
        clock.start(Duration::from_secs(12 * 60 + 34));
        app.update();
        let controls = DIGITS.into_iter().chain([COLON]);
        file_comes_in(&mut app, FILE, SECTION, controls);
        assert_eq!(shown(&mut app).as_deref(), Some("1234"));
        pass(&mut app, 5 * 60 + 29);
        assert_eq!(shown(&mut app).as_deref(), Some("0705"));
        pass(&mut app, 60 * 60);
        assert_eq!(shown(&mut app).as_deref(), Some("0000"));

        app.world_mut().resource_mut::<MatchClock>().stop();
        app.update();
        assert_eq!(shown(&mut app), None);
    }
}
