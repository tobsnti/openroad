//! The scenes of the quests (0x3CA2): a little film in the world with the player's character in
//! it, told by a file of the user's own (`sro_formats::scene_script`). The server only says
//! which one begins.
//!
//! Idea: each step goes out as a [`Cue`] when its second has come, and whoever it is meant for
//! does it: the [`camera`], the [`screen`], the [`cast`] or the [`effects`]. [`Over`] tells all
//! of them to put things back. As in the original one cannot skip a scene, and until it is over
//! nobody plays [F OpenVSRO, e404152d5: CGScript].

mod camera;
mod cast;
mod effects;
mod screen;

use std::collections::VecDeque;
use std::path::Path;

use bevy::input::InputSystems;
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use packets::agent::prelude::QuestScene;
use rand::Rng;
use sro_formats::scene_script::{Place, Scene, Step};

use crate::assets::textdata::decode::decode_textdata;
use crate::plugins::assets::sro::MediaArchive;
use crate::plugins::hud::hide_all::Away;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::game_scene::server_position_to_sro;
use crate::scenes::SceneState;

#[derive(Default)]
pub struct ScenePlugin;

impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Cue>()
            .add_plugins((
                camera::plugin,
                screen::plugin,
                cast::plugin,
                effects::plugin,
            ))
            .add_observer(clear)
            .add_systems(
                PreUpdate,
                hands_off
                    .after(InputSystems)
                    .run_if(resource_exists::<Playing>),
            )
            .add_systems(
                Update,
                (begin, play.run_if(resource_exists::<Playing>))
                    .chain()
                    .in_set(Tell)
                    .run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(
                OnExit(SceneState::GameWorld),
                (|mut commands: Commands| commands.trigger(Over { stays: false }))
                    .run_if(resource_exists::<Playing>),
            );
    }
}

/// The cues of a frame are out. Who does them comes after it.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
struct Tell;

/// The scene that plays: what is still to be done, and for how long it has been playing.
#[derive(Resource)]
struct Playing {
    steps: VecDeque<(f32, Step)>,
    seconds: f32,
}

/// What is to be done now.
#[derive(Message)]
struct Cue(Step);

/// The scene is over. `stays`: the player goes on seeing the world from where the camera is.
#[derive(Event)]
struct Over {
    stays: bool,
}

/// It is there for the scene alone.
#[derive(Component, Clone, Copy, Default)]
struct OfScene;

/// A new scene ends the one before.
fn begin(
    mut news: MessageReader<QuestScene>,
    media: Option<Res<MediaArchive>>,
    playing: Option<Res<Playing>>,
    mut commands: Commands,
) {
    let Some(scene) = news.read().last() else {
        return;
    };
    let file = format!("script/q_script/{}.txt", scene.name);
    let Some(text) = media.and_then(|media| media.0.read_file_bytes(Path::new(&file))) else {
        warn!("scene: there is no {file}");
        return;
    };
    let mut random = |end: u32| rand::rng().random_range(0..end);
    let scene = Scene::read(&decode_textdata(&text), &mut random);
    for line in &scene.unread {
        warn!("scene: {file} has a line that nobody here can read: {line}");
    }
    if playing.is_some() {
        commands.trigger(Over { stays: false });
    }
    commands.insert_resource(Playing {
        steps: scene.steps.into(),
        seconds: 0.0,
    });
}

/// What comes after the end is not done any more.
fn play(
    time: Res<Time>,
    mut playing: ResMut<Playing>,
    mut away: ResMut<Away>,
    mut cues: MessageWriter<Cue>,
    mut commands: Commands,
) {
    playing.seconds += time.delta_secs();
    let now = playing.seconds;
    let due = |step: &(f32, Step)| step.0 <= now;
    while playing.steps.front().is_some_and(due) {
        match playing.steps.pop_front() {
            Some((_, Step::End { stays })) => {
                commands.trigger(Over { stays });
                return;
            }
            Some((_, step)) => {
                if matches!(step, Step::Start { .. }) {
                    away.scene = true;
                }
                cues.write(Cue(step));
            }
            None => {}
        }
    }
    if playing.steps.is_empty() {
        commands.trigger(Over { stays: false });
    }
}

fn clear(
    _: On<Over>,
    of_scene: Query<Entity, With<OfScene>>,
    mut away: ResMut<Away>,
    mut commands: Commands,
) {
    commands.remove_resource::<Playing>();
    away.scene = false;
    for entity in &of_scene {
        commands.entity(entity).try_despawn();
    }
}

fn hands_off(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut focus: ResMut<InputFocus>,
) {
    keys.reset_all();
    buttons.reset_all();
    focus.clear();
}

/// Where a point of a region is in the world as it is drawn.
fn here(place: Place, origin: &WorldOrigin) -> Vec3 {
    let Place { region, at } = place;
    origin.to_render(server_position_to_sro(region, at.x, at.y, at.z))
}

/// The path of a file that a scene names, the way everybody else writes it.
fn file_path(file: &str) -> String {
    file.replace('\\', "/").to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn each_step_has_its_time_and_nothing_comes_after_the_end() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<Away>()
            .add_message::<Cue>()
            .add_observer(clear)
            .add_systems(Update, play.run_if(resource_exists::<Playing>));
        let start = Step::Start { alone: false };
        let end = Step::End { stays: false };
        let step = |name: &str| Step::CaptionGone(name.to_owned());
        let steps = [
            (0.0, start.clone()),
            (1.0, step("a")),
            (1.5, step("b")),
            (3.0, end),
            (3.0, step("c")),
        ];
        app.insert_resource(Playing {
            steps: steps.into(),
            seconds: 0.0,
        });
        let prop = app.world_mut().spawn(OfScene).id();
        // The cues of a second, and whether the scene plays on and the windows are away.
        let mut second = || {
            let world = app.world_mut();
            let mut time = world.resource_mut::<Time>();
            time.advance_by(Duration::from_secs(1));
            app.update();
            let mut cues = app.world_mut().resource_mut::<Messages<Cue>>();
            let cues: Vec<Step> = cues.drain().map(|Cue(step)| step).collect();
            let world = app.world();
            let plays = world.contains_resource::<Playing>();
            (cues, plays, world.resource::<Away>().scene)
        };
        assert_eq!(second(), (vec![start, step("a")], true, true));
        assert_eq!(second(), (vec![step("b")], true, true));
        assert_eq!(second(), (vec![], false, false));
        assert!(app.world().get_entity(prop).is_err());
    }
}
