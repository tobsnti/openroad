//! The scrolls that a master uses for the guild. The client asks before it uses one
//! `[F OpenVSRO, e404152d5: CIFSlotWithHelp, CIFMessageBox]`.

use bevy::prelude::*;
use packets::agent::prelude::{ItemUseRequest, ItemUseResponse};

use super::crest::{CrestBox, CrestBoxRoot, CrestChange};
use crate::plugins::error_text::Shown;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::underbar::cast::{pack_type_id, ItemUses, UseItemRequest};
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The type ids of the scroll that calls the members.
pub const RECALL: (u32, u32, u32, u32) = (3, 3, 12, 3);
/// Those of the scrolls that register a crest or delete one.
pub const CREST: (u32, u32, u32, u32) = (3, 3, 12, 2);

const RECALL_ASK: (&str, &str) = ("UIIT_MSG_GUILD_RECALL", "Recall all guild members now?");
const RECALL_USED: Row = Row(
    Shown::Confirmation,
    "UIIT_MSG_GUILD_RECALL_CONFIRM",
    "Recall has been requested to all guild members.",
);

/// What a scroll does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Recall,
    Crest(CrestChange),
}

impl Effect {
    /// Of this item, if it is a scroll for the guild.
    fn of(ref_id: u32, tables: &Tables) -> Option<Self> {
        let row = tables.item_data.get(&(ref_id as i32))?;
        match row.type_ids()? {
            RECALL => Some(Self::Recall),
            CREST => Some(Self::Crest(CrestChange {
                of_union: row.param(1) == Some(2),
                deletes: row.param(2) == Some(2),
            })),
            _ => None,
        }
    }
}

/// The player has said yes to using this scroll.
#[derive(Message, Clone, Copy, Debug)]
pub struct GuildScroll {
    pub used: UseItemRequest,
    pub effect: Effect,
}

pub fn ask_first(
    mut uses: MessageReader<UseItemRequest>,
    tables: Res<Tables>,
    open: Query<(), With<CrestBoxRoot>>,
    mut crest_box: ResMut<CrestBox>,
    mut pending: ResMut<PendingPetition>,
) {
    for used in uses.read() {
        let Some(effect) = Effect::of(used.ref_id, &tables) else {
            continue;
        };
        let used = *used;
        let scroll = GuildScroll { used, effect };
        let ask = match effect {
            Effect::Recall => RECALL_ASK,
            Effect::Crest(crest) if crest.deletes => crest.owner().delete,
            Effect::Crest(crest) => {
                if open.is_empty() {
                    crest_box.0 = Some((crest, Some(scroll)));
                }
                continue;
            }
        };
        if pending.0.is_none() {
            pending.0 = Some(Question::GuildScroll { scroll, ask });
        }
    }
}

pub fn use_scrolls(
    mut agreed: MessageReader<GuildScroll>,
    bags: Query<&Inventory, With<Player>>,
    roster: Res<GuildRoster>,
    tables: Res<Tables>,
    mut uses: ItemUses,
) {
    for GuildScroll { used, effect } in agreed.read() {
        let Some(item) = bags.single().ok().and_then(|bag| used.item(bag)) else {
            continue;
        };
        let ((t1, t2, t3, t4), picture) = match effect {
            Effect::Recall => (RECALL, Ok(None)),
            Effect::Crest(crest) => (CREST, crest.picture(&roster)),
        };
        let (slot, type_id) = (item.slot, pack_type_id(t1, t2, t3, t4));
        let request = match picture {
            Ok(None) => ItemUseRequest::Simple { slot, type_id },
            Ok(Some(picture)) => ItemUseRequest::WithCrest {
                slot,
                type_id,
                picture,
            },
            Err((key, english)) => {
                uses.log.tell(tables.ui_strings.get_or(key, english));
                continue;
            }
        };
        uses.send(item.ref_id, request);
    }
}

/// Says that the server has used a scroll, while it still is in the bag.
pub fn tell_used(
    mut answers: MessageReader<ItemUseResponse>,
    bags: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    mut crest_box: ResMut<CrestBox>,
    mut news: NewsTeller,
) {
    for answer in answers.read() {
        let ItemUseResponse::Success { slot, .. } = answer else {
            continue;
        };
        let item = bags.single().ok().and_then(|bag| bag.get(*slot));
        let used = match item.and_then(|item| Effect::of(item.ref_id, &tables)) {
            None => continue,
            Some(Effect::Recall) => RECALL_USED,
            Some(Effect::Crest(crest)) if crest.deletes => crest.owner().deleted,
            Some(Effect::Crest(crest)) => {
                crest_box.0 = Some((crest, None));
                continue;
            }
        };
        news.tell(News(used, vec![]));
    }
}

#[cfg(test)]
mod tests {
    use bevy::ui_widgets::Activate;
    use packets::agent::guild_union::UnionData;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::config::tests::example_config;
    use crate::plugins::cos::ActiveCosList;
    use crate::plugins::error_text::Refusal;
    use crate::plugins::hud::community::crest::draw_crest_box;
    use crate::plugins::hud::cos_command::CosBarSubject;
    use crate::plugins::hud::item_waits::ItemWaits;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes, text_on};
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::system_message::alarm::Alarm;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::underbar::cast::{dispatch_item_use, ItemUseGate};
    use crate::plugins::textdata::ClientItemData;
    use crate::plugins::world_origin::WorldOrigin;

    const CALLS: u32 = 9267;
    const REGISTERS: u32 = 9270;
    const DELETES: u32 = 9271;

    /// A master that has this one scroll in its bag.
    fn app(ref_id: u32) -> App {
        // The two about crests are for that of a union.
        let scrolls = [
            (CALLS, RECALL, [0, 0]),
            (REGISTERS, CREST, [2, 1]),
            (DELETES, CREST, [2, 2]),
        ];
        let rows = scrolls.map(|(ref_id, (t1, t2, t3, t4), [owner, does])| {
            let mut row = vec![String::from("0"); 161];
            let types = (9..).zip([t1, t2, t3, t4]);
            for (column, value) in types.chain([(118, owner), (120, does)]) {
                row[column] = value.to_string();
            }
            (ref_id as i32, test_row(row))
        });
        let mut app = box_app();
        app.insert_resource(Tables {
            item_data: ClientItemData::from_data(ItemData(rows.into())),
            ..default()
        })
        .insert_resource(example_config())
        .init_resource::<ActiveCosList>()
        .init_resource::<CosBarSubject>()
        .init_resource::<CrestBox>()
        .init_resource::<GuildRoster>()
        .init_resource::<ItemUseGate>()
        .init_resource::<ItemWaits>()
        .init_resource::<PendingPetition>()
        .init_resource::<SystemMessageLog>()
        .init_resource::<Time>()
        .init_resource::<WorldOrigin>()
        .add_message::<Refusal>()
        .add_message::<Alarm>()
        .add_message::<GuildScroll>()
        .add_message::<ItemUseResponse>()
        .add_message::<UseItemRequest>()
        .add_systems(
            Update,
            (
                dispatch_item_use,
                ask_first,
                use_scrolls,
                tell_used,
                draw_crest_box,
            )
                .chain(),
        );
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut bag = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        bag.slots[13] = Some(stack(ref_id, 1));
        app.world_mut().spawn((connection, AgentConnection));
        app.world_mut().spawn((Player, bag));
        app
    }

    fn uses(app: &mut App, ref_id: u32) {
        app.world_mut().write_message(UseItemRequest {
            ref_id,
            slot: None,
            target_slot: None,
        });
        app.update();
    }

    /// Says yes to the question about the scroll, and which one it was.
    fn says_yes(app: &mut App) -> &'static str {
        let asked = app.world_mut().resource_mut::<PendingPetition>().0.take();
        let Some(Question::GuildScroll { scroll, ask }) = asked else {
            panic!("no question");
        };
        app.world_mut().write_message(scroll);
        app.update();
        ask.1
    }

    fn sent(app: &mut App) -> Vec<(u16, Vec<u8>)> {
        let mut servers = app.world_mut().query::<&SilkroadConnection>();
        servers.single(app.world()).expect("one server").queued()
    }

    /// The server has used the scroll. The boxes that tell so.
    fn told(app: &mut App) -> Vec<String> {
        app.world_mut().write_message(ItemUseResponse::Success {
            slot: 13,
            remaining: 0,
            type_id: 0,
        });
        app.update();
        let mut alarms = app.world_mut().resource_mut::<Messages<Alarm>>();
        alarms.drain().map(|alarm| alarm.text).collect()
    }

    fn lines(app: &App) -> Vec<&str> {
        let log = app.world().resource::<SystemMessageLog>();
        log.iter().map(|line| line.text.as_str()).collect()
    }

    fn has_a_crest(app: &mut App) {
        app.world_mut().resource_mut::<GuildRoster>().union = Some(UnionData {
            union_id: 5,
            crest: 1,
            master_guild: 42,
            guilds: vec![],
        });
    }

    fn box_comes(app: &mut App) {
        file_comes(app, "MsgBoxINIF", [1, 2, 3, 4, 8, 200, 201, 202]);
    }

    fn press(app: &mut App, id: i32) {
        let entity = control(app.world_mut(), id).expect("the box has this button");
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    #[test]
    fn the_members_are_called_after_a_yes() {
        let mut app = app(CALLS);
        uses(&mut app, CALLS);
        assert_eq!(sent(&mut app), []);
        assert_eq!(says_yes(&mut app), "Recall all guild members now?");
        assert_eq!(sent(&mut app), [(0x704C, vec![13, 0x6C, 0x1E])]);
        let used = "Recall has been requested to all guild members.";
        assert_eq!(told(&mut app), [used]);
    }

    #[test]
    fn a_crest_is_deleted_after_a_yes() {
        let mut app = app(DELETES);
        uses(&mut app, DELETES);
        assert_eq!(says_yes(&mut app), "Delete union emblem?");
        assert_eq!(sent(&mut app), []);
        assert_eq!(lines(&app), ["No union emblem to be deleted."]);

        has_a_crest(&mut app);
        uses(&mut app, DELETES);
        says_yes(&mut app);
        assert_eq!(sent(&mut app), [(0x704C, vec![13, 0x6C, 0x16])]);
        assert_eq!(told(&mut app), ["Union emblem has been deleted."]);
    }

    #[test]
    fn a_crest_is_registered_after_a_yes() {
        let mut app = app(REGISTERS);
        has_a_crest(&mut app);
        uses(&mut app, REGISTERS);
        box_comes(&mut app);
        let first = text_on(app.world_mut(), 1);
        assert_eq!(first.as_deref(), Some("UIIT_MSG_UNION_USER_CREST"));
        press(&mut app, 201);
        assert_eq!(control(app.world_mut(), 201), None);
        assert_eq!(lines(&app), [""; 0]);

        uses(&mut app, REGISTERS);
        press(&mut app, 200);
        assert_eq!(control(app.world_mut(), 200), None);
        assert_eq!(sent(&mut app), []);
        assert!(lines(&app)[0].starts_with("Emblem is already registered."));
    }

    #[test]
    fn a_registered_crest_has_a_box_of_its_own() {
        let mut app = app(REGISTERS);
        assert_eq!(told(&mut app), [""; 0]);
        box_comes(&mut app);
        let first = text_on(app.world_mut(), 1);
        let used = "UIIT_MSG_UNION_CREST_REGISTER_COMPLETE";
        assert_eq!(first.as_deref(), Some(used));
        assert_eq!(control(app.world_mut(), 200), None);
        press(&mut app, 202);
        assert_eq!(control(app.world_mut(), 202), None);
    }
}
