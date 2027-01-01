//! A guild's leader calls its members, and each says whether it comes `[F OpenVSRO, e404152d5]`.

use std::mem::take;
use std::time::Duration;

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::Activate;
use packets::agent::recall::{RecallAnswer, RecallAnswerAck, RecallFailure, RecallQuestion};

use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::cast_gauge::{CastGauge, CastKind};
use crate::plugins::hud::message_box::{place, MessageBoxes};
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

const SECTION: &str = "MsgBoxSimple";
const SIZE: (f32, f32) = (360.0, 160.0);

// Its controls, by their `ID`.
const WORDS: i32 = 251;
const YES: i32 = 252;
const NO: i32 = 253;
const SHOWN: [i32; 3] = [WORDS, YES, NO];

/// How long the question stands. Then it goes without an answer.
const ASKED_FOR: Duration = Duration::from_secs(180);

#[derive(Resource, Default)]
enum Recall {
    #[default]
    Quiet,
    Asked(RecallQuestion, Timer),
    /// The player comes, and the server has not said yet that it may.
    Accepted {
        seconds: u32,
    },
}

#[derive(Component)]
struct RecallBox;

pub struct RecallPlugin;

impl Plugin for RecallPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Recall>()
            .add_systems(
                Update,
                (nobody_called, (ask, draw_question, go).chain()).run_if(super::hud_scenes),
            )
            .add_systems(
                OnExit(SceneState::GameWorld),
                |mut recall: ResMut<Recall>| *recall = Recall::Quiet,
            );
    }
}

fn ask(mut questions: MessageReader<RecallQuestion>, time: Res<Time>, mut recall: ResMut<Recall>) {
    if let Some(question) = questions.read().last() {
        let timer = Timer::new(ASKED_FOR, TimerMode::Once);
        *recall = Recall::Asked(question.clone(), timer);
    }
    if let Recall::Asked(_, timer) = &mut *recall {
        if timer.tick(time.delta()).is_finished() {
            *recall = Recall::Quiet;
        }
    }
}

/// 0xB030: why the leader's call goes to nobody.
fn nobody_called(mut failures: MessageReader<RecallFailure>, mut refusals: MessageWriter<Refusal>) {
    for code in failures.read().filter_map(|failure| failure.error_code) {
        refusals.write(Refusal::Guild(code));
    }
}

fn draw_question(
    recall: Res<Recall>,
    drawn: Query<Entity, With<RecallBox>>,
    mut boxes: MessageBoxes,
) {
    if !matches!(*recall, Recall::Asked(..)) {
        for old in &drawn {
            boxes.commands.entity(old).despawn();
        }
        return;
    }
    if !drawn.is_empty() {
        return;
    }
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    place(&mut controls, WORDS, [60, 56, 240, 28]);
    place(&mut controls, YES, [92, 116, 76, 24]);
    place(&mut controls, NO, [192, 116, 76, 24]);

    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (RecallBox, gone_with, Name::from("Recall Question"));
    let title = ("UIIT_STT_AGREEMENT_BOX", "Agreement window");
    let Some(asked) = boxes.open(root, SIZE, title) else {
        return;
    };
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    let words = boxes.tables.ui_strings.get_message_or(
        "UIIT_MSG_GUILD_RECALL_ANSWER",
        "Guild master has recalled guild members. \\nAgree to recall?",
    );
    boxes.write(&drawn, WORDS, words.replace("\\n", "\n"));
    if let Some(&text) = drawn.text_by_id.get(&WORDS) {
        let lines = (TextLayout::justify(Justify::Center), LineHeight::default());
        boxes.commands.entity(text).insert(lines);
    }
    let [yes, no] = [YES, NO].map(|id| drawn.by_id[&id]);
    for (button, comes) in [(yes, true), (no, false)] {
        boxes.button(button, "ifcommon/com_button").observe(
            move |_: On<Activate>, mut recall: ResMut<Recall>, out: NetOut| {
                let Recall::Asked(question, _) = take(&mut *recall) else {
                    return;
                };
                out.send(RecallAnswer {
                    call_id: question.call_id,
                    caller_id: question.caller_id,
                    accept: comes.into(),
                });
                if comes {
                    let seconds = question.seconds;
                    *recall = Recall::Accepted { seconds };
                }
            },
        );
    }
    boxes.answers(&asked, yes, no);
}

/// The server has the answer. It says so after a no as well.
fn go(
    mut acks: MessageReader<RecallAnswerAck>,
    tables: Res<Tables>,
    mut recall: ResMut<Recall>,
    mut gauges: CastGauge,
    mut refusals: MessageWriter<Refusal>,
) {
    for ack in acks.read() {
        let accepted = match *recall {
            Recall::Accepted { seconds } => Some(Duration::from_secs(seconds.into())),
            Recall::Quiet | Recall::Asked(..) => None,
        };
        if accepted.is_some() {
            *recall = Recall::Quiet;
        }
        if let Some(code) = ack.error_code {
            refusals.write(Refusal::ItemOperation(code));
        } else if let Some(time) = accepted {
            let key = "UIIT_MSG_GUILD_RECALL_MESSAGE";
            let word = tables.ui_strings.get_message_or(key, "Guild member recall");
            gauges.start(CastKind::Recall, word, time);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::cast_gauge::{spawn_board, Cast};
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes, text_on};

    /// The leader has called, and the box is on the screen.
    fn called() -> (App, Entity) {
        let mut app = box_app();
        app.init_resource::<Recall>()
            .init_resource::<Time>()
            .add_message::<RecallQuestion>()
            .add_message::<RecallAnswerAck>()
            .add_message::<Refusal>()
            .add_systems(Startup, spawn_board)
            .add_systems(Update, (ask, draw_question, go).chain());
        let (connection, _peer) = SilkroadConnection::loopback();
        let world = app.world_mut();
        let server = world.spawn((connection, AgentConnection)).id();
        world.write_message(RecallQuestion {
            call_id: 7,
            caller_id: 9,
            seconds: 15,
        });
        app.update();
        file_comes(&mut app, SECTION, SHOWN);
        (app, server)
    }

    #[test]
    fn the_gauge_runs_after_a_yes_alone() {
        for (answer, accept) in [(YES, 1), (NO, 0)] {
            let (mut app, server) = called();
            let words = text_on(app.world_mut(), WORDS).expect("the question");
            assert_eq!(words.lines().count(), 2, "{words}");
            let entity = control(app.world_mut(), answer).expect("the box is drawn");
            app.world_mut().trigger(Activate { entity });
            app.update();
            assert_eq!(control(app.world_mut(), answer), None, "the box is gone");
            let connection = app.world().get::<SilkroadConnection>(server).unwrap();
            let sent = (0x7031, vec![7, 0, 0, 0, 9, 0, 0, 0, accept]);
            assert_eq!(connection.queued(), [sent]);

            let mut casts = app.world_mut().query::<&Cast>();
            assert_eq!(casts.iter(app.world()).count(), 0, "not before the server");
            app.world_mut().write_message(RecallAnswerAck {
                result: 1,
                error_code: None,
            });
            app.update();
            assert_eq!(casts.iter(app.world()).count(), usize::from(accept));
        }
    }

    #[test]
    fn a_question_without_an_answer_goes_by_itself() {
        let (mut app, server) = called();
        for (passed, stands) in [(ASKED_FOR / 2, true), (ASKED_FOR / 2, false)] {
            app.world_mut().resource_mut::<Time>().advance_by(passed);
            app.update();
            assert_eq!(control(app.world_mut(), YES).is_some(), stands);
        }
        let connection = app.world().get::<SilkroadConnection>(server).unwrap();
        assert_eq!(connection.queued(), []);
    }
}
