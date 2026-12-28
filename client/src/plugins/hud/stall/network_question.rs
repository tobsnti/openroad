//! The question to an owner who puts the stall on sale in a town: whether its goods go into the
//! stall network too.
//!
//! The original reads the answer `[F OpenVSRO, e404152d5: CIFStall::OnNetworkQuestionResult]`, and
//! its text file has the words. When it asks is ours.

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::Activate;

use packets::agent::stall::StallUpdateRequest;
use packets::agent::stall_network::stall_network_entry;

use super::model::StallState;
use crate::net::out::NetOut;
use crate::plugins::hud::message_box::{place, MessageBoxes};
use crate::scenes::SceneState;

const SECTION: &str = "MsgBoxSimple";
/// **Ours**: the words take three lines.
const SIZE: (f32, f32) = (400.0, 170.0);

// Its controls, by their `ID`.
const WORDS: i32 = 251;
const YES: i32 = 252;
const NO: i32 = 253;
const SHOWN: [i32; 3] = [WORDS, YES, NO];

const LINES: [(&str, &str); 3] = [
    (
        "UIIT_MSG_WARENETWORK_REGIST_01",
        "Register items with stall network?",
    ),
    (
        "UIIT_MSG_WARENETWORK_REGIST_02",
        "Items registered to the stall network can be sold easier,",
    ),
    (
        "UIIT_MSG_WARENETWORK_REGIST_03",
        "but 1% of the sold item will be paid as commission.",
    ),
];

/// Whether the sale waits for the answer.
#[derive(Resource, Default)]
pub struct NetworkQuestion(pub bool);

#[derive(Component)]
pub struct NetworkQuestionBox;

/// A stall that closes takes the question with it.
pub fn draw_question(
    stall: Res<StallState>,
    mut question: ResMut<NetworkQuestion>,
    drawn: Query<Entity, With<NetworkQuestionBox>>,
    mut boxes: MessageBoxes,
) {
    if question.0 && !(stall.open && stall.owner) {
        question.0 = false;
    }
    if !question.0 {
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
    place(&mut controls, WORDS, [30, 60, 340, 48]);
    place(&mut controls, YES, [119, 130, 76, 24]);
    place(&mut controls, NO, [205, 130, 76, 24]);

    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (
        NetworkQuestionBox,
        gone_with,
        Name::from("Stall Network Question"),
    );
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let Some(asked) = boxes.open(root, SIZE, title) else {
        return;
    };
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    let words = LINES.map(|line| boxes.word(line)).join("\n");
    boxes.write(&drawn, WORDS, words);
    if let Some(&text) = drawn.text_by_id.get(&WORDS) {
        let lines = (TextLayout::justify(Justify::Center), LineHeight::default());
        boxes.commands.entity(text).insert(lines);
    }
    let [yes, no] = [YES, NO].map(|id| drawn.by_id[&id]);
    for (button, network) in [
        (yes, stall_network_entry::JOIN),
        (no, stall_network_entry::NONE),
    ] {
        boxes.button(button, "ifcommon/com_button").observe(
            move |_: On<Activate>, mut question: ResMut<NetworkQuestion>, out: NetOut| {
                question.0 = false;
                put_on_sale(&out, network);
            },
        );
    }
    boxes.answers(&asked, yes, no);
}

pub fn put_on_sale(out: &NetOut, network: u16) {
    info!("stall: asking to go on sale, network {network} (0x70BA type 5)");
    out.send(StallUpdateRequest::State {
        is_open: 1,
        network,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::zonesound::ZoneSoundTable;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes, text_on};
    use crate::plugins::hud::stall::model::StallTradingState;
    use crate::plugins::hud::stall::owner::on_trading_state_button;
    use crate::plugins::player::Player;
    use crate::plugins::textdata::{ClientZoneSounds, Tables};
    use crate::plugins::world_origin::WorldOrigin;
    use crate::util::region::REGION_SIZE;

    /// Two real rows of `regioninfo.txt`.
    const TOWN: &str = "#TOWN\t장안\t\t\t\t\t\r\n167\t97\tALL\t\t\t\t\r\n";

    /// Elsewhere there is no network, and the stall goes on sale at once.
    #[test]
    fn in_a_town_the_sale_waits_for_the_answer() {
        for (sector, answer, network) in [
            (97.5, Some(YES), stall_network_entry::JOIN),
            (97.5, Some(NO), stall_network_entry::NONE),
            (98.5, None, stall_network_entry::NONE),
        ] {
            let zones = ZoneSoundTable::parse(TOWN, "").expect("a town");
            let mut app = box_app();
            app.insert_resource(Tables {
                zone_sounds: ClientZoneSounds(Some(zones)),
                ..default()
            })
            .insert_resource(StallState {
                open: true,
                owner: true,
                trading: StallTradingState::Modifying,
                ..default()
            })
            .init_resource::<NetworkQuestion>()
            .init_resource::<WorldOrigin>()
            .add_systems(Update, draw_question);
            let (connection, _peer) = SilkroadConnection::loopback();
            let world = app.world_mut();
            let server = world.spawn((connection, AgentConnection)).id();
            let place = Vec3::new(-167.5, 0.0, sector) * REGION_SIZE;
            world.spawn((Player, Transform::from_translation(place)));
            let entity = world.spawn_empty().observe(on_trading_state_button).id();
            world.trigger(Activate { entity });

            if let Some(answer) = answer {
                let connection = app.world().get::<SilkroadConnection>(server).unwrap();
                assert!(connection.queued().is_empty(), "asked first");
                app.update();
                file_comes(&mut app, SECTION, SHOWN);
                let words = text_on(app.world_mut(), WORDS).expect("the question");
                assert!(words.starts_with("Register items with stall network?\n"));
                let entity = control(app.world_mut(), answer).expect("the box is drawn");
                app.world_mut().trigger(Activate { entity });
                app.update();
                assert_eq!(control(app.world_mut(), answer), None, "the box is gone");
            }
            let connection = app.world().get::<SilkroadConnection>(server).unwrap();
            let sale = (0x70BA, vec![5, 1, network as u8, 0]);
            assert_eq!(connection.queued(), [sale], "{sector}, {answer:?}");
        }
    }
}
