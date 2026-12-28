//! The scrolls that a master uses for the guild. The client asks before it uses one
//! `[F OpenVSRO, e404152d5: CIFSlotWithHelp, CIFMessageBox]`.

use bevy::prelude::*;
use packets::agent::prelude::{ItemUseRequest, ItemUseResponse};

use crate::plugins::error_text::Shown;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::underbar::cast::{pack_type_id, unpack_type_id, ItemUses, UseItemRequest};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The type ids of the scroll that calls the members.
pub const RECALL: (u32, u32, u32, u32) = (3, 3, 12, 3);

pub const RECALL_ASK: (&str, &str) = ("UIIT_MSG_GUILD_RECALL", "Recall all guild members now?");
const RECALL_USED: Row = Row(
    Shown::Confirmation,
    "UIIT_MSG_GUILD_RECALL_CONFIRM",
    "Recall has been requested to all guild members.",
);

/// The player has said yes to using this scroll.
#[derive(Message, Clone, Copy, Debug)]
pub struct GuildScroll(pub UseItemRequest);

pub fn ask_first(
    mut uses: MessageReader<UseItemRequest>,
    tables: Res<Tables>,
    mut pending: ResMut<PendingPetition>,
) {
    for used in uses.read() {
        let row = tables.item_data.get(&(used.ref_id as i32));
        if row.and_then(|row| row.type_ids()) == Some(RECALL) && pending.0.is_none() {
            pending.0 = Some(Question::GuildScroll(GuildScroll(*used)));
        }
    }
}

pub fn use_scrolls(
    mut agreed: MessageReader<GuildScroll>,
    bags: Query<&Inventory, With<Player>>,
    mut uses: ItemUses,
) {
    for GuildScroll(used) in agreed.read() {
        let Some(item) = bags.single().ok().and_then(|bag| used.item(bag)) else {
            continue;
        };
        let (t1, t2, t3, t4) = RECALL;
        let request = ItemUseRequest::Simple {
            slot: item.slot,
            type_id: pack_type_id(t1, t2, t3, t4),
        };
        uses.send(item.ref_id, request);
    }
}

pub fn tell_used(mut answers: MessageReader<ItemUseResponse>, mut news: NewsTeller) {
    for answer in answers.read() {
        let ItemUseResponse::Success { type_id, .. } = answer else {
            continue;
        };
        if unpack_type_id(*type_id) == RECALL {
            news.tell(News(RECALL_USED, vec![]));
        }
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
    use crate::plugins::hud::skill_window::model::SkillTreeRace;
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::system_message::alarm::{Alarm, CONFIRMATION};
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::underbar::cast::{dispatch_item_use, ItemUseGate};
    use crate::plugins::textdata::ClientItemData;

    const REF_ID: u32 = 9267;

    /// A master that has one scroll in its bag.
    fn app() -> App {
        let mut row = vec![String::from("0"); 161];
        let (t1, t2, t3, t4) = RECALL;
        for (column, id) in (9..).zip([t1, t2, t3, t4]) {
            row[column] = id.to_string();
        }
        let items = ItemData([(REF_ID as i32, test_row(row))].into());
        let mut app = App::new();
        app.insert_resource(Tables {
            item_data: ClientItemData::from_data(items),
            ..default()
        })
        .insert_resource(example_config())
        .init_resource::<ActiveCosList>()
        .init_resource::<ItemUseGate>()
        .init_resource::<PendingPetition>()
        .init_resource::<SkillTreeRace>()
        .init_resource::<SystemMessageLog>()
        .init_resource::<Time>()
        .add_message::<Alarm>()
        .add_message::<GuildScroll>()
        .add_message::<ItemUseResponse>()
        .add_message::<UseItemRequest>()
        .add_systems(
            Update,
            (dispatch_item_use, ask_first, use_scrolls, tell_used),
        );
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut bag = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        bag.slots[13] = Some(stack(REF_ID, 1));
        app.world_mut().spawn((connection, AgentConnection));
        app.world_mut().spawn((Player, bag));
        app
    }

    fn sent(app: &mut App) -> Vec<(u16, Vec<u8>)> {
        let mut servers = app.world_mut().query::<&SilkroadConnection>();
        servers.single(app.world()).expect("one server").queued()
    }

    #[test]
    fn a_scroll_is_used_after_a_yes() {
        let mut app = app();
        app.world_mut().write_message(UseItemRequest {
            ref_id: REF_ID,
            slot: None,
            target_slot: None,
        });
        app.update();
        assert_eq!(sent(&mut app), []);
        let asked = app.world_mut().resource_mut::<PendingPetition>().0.take();
        let Some(Question::GuildScroll(scroll)) = asked else {
            panic!("no question");
        };

        app.world_mut().write_message(scroll);
        app.update();
        assert_eq!(sent(&mut app), [(0x704C, vec![13, 0x6C, 0x1E])]);

        app.world_mut().write_message(ItemUseResponse::Success {
            slot: 13,
            remaining: 0,
            type_id: 0x1E6C,
        });
        app.update();
        let mut alarms = app.world_mut().resource_mut::<Messages<Alarm>>();
        let titles: Vec<_> = alarms.drain().map(|alarm| alarm.title).collect();
        assert_eq!(titles, [CONFIRMATION]);
    }
}
