//! For how long who fell in a fight of two teams still lies there, before it stands at the gate or in
//! its camp again: the original's `CIFTimeDrivenWnd` [F OpenVSRO, e404152d5].
//!
//! Idea: the box counts from the word of the server, so it shows what is really left. The original
//! counts 10 seconds from the click on the box of the death, whatever the fight.

use std::time::Duration;

use bevy::prelude::*;
use packets::agent::barena::{ArenaNotice, ArenaUpdate};
use packets::agent::flagwar::{FlagWarNotice, FlagWarUpdate};

use crate::plugins::hud::death::PlayerDeath;
use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::modal_dialog::plate_node;
use crate::scenes::SceneState;

const TO_GATE: Duration = Duration::from_secs(10);
const TO_CAMP: Duration = Duration::from_secs(30);

const SIZE: (f32, f32) = (400.0, 86.0);
const LINE: (f32, f32, f32, f32) = (0.0, 50.0, 400.0, 16.0);

/// The box on the screen.
#[derive(Component)]
struct WayBack {
    left: Timer,
    line: Entity,
    /// What the line says after the number.
    words: String,
}

fn open(
    mut arena: MessageReader<ArenaUpdate>,
    mut flag_war: MessageReader<FlagWarUpdate>,
    open: Query<Entity, With<WayBack>>,
    mut boxes: MessageBoxes,
) {
    let gate = ArenaUpdate::Notice {
        notice: ArenaNotice::BackToGate,
    };
    let camp = FlagWarUpdate::Notice {
        notice: FlagWarNotice::BackToCamp,
    };
    let to_gate = arena.read().filter(|update| **update == gate);
    let to_camp = flag_war.read().filter(|update| **update == camp);
    let ways = to_gate.map(|_| TO_GATE).chain(to_camp.map(|_| TO_CAMP));
    let Some(left) = ways.last() else {
        return;
    };
    for old in &open {
        boxes.commands.entity(old).despawn();
    }
    let root = (
        Name::from("Way Back"),
        Pickable::IGNORE,
        DespawnOnExit(SceneState::GameWorld),
    );
    let Some(on) = boxes.open(root, SIZE, ("UIIT_STT_EVENTGUIDE", "Alarm")) else {
        return;
    };
    let words = [
        ("PARAM_SECOND", "Second"),
        (
            "UIIT_MSG_FLAGWAR_GO_TO_ZONE",
            "remaining to be warped to your camp.",
        ),
    ];
    let words = words.map(|word| boxes.word(word)).join(" ");
    let line = boxes.line(String::new());
    let line = boxes.commands.spawn((line, Pickable::IGNORE)).id();
    let middle = Node {
        justify_content: JustifyContent::Center,
        ..plate_node(LINE)
    };
    let middle = (middle, Pickable::IGNORE, ChildOf(on.plate));
    boxes.commands.spawn(middle).add_child(line);
    let way_back = WayBack {
        left: Timer::new(left, TimerMode::Once),
        line,
        words,
    };
    // The fight goes on behind it, and can be watched.
    let clear = BackgroundColor(Color::NONE);
    boxes.commands.entity(on.root).insert((way_back, clear));
}

fn count(
    time: Res<Time>,
    death: Res<PlayerDeath>,
    mut open: Query<(Entity, &mut WayBack)>,
    mut texts: Query<&mut Text>,
    mut commands: Commands,
) {
    for (root, mut way_back) in &mut open {
        if way_back.left.tick(time.delta()).is_finished() || !death.dead {
            commands.entity(root).despawn();
            continue;
        }
        let seconds = way_back.left.remaining().as_secs();
        if let Ok(mut line) = texts.get_mut(way_back.line) {
            line.set_if_neq(Text(format!("{seconds} {}", way_back.words)));
        }
    }
}

pub struct WayBackPlugin;

impl Plugin for WayBackPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (open, count)
                .chain()
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::*;
    use crate::plugins::hud::message_box::testing::box_app;

    fn said_after(app: &mut App, seconds: u64) -> Option<String> {
        let time = Duration::from_secs(seconds);
        app.world_mut().resource_mut::<Time>().advance_by(time);
        app.update();
        let world = app.world_mut();
        let mut open = world.query::<&WayBack>();
        let line = open.single(world).ok()?.line;
        Some(world.get::<Text>(line)?.0.clone())
    }

    #[test]
    fn who_fell_sees_for_how_long_it_still_lies_there() {
        let mut app = box_app();
        app.add_plugins((StatesPlugin, WayBackPlugin))
            .insert_state(SceneState::GameWorld)
            .init_resource::<Time>()
            .init_resource::<PlayerDeath>()
            .add_message::<ArenaUpdate>()
            .add_message::<FlagWarUpdate>();
        app.world_mut().resource_mut::<PlayerDeath>().set_dead();
        let line = |seconds| format!("{seconds} Second remaining to be warped to your camp.");

        let notice = ArenaNotice::BackToGate;
        app.world_mut()
            .write_message(ArenaUpdate::Notice { notice });
        assert_eq!(said_after(&mut app, 0), Some(line(10)));
        assert_eq!(said_after(&mut app, 10), None);

        let notice = FlagWarNotice::BackToCamp;
        app.world_mut()
            .write_message(FlagWarUpdate::Notice { notice });
        assert_eq!(said_after(&mut app, 0), Some(line(30)));
        assert_eq!(said_after(&mut app, 12), Some(line(18)));
        app.world_mut().resource_mut::<PlayerDeath>().set_alive();
        assert_eq!(said_after(&mut app, 0), None);
    }
}
