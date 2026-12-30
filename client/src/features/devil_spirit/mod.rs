//! A devil's spirit sleeps in the bag until its owner awakens it, and then has its powers for some
//! weeks, worn or not `[F OpenVSRO, e404152d5]`.
//!
//! The server says for how long one is awake yet when it sends the item, and when that gets longer
//! or is over (0x3078). In between it is counted here ([`Inventory::run_times`]), as the rent of
//! a pet is.

use bevy::prelude::*;
use packets::agent::prelude::{ItemUseRequest, ItemUseResponse};
use packets::agent::spirit::DevilSpiritUpdate;

use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::skill_window::model::sync_quickslots_with_book;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::underbar::cast::{pack_type_id, ItemUses, UseItemRequest};
use crate::plugins::net::inventory::{awake_for, Inventory};
use crate::plugins::player::Player;
use crate::plugins::skills::book::seed_skillbook_from_character_info;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

mod change;
pub mod skills;

/// The type ids of a spirit, and those of the item that makes its time longer.
pub const DEVIL_SPIRIT: (u32, u32, u32, u32) = (3, 1, 14, 1);
pub const MORE_TIME: (u32, u32, u32, u32) = (3, 3, 13, 16);

pub const AWAKEN_ASK: (&str, &str) = (
    "UIIT_STT_NASRUN_START",
    "Do you want to awaken the Devil's spirit?",
);
const HAS_MORE_TIME: (&str, &str) = ("UIIT_MSG_NASRUN_AWAKE_RENEW", "Awaken period is extended.");

/// The spirit that is to be awakened: the player has said yes to it.
#[derive(Message, Clone, Copy, Debug)]
pub struct Awaken(UseItemRequest);

/// Whether the item `ref_id` is a spirit.
pub fn is_spirit(ref_id: u32, tables: &Tables) -> bool {
    let row = tables.item_data.get(&(ref_id as i32));
    row.and_then(|row| row.type_ids()) == Some(DEVIL_SPIRIT)
}

/// Only one that sleeps is used.
fn ask_first(
    mut uses: MessageReader<UseItemRequest>,
    bags: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    mut pending: ResMut<PendingPetition>,
) {
    for used in uses.read() {
        let item = bags.single().ok().and_then(|bag| used.item(bag));
        let sleeps = item.is_some_and(|item| awake_for(item).is_none());
        if sleeps && is_spirit(used.ref_id, &tables) && pending.0.is_none() {
            pending.0 = Some(Question::Awaken(Awaken(*used)));
        }
    }
}

fn awaken(
    mut agreed: MessageReader<Awaken>,
    bags: Query<&Inventory, With<Player>>,
    mut uses: ItemUses,
) {
    for Awaken(used) in agreed.read() {
        let Some(item) = bags.single().ok().and_then(|bag| used.item(bag)) else {
            continue;
        };
        let (t1, t2, t3, t4) = DEVIL_SPIRIT;
        let request = ItemUseRequest::Simple {
            slot: item.slot,
            type_id: pack_type_id(t1, t2, t3, t4),
        };
        uses.send(item.ref_id, request);
    }
}

/// That one is awake now is only in the answer to its use. Its row has for how long.
fn take_time(
    mut answers: MessageReader<ItemUseResponse>,
    mut updates: MessageReader<DevilSpiritUpdate>,
    mut bags: Query<&mut Inventory, With<Player>>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
) {
    let Ok(mut bag) = bags.single_mut() else {
        return;
    };
    let packed = |(t1, t2, t3, t4)| pack_type_id(t1, t2, t3, t4);
    for answer in answers.read() {
        let ItemUseResponse::Success { slot, type_id, .. } = *answer else {
            continue;
        };
        if type_id == packed(MORE_TIME) {
            let (key, english) = HAS_MORE_TIME;
            log.tell(tables.ui_strings.get_or(key, english));
        } else if type_id == packed(DEVIL_SPIRIT) {
            let ref_id = bag.get(slot).map(|item| item.ref_id as i32);
            let row = ref_id.and_then(|ref_id| tables.item_data.get(&ref_id));
            let seconds = row.and_then(|row| row.param(1));
            bag.set_awake(slot, seconds.unwrap_or_default().max(0) as u32);
        }
    }
    for update in updates.read() {
        match *update {
            DevilSpiritUpdate::Awake { slot, seconds } => {
                bag.set_awake(slot, seconds.max(0) as u32);
            }
            DevilSpiritUpdate::Over { slot } => bag.set_awake(slot, 0),
        }
    }
}

#[derive(Default)]
pub struct DevilSpiritPlugin;

impl Plugin for DevilSpiritPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Awaken>().add_systems(
            Update,
            (
                ask_first,
                awaken,
                take_time,
                skills::lend
                    .after(seed_skillbook_from_character_info)
                    .before(sync_quickslots_with_book),
                skills::show,
                (change::turn, change::dress, change::glow).chain(),
            )
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::config::tests::example_config;
    use crate::plugins::cos::ActiveCosList;
    use crate::plugins::error_text::Refusal;
    use crate::plugins::hud::cos_command::CosBarSubject;
    use crate::plugins::hud::item_waits::ItemWaits;
    use crate::plugins::hud::message_box::testing::box_app;
    use crate::plugins::hud::underbar::cast::{dispatch_item_use, ItemUseGate};
    use crate::plugins::net::inventory::test::equipment;
    use crate::plugins::textdata::ClientItemData;
    use crate::plugins::world_origin::WorldOrigin;

    const SPIRIT: u32 = 24406;
    const FOUR_WEEKS: u32 = 2_419_200;

    /// A player with a spirit that sleeps in the slot 13.
    fn app() -> App {
        let mut row = vec![String::from("0"); 161];
        let (t1, t2, t3, t4) = DEVIL_SPIRIT;
        let types = (9..).zip([t1, t2, t3, t4]);
        for (column, value) in types.chain([(118, FOUR_WEEKS)]) {
            row[column] = value.to_string();
        }
        let items = ItemData([(SPIRIT as i32, test_row(row))].into());
        let mut app = box_app();
        app.insert_resource(Tables {
            item_data: ClientItemData::from_data(items),
            ..default()
        })
        .insert_resource(example_config())
        .init_resource::<ActiveCosList>()
        .init_resource::<CosBarSubject>()
        .init_resource::<ItemUseGate>()
        .init_resource::<ItemWaits>()
        .init_resource::<PendingPetition>()
        .init_resource::<SystemMessageLog>()
        .init_resource::<Time>()
        .init_resource::<WorldOrigin>()
        .add_message::<Awaken>()
        .add_message::<DevilSpiritUpdate>()
        .add_message::<ItemUseResponse>()
        .add_message::<Refusal>()
        .add_message::<UseItemRequest>()
        .add_systems(
            Update,
            (dispatch_item_use, ask_first, awaken, take_time).chain(),
        );
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut bag = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        let mut spirit = equipment(13, 0);
        spirit.ref_id = SPIRIT;
        bag.slots[13] = Some(spirit);
        app.world_mut().spawn((connection, AgentConnection));
        app.world_mut().spawn((Player, bag));
        app
    }

    /// The player uses it. What is asked then.
    fn question(app: &mut App) -> Option<Question> {
        app.world_mut().write_message(UseItemRequest {
            ref_id: SPIRIT,
            slot: Some(13),
            target_slot: None,
        });
        app.update();
        app.world_mut().resource_mut::<PendingPetition>().0.take()
    }

    fn sent(app: &mut App) -> Vec<(u16, Vec<u8>)> {
        let mut servers = app.world_mut().query::<&SilkroadConnection>();
        let server = servers.single(app.world()).expect("one server");
        server.queued()
    }

    fn left(app: &mut App) -> Option<u32> {
        let mut bags = app.world_mut().query::<&Inventory>();
        let bag = bags.single(app.world()).expect("one bag");
        bag.get(13).and_then(awake_for)
    }

    #[test]
    fn only_a_yes_awakens_it() {
        let mut app = app();
        let Some(Question::Awaken(yes)) = question(&mut app) else {
            panic!("nothing is asked");
        };
        assert_eq!(sent(&mut app), []);

        app.world_mut().write_message(yes);
        app.update();
        assert_eq!(sent(&mut app), vec![(0x704C, b"\x0d\x2c\x0f".to_vec())]);
        assert_eq!(left(&mut app), None, "the server has not answered yet");

        app.world_mut().write_message(ItemUseResponse::Success {
            slot: 13,
            remaining: 1,
            type_id: 0x0F2C,
        });
        app.update();
        assert_eq!(left(&mut app), Some(FOUR_WEEKS));
        assert!(question(&mut app).is_none(), "it is awake");
    }

    #[test]
    fn the_server_makes_its_time_longer_and_ends_it() {
        let mut app = app();
        let longer = DevilSpiritUpdate::Awake {
            slot: 13,
            seconds: 90,
        };
        for (update, seconds) in [(longer, 90), (DevilSpiritUpdate::Over { slot: 13 }, 0)] {
            app.world_mut().write_message(update);
            app.update();
            assert_eq!(left(&mut app), Some(seconds));
        }
    }
}
