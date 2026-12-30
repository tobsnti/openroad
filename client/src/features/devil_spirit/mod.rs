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
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::underbar::cast::{pack_type_id, ItemUses, UseItemRequest};
use crate::plugins::net::inventory::{awake_for, Inventory};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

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
            (ask_first, awaken, take_time).run_if(in_state(SceneState::GameWorld)),
        );
    }
}
