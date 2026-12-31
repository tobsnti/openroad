//! The leader of the party calls the player into its part of the Forgotten World, and the player
//! says whether it comes [F OpenVSRO, e404152d5].

use std::time::Duration;

use bevy::prelude::*;
use packets::agent::party_call::{PartyCallAnswer, PartyCallQuestion};

use crate::net::out::NetOut;
use crate::plugins::hud::yes_no::{Answered, Asker, UiText, YesNo};
use crate::plugins::net::party::PartyRoster;

const CALLS_YOU: UiText = (
    "UIIT_STT_GNGWC_PARTY_MEMBER_CALL",
    "%s is summoning you. Do you wish to accept the summon?",
);
/// How long the question stands. Then it goes without an answer, and the call is over for the
/// server too.
const ASKED_FOR: Duration = Duration::from_secs(20);

/// The number of the call that the player is asked about.
#[derive(Resource, Default)]
pub(super) struct Call(Option<(u32, Timer)>);

pub(super) fn ask(
    mut questions: MessageReader<PartyCallQuestion>,
    time: Res<Time>,
    mut call: ResMut<Call>,
    mut yes_no: ResMut<YesNo>,
) {
    if let Some(question) = questions.read().last() {
        let leader = vec![question.caller_name.clone()];
        yes_no.ask_about(Asker::PartyCall, &[CALLS_YOU], leader);
        let timer = Timer::new(ASKED_FOR, TimerMode::Once);
        call.0 = Some((question.call_id, timer));
        return;
    }
    if let Some((_, timer)) = &mut call.0 {
        if timer.tick(time.delta()).is_finished() {
            yes_no.withdraw(Asker::PartyCall);
            call.0 = None;
        }
    }
}

pub(super) fn answer(
    mut answers: MessageReader<Answered>,
    party: Res<PartyRoster>,
    mut call: ResMut<Call>,
    out: NetOut,
) {
    for answer in answers.read() {
        if answer.asker != Asker::PartyCall {
            continue;
        }
        if let Some((call_id, _)) = call.0.take() {
            out.send(PartyCallAnswer {
                call_id,
                member_id: party.own_join_id.unwrap_or_default(),
                accept: answer.yes.into(),
            });
        }
    }
}

pub(super) fn forget(mut call: ResMut<Call>) {
    call.0 = None;
}

#[cfg(test)]
mod tests {
    use bevy::ui_widgets::Activate;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::message_box::testing::{box_app, control, text_on};
    use crate::plugins::hud::yes_no::testing::{file_comes, the_box, NO, WORDS, YES};

    /// The player's account is 22.
    fn app() -> App {
        let mut app = box_app();
        the_box(&mut app);
        let party = PartyRoster {
            own_join_id: Some(22),
            ..default()
        };
        app.insert_resource(party)
            .init_resource::<Call>()
            .init_resource::<Time>()
            .add_message::<PartyCallQuestion>()
            .add_systems(Update, (ask, answer).chain());
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        app
    }

    /// The leader Ada calls the player.
    fn call(app: &mut App) {
        app.world_mut().write_message(PartyCallQuestion {
            call_id: 7,
            caller_id: 21,
            seconds: 5,
            caller_name: "Ada".to_owned(),
        });
        app.update();
    }

    /// Ada has called, and the box is on the screen.
    fn called() -> App {
        let mut app = app();
        call(&mut app);
        file_comes(&mut app);
        app
    }

    fn sent(app: &mut App) -> Vec<(u16, Vec<u8>)> {
        let mut connections = app.world_mut().query::<&SilkroadConnection>();
        connections.single(app.world()).unwrap().queued()
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The call, the account of
    /// who answers, and the answer.
    #[test]
    fn who_is_called_says_whether_it_comes() {
        for (button, accept) in [(YES, 1), (NO, 0)] {
            let mut app = called();
            let words = text_on(app.world_mut(), WORDS).expect("the question");
            assert!(words.starts_with("Ada is summoning you."), "{words}");
            let entity = control(app.world_mut(), button).expect("the box is drawn");
            app.world_mut().trigger(Activate { entity });
            app.update();
            let answer = (0x751C, vec![7, 0, 0, 0, 22, 0, 0, 0, accept]);
            assert_eq!(sent(&mut app), [answer]);
        }
    }

    #[test]
    fn a_call_without_an_answer_goes_by_itself() {
        let mut app = called();
        for (passed, stands) in [(ASKED_FOR / 2, true), (ASKED_FOR / 2, false)] {
            // The box can go a frame after the question.
            for passed in [passed, Duration::ZERO] {
                app.world_mut().resource_mut::<Time>().advance_by(passed);
                app.update();
            }
            assert_eq!(control(app.world_mut(), YES).is_some(), stands);
        }
        assert_eq!(sent(&mut app), []);
    }

    /// Behind another question its time runs as well.
    #[test]
    fn a_call_that_is_over_is_not_asked_about_any_more() {
        for (passed, comes) in [(ASKED_FOR / 2, true), (ASKED_FOR, false)] {
            let mut app = app();
            let mut yes_no = app.world_mut().resource_mut::<YesNo>();
            yes_no.ask(Asker::SaleForGood, &[("UIIT_MSG_SALE", "Sell it?")]);
            call(&mut app);
            file_comes(&mut app);
            let words = text_on(app.world_mut(), WORDS);
            assert_eq!(words.as_deref(), Some("Sell it?"));
            for passed in [passed, Duration::ZERO] {
                app.world_mut().resource_mut::<Time>().advance_by(passed);
                app.update();
            }
            let mut yes_no = app.world_mut().resource_mut::<YesNo>();
            yes_no.withdraw(Asker::SaleForGood);
            // The box can come a frame after the question.
            app.update();
            app.update();
            assert_eq!(control(app.world_mut(), YES).is_some(), comes);
        }
    }
}
