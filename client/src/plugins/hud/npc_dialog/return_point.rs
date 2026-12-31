//! The return point of a character, which a gate of a town keeps: a return scroll leads there, and
//! a dead character gets up there. The gate has a line that makes it the return point, after a
//! question, and the gate of the Thief Town has one that leads there [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::ingame::{TeleportRecallRequest, TeleportRecallResponse, TeleportRequest};

use crate::net::out::NetOut;
use crate::plugins::hud::system_message::model::{
    SystemMessageClass, SystemMessageLine, SystemMessageLog,
};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::hud::yes_no::{Answered, Asker, UiText, YesNo};
use crate::plugins::player_place::PlayerPlace;
use crate::plugins::textdata::Tables;

/// The kind of a teleport to the return point.
const TO_RETURN_POINT: u8 = 1;

const QUESTION: [UiText; 2] = [
    (
        "UIIT_MSG_MSGBOX_SETREBIRTH_CURPOS",
        "The current position : [%s]",
    ),
    (
        "UIIT_MSG_MSGBOX_SETREBIRTH_ASKCERTIFY",
        "Will you designate the place to be returned /resurrected?",
    ),
];
const KEPT: UiText = (
    "UIIT_MSG_STATE_REBIRTH_POINT_APPOINT",
    "Resurrection spawn point has changed.",
);

/// What a line about the return point does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReturnPointLine {
    /// Makes the gate the return point.
    Keep,
    /// Leads to the return point.
    GoThere,
}

impl ReturnPointLine {
    /// In the order of the menu, each behind the option that has it.
    const ALL: [(u8, Self); 2] = [(0x07, Self::Keep), (0x09, Self::GoThere)];

    /// Those of a gate that offers `offers`.
    pub fn of(offers: &[u8]) -> impl Iterator<Item = Self> + '_ {
        let offered = move |(option, line)| offers.contains(&option).then_some(line);
        Self::ALL.into_iter().filter_map(offered)
    }

    pub fn label(self) -> UiText {
        match self {
            Self::Keep => (
                "UIIT_CTL_RECALL_POSITION",
                "Designate as return/recall point",
            ),
            Self::GoThere => (
                "UIIT_CTL_TELEPORT_TO_RESURRECT_POS",
                "Teleport to return point.",
            ),
        }
    }
}

/// "The player chose this line of the gate with this unique id."
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct ChooseReturnPoint {
    pub gate: u32,
    pub line: ReturnPointLine,
}

/// The gate that the question is about.
#[derive(Resource, Default)]
pub struct AskedGate(Option<u32>);

pub fn on_line(
    mut chosen: MessageReader<ChooseReturnPoint>,
    place: PlayerPlace,
    tables: Res<Tables>,
    mut asked: ResMut<AskedGate>,
    mut question: ResMut<YesNo>,
    out: NetOut,
) {
    for &ChooseReturnPoint { gate, line } in chosen.read() {
        match line {
            ReturnPointLine::GoThere => {
                out.send(TeleportRequest {
                    npc_unique_id: gate,
                    kind: TO_RETURN_POINT,
                    destination_id: None,
                    extra: None,
                });
            }
            ReturnPointLine::Keep => {
                let region = place.get().map(|place| place.region);
                let name = region.and_then(|region| tables.zone_names.name(region));
                asked.0 = Some(gate);
                let names = vec![name.unwrap_or_default().to_owned()];
                question.ask_about(Asker::ReturnPoint, &QUESTION, names);
            }
        }
    }
}

pub fn on_answer(mut answers: MessageReader<Answered>, mut asked: ResMut<AskedGate>, out: NetOut) {
    for answer in answers.read() {
        if answer.asker != Asker::ReturnPoint {
            continue;
        }
        if let Some(gate) = asked.0.take().filter(|_| answer.yes) {
            out.send(TeleportRecallRequest {
                teleport_unique_id: gate,
            });
        }
    }
}

/// 0xB059: the gate keeps the return point, or does not, of which the original tells nothing.
pub fn on_kept(
    mut answers: MessageReader<TeleportRecallResponse>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
    mut toasts: MessageWriter<ShowToast>,
) {
    for answer in answers.read() {
        if *answer != TeleportRecallResponse::Success {
            warn!("the gate does not keep the return point: {answer:?}");
            continue;
        }
        let (key, english) = KEPT;
        let text = tables.ui_strings.get_message_or(key, english);
        toasts.write(ShowToast::new(ToastKind::Warning, text.clone()));
        log.push(SystemMessageLine {
            class: Some(SystemMessageClass::Game),
            text,
        });
    }
}

#[cfg(test)]
mod tests {
    use bevy::ui_widgets::Activate;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::message_box::testing::{box_app, control, text_on};
    use crate::plugins::hud::yes_no::testing::{file_comes, the_box, NO, WORDS, YES};
    use crate::plugins::world_origin::WorldOrigin;

    /// The player has chosen `line` of the gate 7.
    fn chosen(line: ReturnPointLine) -> App {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = box_app();
        app.init_resource::<AskedGate>()
            .init_resource::<WorldOrigin>()
            .add_message::<ChooseReturnPoint>()
            .add_systems(Update, (on_line, on_answer).chain());
        the_box(&mut app);
        app.world_mut().spawn((connection, AgentConnection));
        app.world_mut()
            .write_message(ChooseReturnPoint { gate: 7, line });
        app.update();
        app
    }

    /// What the server has heard since the last look.
    fn heard(app: &mut App) -> Vec<(u16, Vec<u8>)> {
        let mut connections = app.world_mut().query::<&SilkroadConnection>();
        connections.single(app.world()).unwrap().queued()
    }

    #[test]
    fn a_gate_becomes_the_return_point_with_a_yes_and_not_before() {
        for (answer, sent) in [(YES, vec![(0x7059, vec![7, 0, 0, 0])]), (NO, Vec::new())] {
            let mut app = chosen(ReturnPointLine::Keep);
            file_comes(&mut app);
            let words = text_on(app.world_mut(), WORDS).expect("the question");
            assert!(words.starts_with("The current position"), "{words}");
            assert!(words.contains("Will you designate the place"), "{words}");
            assert!(heard(&mut app).is_empty(), "asked before the answer");
            let entity = control(app.world_mut(), answer).expect("the box is drawn");
            app.world_mut().trigger(Activate { entity });
            app.update();
            assert_eq!(heard(&mut app), sent);
        }
    }

    #[test]
    fn the_way_to_the_return_point_needs_no_answer() {
        let mut app = chosen(ReturnPointLine::GoThere);
        assert_eq!(heard(&mut app), [(0x705A, vec![7, 0, 0, 0, 1])]);
        app.update();
        assert_eq!(text_on(app.world_mut(), WORDS), None);
    }

    #[test]
    fn the_player_hears_of_a_new_return_point_and_not_of_a_refusal() {
        let mut app = App::new();
        app.init_resource::<Tables>()
            .init_resource::<SystemMessageLog>()
            .add_message::<ShowToast>()
            .add_message::<TeleportRecallResponse>()
            .add_systems(Update, on_kept);
        for answer in [
            TeleportRecallResponse::Failure(4),
            TeleportRecallResponse::Success,
        ] {
            app.world_mut().write_message(answer);
        }
        app.update();
        let log = app.world().resource::<SystemMessageLog>();
        let told: Vec<_> = log.iter().map(|line| (line.class, &*line.text)).collect();
        assert_eq!(told, [(Some(SystemMessageClass::Game), KEPT.1)]);
        assert_eq!(app.world().resource::<Messages<ShowToast>>().len(), 1);
    }
}
