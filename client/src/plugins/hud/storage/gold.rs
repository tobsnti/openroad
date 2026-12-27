//! The box that asks how much gold to move, one for all who move it
//! `[F OpenVSRO, e404152d5: CIFInventory::SetupGoldDialog, CIFMessageBox::SetMessageType]`. The
//! money button of a warehouse takes gold out, the one of our side of a trade offers it, and the
//! one of the bag puts it into the warehouse that is open or, with none open, throws it away.

use bevy::ecs::system::SystemParam;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use packets::agent::inventory::{
    ExchangeGoldRequest, GoldDropRequest, GuildStorageGoldPutRequest, GuildStorageGoldTakeRequest,
    InventoryOperationRequest as Request, StorageGoldPutRequest, StorageGoldTakeRequest,
};

use super::model::{PendingStorageOp, StorageOp, StorageState};
use super::ui::StorageClosing;
use crate::assets::resinfo::interface_text::Value;
use crate::net::out::NetOut;
use crate::plugins::hud::exchange::model::{ExchangeSession, ExchangeState};
use crate::plugins::hud::focus::{enter_pressed, EnterConsumed};
use crate::plugins::hud::guild_storage::model::GuildStorageState;
use crate::plugins::hud::message_box::{change, read_number, MessageBoxes};
use crate::plugins::hud::stall::model::StallState;
use crate::plugins::hud::store::model::StoreState;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;

/// The most gold the original moves at once.
const GOLD_MAX: u64 = 1_000_000_000;
/// The most it throws away at once.
const DROP_MAX: u64 = 100_000_000;

/// The section of the original's box, and its size.
const SECTION: &str = "MsgBoxStoreMoney";
const SIZE: (f32, f32) = (308.0, 148.0);
const PICTURE_DDJ: &str = "media://icon/mini_gold_icon.ddj";

// The controls of the section that are shown, by their `ID`.
const CAPTION: i32 = 1;
const AMOUNT: i32 = 3;
const UNIT: i32 = 7;
const PICTURE_FRAME: i32 = 10;
const PICTURE: i32 = 12;
const OK: i32 = 215;
const CANCEL: i32 = 216;
const SHOWN: [i32; 7] = [CAPTION, AMOUNT, UNIT, PICTURE_FRAME, PICTURE, OK, CANCEL];

/// Where the gold goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldMove {
    /// Into the player's own storage.
    Store,
    /// Out of it.
    Take,
    StoreForGuild,
    TakeFromGuild,
    /// Into a trade, as all the gold we offer.
    Offer,
    /// Onto the ground, for whoever comes first.
    Drop,
}

/// The move the box asks about, while it is open.
#[derive(Resource, Default)]
pub struct GoldModal(pub Option<GoldMove>);

#[derive(Component)]
pub struct GoldModalRoot;

#[derive(Component)]
pub struct GoldField;

/// What gold is moved between.
#[derive(SystemParam)]
pub struct Purses<'w, 's> {
    bags: Query<'w, 's, &'static Inventory, With<Player>>,
    storage: Res<'w, StorageState>,
    guild: Res<'w, GuildStorageState>,
    exchange: Res<'w, ExchangeState>,
    stall: Res<'w, StallState>,
    shop: Res<'w, StoreState>,
}

impl Purses<'_, '_> {
    /// The most gold that can go there now. `None` while the warehouse is closed, once our offer
    /// is locked, and for gold to throw away while there is a trade, a stall or a shop.
    fn most(&self, goes: GoldMove) -> Option<u64> {
        let trade = self.exchange.session.as_ref();
        let open = match goes {
            GoldMove::Store | GoldMove::Take => self.storage.session.is_some(),
            GoldMove::StoreForGuild | GoldMove::TakeFromGuild => self.guild.session.is_some(),
            GoldMove::Offer => trade.is_some_and(ExchangeSession::offer_open),
            GoldMove::Drop => trade.is_none() && !self.stall.open && self.shop.session.is_none(),
        };
        let held = match goes {
            GoldMove::Take => self.storage.items.gold,
            GoldMove::TakeFromGuild => self.guild.items.gold,
            _ => self.bags.single().map_or(0, |bag| bag.gold),
        };
        let at_once = match goes {
            GoldMove::Drop => DROP_MAX,
            _ => GOLD_MAX,
        };
        open.then_some(held.min(at_once))
    }
}

/// The money button of the bag
/// `[F OpenVSRO, e404152d5: CIFInventory::OnGoldButtonClicked]`.
pub fn on_bag_gold_button(_: On<Activate>, purses: Purses, mut modal: ResMut<GoldModal>) {
    let mut moves = [GoldMove::Store, GoldMove::StoreForGuild, GoldMove::Drop].into_iter();
    modal.0 = moves.find(|&goes| purses.most(goes).is_some());
}

/// Draw the box when there is something new to ask. On its first opening the file of its layout
/// may still be loading, so a box that is not drawn yet is tried again each frame.
pub fn sync_gold_modal(
    modal: Res<GoldModal>,
    existing: Query<Entity, With<GoldModalRoot>>,
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
) {
    if modal.is_changed() {
        for entity in existing.iter() {
            boxes.commands.entity(entity).insert(StorageClosing);
        }
        if modal.0.is_none() && !existing.is_empty() {
            focus.clear();
        }
    } else if !existing.is_empty() {
        return;
    }
    let Some(goes) = modal.0 else {
        return;
    };
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    let root = (GoldModalRoot, Name::from("Gold Modal"));
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let Some(asked) = boxes.open(root, SIZE, title) else {
        return;
    };

    let (caption, answer) = match goes {
        GoldMove::Store | GoldMove::StoreForGuild => (
            ("UIIT_STT_DEPOSITMONEY", "Deposit"),
            ("UIIT_STT_DEPOSIT", "Deposit"),
        ),
        GoldMove::Take | GoldMove::TakeFromGuild => (
            ("UIIT_STT_WITHDRAWMONEY", "Taken"),
            ("UIIT_STT_WITHDRAW", "Take"),
        ),
        GoldMove::Offer | GoldMove::Drop => (
            ("UIIT_STT_AMOUNT_MONEY", "Amount"),
            ("UIIT_CTL_CONFIRM", "Confirm"),
        ),
    };
    let cancel = ("UIIT_CTL_CANCEL", "Cancel");
    for (id, text) in [(CAPTION, caption), (OK, answer), (CANCEL, cancel)] {
        change(&mut controls, id, "Text", Value::Str(boxes.word(text)));
    }
    // The file has the amount at the bottom left, where the stall counts its pieces. Gold goes
    // into the line under the caption, whose picture has a frame for it.
    let place = Value::Rect {
        x: 121,
        y: 66,
        width: 121,
        height: 24,
    };
    change(&mut controls, AMOUNT, "Rect", place);
    change(&mut controls, AMOUNT, "DDJ", Value::Str(String::new()));

    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    let [picture, ok, cancel, line] = [PICTURE, OK, CANCEL, AMOUNT].map(|id| drawn.by_id[&id]);
    boxes.picture(picture, PICTURE_DDJ.into());
    boxes.button(ok, "ifcommon/com_button").observe(on_ok);
    boxes
        .button(cancel, "ifcommon/com_button")
        .observe(on_cancel);
    let enter = (goes != GoldMove::Drop).then_some(ok);
    boxes.answers(&asked, enter, cancel);
    let amount = if goes == GoldMove::Offer { 1 } else { 0 };
    let mut field = boxes.number_field(line, amount, GOLD_MAX);
    let field = field.insert(GoldField).id();
    focus.set(field, FocusCause::Navigated);
}

/// The box goes with the window that asked for it, and with the lock of our offer. A number above
/// what there is becomes what there is.
pub fn watch_gold_modal(
    purses: Purses,
    mut fields: Query<&mut EditableText, With<GoldField>>,
    mut modal: ResMut<GoldModal>,
) {
    let Some(goes) = modal.0 else {
        return;
    };
    let Some(most) = purses.most(goes) else {
        modal.0 = None;
        return;
    };
    if let Ok(field) = fields.single_mut() {
        read_number(field, most);
    }
}

/// Enter throws no gold away `[F OpenVSRO, e404152d5: CIFMessageBox::HandleMessageBoxKey]`, and
/// typed in the box it is not for the chat either.
pub fn keep_enter_from_throwing(
    keys: Res<ButtonInput<KeyCode>>,
    modal: Res<GoldModal>,
    fields: Query<(), With<GoldField>>,
    focus: Res<InputFocus>,
    mut consumed: ResMut<EnterConsumed>,
) {
    let typed = focus.get().is_some_and(|field| fields.contains(field));
    if modal.0 == Some(GoldMove::Drop) && typed && enter_pressed(&keys) {
        consumed.claim();
    }
}

/// Nothing is asked of the server for no gold at all.
fn on_ok(
    _: On<Activate>,
    purses: Purses,
    out: NetOut,
    mut fields: Query<&mut EditableText, With<GoldField>>,
    mut modal: ResMut<GoldModal>,
    mut pending: ResMut<PendingStorageOp>,
) {
    let Some(goes) = modal.0.take() else {
        return;
    };
    let (Some(most), Ok(field)) = (purses.most(goes), fields.single_mut()) else {
        return;
    };
    let amount = read_number(field, most).unwrap_or(0);
    if amount == 0 {
        return;
    }
    let request = match goes {
        GoldMove::Store => Request::InventoryGoldToStorage(StorageGoldPutRequest { amount }),
        GoldMove::Take => Request::StorageGoldToInventory(StorageGoldTakeRequest { amount }),
        GoldMove::StoreForGuild => Request::InventoryGoldToGuildStorage(
            GuildStorageGoldPutRequest(StorageGoldPutRequest { amount }),
        ),
        GoldMove::TakeFromGuild => Request::GuildStorageGoldToInventory(
            GuildStorageGoldTakeRequest(StorageGoldTakeRequest { amount }),
        ),
        GoldMove::Offer => Request::InventoryGoldToExchange(ExchangeGoldRequest { amount }),
        GoldMove::Drop => Request::DropGold(GoldDropRequest { amount }),
    };
    info!("storage: sending {request:?}");
    if out.send(request) {
        // Only the player's own storage waits for its answer. Armed for another, it would take
        // the next answer for its own.
        match goes {
            GoldMove::Store => pending.0 = Some(StorageOp::GoldDeposit),
            GoldMove::Take => pending.0 = Some(StorageOp::GoldWithdraw),
            _ => {}
        }
    }
}

fn on_cancel(_: On<Activate>, mut modal: ResMut<GoldModal>) {
    modal.0 = None;
}

#[cfg(test)]
mod test {
    use bevy::text::TextEdit;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::sent_by;
    use crate::plugins::hud::focus::{HudDialog, HudWindow};
    use crate::plugins::hud::guild_storage::model::GuildStorageSession;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes};
    use crate::plugins::hud::storage::model::StorageSession;
    use crate::plugins::hud::storage::ui::despawn_closing_storage;
    use crate::plugins::hud::store::model::StoreSession;

    fn holding(gold: u64) -> Inventory {
        Inventory { gold, ..default() }
    }

    /// What is open beside the bag.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Beside {
        Nothing,
        Storage,
        GuildStorage,
        Trade,
        LockedTrade,
        Stall,
        Shop,
    }

    /// The storage holds 70 gold and the guild's 90.
    fn open(app: &mut App, beside: Beside) {
        let (npc, npc_id) = (Entity::PLACEHOLDER, 1);
        let storage = || StorageSession {
            npc,
            npc_id,
            title: default(),
        };
        app.insert_resource(StorageState {
            session: (beside == Beside::Storage).then(storage),
            items: holding(70),
            ..default()
        });
        let guild = || GuildStorageSession { npc, npc_id };
        app.insert_resource(GuildStorageState {
            session: (beside == Beside::GuildStorage).then(guild),
            items: holding(90),
            ..default()
        });
        let trade = |own_confirmed| ExchangeSession {
            own_confirmed,
            ..default()
        };
        app.insert_resource(ExchangeState {
            session: match beside {
                Beside::Trade => Some(trade(false)),
                Beside::LockedTrade => Some(trade(true)),
                _ => None,
            },
        });
        app.insert_resource(StallState {
            open: beside == Beside::Stall,
            ..default()
        });
        let shop = || StoreSession {
            npc,
            npc_id,
            title: default(),
            layout: default(),
            tab: 0,
            page: 0,
        };
        app.insert_resource(StoreState {
            session: (beside == Beside::Shop).then(shop),
            ..default()
        });
    }

    /// The box for one move, with `bag` gold in the bag.
    fn asked(goes: GoldMove, bag: u64) -> App {
        let mut app = box_app();
        let beside = match goes {
            GoldMove::Store | GoldMove::Take => Beside::Storage,
            GoldMove::StoreForGuild | GoldMove::TakeFromGuild => Beside::GuildStorage,
            GoldMove::Offer => Beside::Trade,
            GoldMove::Drop => Beside::Nothing,
        };
        open(&mut app, beside);
        app.world_mut().spawn((Player, holding(bag)));
        app.insert_resource(GoldModal(Some(goes)))
            .init_resource::<PendingStorageOp>()
            .add_systems(Update, (sync_gold_modal, watch_gold_modal).chain());
        app.update();
        file_comes(&mut app, SECTION, SHOWN);
        app
    }

    fn type_into(app: &mut App, number: &str) {
        let world = app.world_mut();
        let mut fields = world.query_filtered::<&mut EditableText, With<GoldField>>();
        *fields.single_mut(world).expect("one field") = EditableText::new(number);
    }

    fn text_on(world: &mut World, id: i32) -> Option<String> {
        let control = control(world, id)?;
        let on_it = world.get::<Children>(control)?.iter();
        let mut texts = on_it.filter_map(|child| world.get::<Text>(child));
        texts.next().map(|text| text.0.clone())
    }

    /// `[F OpenVSRO, e404152d5: CIFInventory::SetupGoldDialog]`
    #[test]
    fn the_box_asks_what_its_button_is_for() {
        for (goes, caption, answer, amount) in [
            (GoldMove::Store, "Deposit", "Deposit", "0"),
            (GoldMove::Take, "Taken", "Take", "0"),
            (GoldMove::StoreForGuild, "Deposit", "Deposit", "0"),
            (GoldMove::TakeFromGuild, "Taken", "Take", "0"),
            (GoldMove::Offer, "Amount", "Confirm", "1"),
            (GoldMove::Drop, "Amount", "Confirm", "0"),
        ] {
            let mut app = asked(goes, 500);
            let world = app.world_mut();
            assert_eq!(
                text_on(world, CAPTION).as_deref(),
                Some(caption),
                "{goes:?}"
            );
            assert_eq!(text_on(world, OK).as_deref(), Some(answer), "{goes:?}");
            let mut fields = world.query_filtered::<(Entity, &EditableText), With<GoldField>>();
            let (field, typed) = fields.single(world).expect("one field");
            assert_eq!(typed.value().to_string(), amount, "{goes:?}");
            assert_eq!(world.resource::<InputFocus>().get(), Some(field));
        }
    }

    #[test]
    fn gold_is_moved_up_to_what_there_is() {
        let store = |amount| Request::InventoryGoldToStorage(StorageGoldPutRequest { amount });
        let take = |amount| Request::StorageGoldToInventory(StorageGoldTakeRequest { amount });
        let offer = |amount| Request::InventoryGoldToExchange(ExchangeGoldRequest { amount });
        let drop = |amount| Request::DropGold(GoldDropRequest { amount });
        let for_guild = StorageGoldPutRequest { amount: 500 };
        let for_guild = Request::InventoryGoldToGuildStorage(GuildStorageGoldPutRequest(for_guild));
        let from_guild = StorageGoldTakeRequest { amount: 90 };
        let from_guild =
            Request::GuildStorageGoldToInventory(GuildStorageGoldTakeRequest(from_guild));
        let (stored, taken) = (Some(StorageOp::GoldDeposit), Some(StorageOp::GoldWithdraw));
        for (goes, bag, typed, want, waits) in [
            (GoldMove::Store, 500, "100", Some(store(100)), stored),
            (GoldMove::Store, 500, "900", Some(store(500)), stored),
            (
                GoldMove::Store,
                u64::MAX,
                "1500000000",
                Some(store(GOLD_MAX)),
                stored,
            ),
            (GoldMove::Store, 500, "0", None, None),
            (GoldMove::Store, 500, "", None, None),
            (GoldMove::Take, 500, "900", Some(take(70)), taken),
            (GoldMove::StoreForGuild, 500, "900", Some(for_guild), None),
            (GoldMove::TakeFromGuild, 500, "900", Some(from_guild), None),
            (GoldMove::Offer, 500, "900", Some(offer(500)), None),
            (GoldMove::Offer, 0, "1", None, None),
            (GoldMove::Drop, 500, "900", Some(drop(500)), None),
            (
                GoldMove::Drop,
                u64::MAX,
                "900000000",
                Some(drop(DROP_MAX)),
                None,
            ),
        ] {
            let mut app = asked(goes, bag);
            type_into(&mut app, typed);
            let (connection, _peer) = SilkroadConnection::loopback();
            let world = app.world_mut();
            world.spawn((connection, AgentConnection));
            let entity = control(world, OK).expect("the box is drawn");
            world.trigger(Activate { entity });

            let mut servers = world.query::<&SilkroadConnection>();
            let sent = servers.single(world).expect("one server").queued();
            let want = want.map_or_else(Vec::new, |request| {
                sent_by(move |out: NetOut| {
                    out.send(request.clone());
                })
            });
            let case = format!("{goes:?}: {typed:?} of {bag}");
            assert_eq!(sent, want, "{case}");
            assert_eq!(world.resource::<PendingStorageOp>().0, waits, "{case}");
            assert_eq!(world.resource::<GoldModal>().0, None, "{case}");
        }
    }

    #[test]
    fn a_number_above_what_there_is_becomes_it() {
        let mut app = asked(GoldMove::Take, 500);
        type_into(&mut app, "900");
        app.update();

        let world = app.world_mut();
        let mut fields = world.query_filtered::<&EditableText, With<GoldField>>();
        let edits = &fields.single(world).expect("one field").pending_edits;
        let corrected = [TextEdit::SelectAll, TextEdit::Insert("70".into())];
        assert!(edits.ends_with(&corrected), "{edits:?}");
    }

    /// Escape answers it too, and the box is gone.
    #[test]
    fn the_box_closes_unanswered() {
        let mut app = asked(GoldMove::Take, 500);
        app.add_systems(PostUpdate, despawn_closing_storage);
        let world = app.world_mut();
        let mut boxes = world.query::<&HudWindow>();
        let entity = boxes.single(world).expect("one box").close_button;
        world.trigger(Activate { entity });
        app.update();

        let world = app.world_mut();
        assert!(boxes.single(world).is_err(), "still on the screen");
        assert_eq!(world.resource::<InputFocus>().get(), None);
    }

    /// `[F OpenVSRO, e404152d5: CIFMessageBox::HandleMessageBoxKey]`
    #[test]
    fn enter_moves_gold_but_throws_none_away() {
        for (goes, answers) in [(GoldMove::Store, true), (GoldMove::Drop, false)] {
            let mut app = asked(goes, 500);
            let mut keys = ButtonInput::default();
            keys.press(KeyCode::Enter);
            app.insert_resource(keys)
                .init_resource::<EnterConsumed>()
                .add_systems(Update, keep_enter_from_throwing);
            app.update();

            let world = app.world_mut();
            let mut boxes = world.query::<&HudDialog>();
            assert_eq!(boxes.single(world).is_ok(), answers, "{goes:?}");
            assert_eq!(world.resource::<EnterConsumed>().0, !answers, "{goes:?}");
        }
    }

    /// Whether some other window is open says nothing about the box.
    #[test]
    fn the_box_closes_with_the_window_that_asked_for_it() {
        for (goes, beside, stays) in [
            (GoldMove::Store, Beside::Storage, true),
            (GoldMove::Take, Beside::Storage, true),
            (GoldMove::Take, Beside::GuildStorage, false),
            (GoldMove::StoreForGuild, Beside::GuildStorage, true),
            (GoldMove::TakeFromGuild, Beside::GuildStorage, true),
            (GoldMove::TakeFromGuild, Beside::Storage, false),
            (GoldMove::Offer, Beside::Trade, true),
            (GoldMove::Offer, Beside::LockedTrade, false),
            (GoldMove::Offer, Beside::Storage, false),
            (GoldMove::Drop, Beside::Nothing, true),
            (GoldMove::Drop, Beside::Trade, false),
        ] {
            let mut app = App::new();
            open(&mut app, beside);
            app.insert_resource(GoldModal(Some(goes)))
                .add_systems(Update, watch_gold_modal);
            app.update();
            let asks = app.world().resource::<GoldModal>().0.is_some();
            assert_eq!(asks, stays, "{goes:?} beside {beside:?}");
        }
    }

    #[test]
    fn the_gold_button_of_the_bag_serves_what_is_open() {
        for (beside, want) in [
            (Beside::Nothing, Some(GoldMove::Drop)),
            (Beside::Storage, Some(GoldMove::Store)),
            (Beside::GuildStorage, Some(GoldMove::StoreForGuild)),
            (Beside::Trade, None),
            (Beside::LockedTrade, None),
            (Beside::Stall, None),
            (Beside::Shop, None),
        ] {
            let mut app = App::new();
            open(&mut app, beside);
            app.init_resource::<GoldModal>();
            let world = app.world_mut();
            let entity = world.spawn_empty().observe(on_bag_gold_button).id();
            world.trigger(Activate { entity });
            assert_eq!(world.resource::<GoldModal>().0, want, "{beside:?}");
        }
    }
}
