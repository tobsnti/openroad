//! Player-to-player exchange (trade) session state + the two-stage lock.
//!
//! Idea: the server owns the whole trade. 0x3085 opens the window against a
//! partner's spawn id; from then on the *partner's* half is render-only mirror
//! state, replaced wholesale out of 0x308C (items) and 0x3089 (gold), and our
//! own half is never applied optimistically. The lock is deliberately two
//! stage — it is the original's anti-scam core: 0x7082 confirms (locks) our
//! offer, and approve (0x7083) is only offered once the *partner* has
//! confirmed too, so neither side can swap an item out after the other has
//! agreed. 0x3087 completes the trade, 0x3088 aborts it, and closing the
//! window is a protocol act (0x7084) rather than a UI hide.
//!
//! Staging our own items and gold is not an exchange opcode at all: it rides
//! 0x7034/0xB034 sub-ops 4/5/13 (`hud::exchange::offer`). The server answers an item
//! put in or taken back with the whole list of our side in 0x308C, and gold in
//! 0xB034.
//!
//! Wire layouts: `packets::agent::exchange`. Lifecycle + xBot citations:
//! `docs/re/systems/exchange.md`. Window layout: `docs/re/ui/exchange-window.md`.

use bevy::prelude::*;

use packets::agent::character_data::InventoryItem;
use packets::agent::ingame::ExchangeInviteResponse;

use packets::agent::exchange::{
    ExchangeApproveResponse, ExchangeCanceled, ExchangeConfirmResponse, ExchangeExitResponse,
    ExchangeGoldUpdate, ExchangeItemsUpdate, ExchangeStarted, StagedItem,
};
use packets::agent::inventory::{InventoryOperationResponse, InventoryOperationResult};

use crate::plugins::error_text::Refusal;
use crate::plugins::hud::slot::ShownItem;
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::textdata::{ClientItemData, ClientUiStrings};

/// Slots per side. `ifexchange.txt` declares 12 per pane (ids 100-111 and
/// 200-211); the 0x308C capacity-12 assumption in `docs/re/systems/exchange.md`
/// §9.9 is the same number seen from the wire.
pub const EXCHANGE_SLOTS: usize = 12;

/// `UIIT_MSG_DEAL_ASKING`, textuisystem L1714 — the inviter's own "waiting for
/// an answer" line, with `%s` for the target. The invitee's side of the same
/// exchange is `UIIT_MSG_DEAL_ASK` (L1713), which `hud::petition` uses.
pub const DEAL_ASKING: (&str, &str) = ("UIIT_MSG_DEAL_ASKING", "Applying for a trade to [%s].");

/// The open trade, or `None` when no window is up.
#[derive(Resource, Default)]
pub struct ExchangeState {
    pub session: Option<ExchangeSession>,
}

/// One trade. Everything here is server-pushed; nothing is predicted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExchangeSession {
    /// The partner's spawn unique id (0x3085, or 0xB081 on the inviter's
    /// side), used to reject a 0x308C that describes somebody else.
    pub partner_unique_id: u32,
    /// Who trades, looked up once when the trade opens, as the original does
    /// when its window shows (`[F OpenVSRO, e404152d5: CIFExchange::SetVisible]`).
    pub names: TradeNames,
    /// Replaced wholesale on every 0x308C — the original mirrors the peer's
    /// pane rather than diffing it.
    pub partner_items: Vec<InventoryItem>,
    /// What each cell of the partner's pane shows, by number in the offer,
    /// worked out from the tables when the list arrives.
    pub partner_cells: [Option<ShownItem>; EXCHANGE_SLOTS],
    pub partner_gold: u64,
    /// Our own offer, replaced wholesale like the partner's.
    pub own_items: Vec<StagedItem>,
    /// The cells of our own pane, as the partner's.
    pub own_cells: [Option<ShownItem>; EXCHANGE_SLOTS],
    pub own_gold: u64,
    /// We sent 0x7082 and the server acked it: our offer is locked.
    pub own_confirmed: bool,
    /// The peer sent theirs (0x3086).
    pub partner_confirmed: bool,
    pub own_approved: bool,
}

impl ExchangeSession {
    pub(crate) fn new(partner_unique_id: u32) -> Self {
        ExchangeSession {
            partner_unique_id,
            ..default()
        }
    }

    /// Confirm is offered until our own side locks. There is no unconfirm
    /// opcode in the family — backing out after the lock means exiting
    /// (`docs/re/systems/exchange.md` §3, "No unconfirm opcode").
    pub fn can_confirm(&self) -> bool {
        !self.own_confirmed
    }

    /// The anti-scam gate: approve is enabled only once **both** sides are
    /// locked (`InfoManager.cs:1073-1074`). Gating on our own confirm alone
    /// would let the partner restage after we approved, which is precisely the
    /// fraud the two-stage flow exists to prevent.
    pub fn can_approve(&self) -> bool {
        self.own_confirmed && self.partner_confirmed && !self.own_approved
    }

    /// Vanilla reuses one button pair: the action button reads "Confirm" until
    /// our side is locked and "Approve" afterwards (`InfoManager.cs:1068-1080`).
    pub fn awaiting_approve(&self) -> bool {
        self.own_confirmed
    }

    /// Items and gold go in and out only before our own lock.
    pub fn offer_open(&self) -> bool {
        !self.own_confirmed
    }

    /// Whether the item in the bag's `slot` lies in our offer. It leaves the
    /// bag when the trade completes, and is out of reach until then.
    pub fn offers(&self, slot: u8) -> bool {
        self.own_items.iter().any(|own| own.bag_slot == slot)
    }
}

/// The title of each pane, as the window shows it
/// (`[F OpenVSRO, e404152d5: CIFExchange::RefreshNames]`). Empty for one who
/// is not there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TradeNames {
    pub own_line: String,
    pub partner_line: String,
}

/// `[F OpenVSRO, e404152d5: CIFExchange::BuildNameLine]`
pub fn owner_line(name: &str, guild: Option<&str>, ui_strings: &ClientUiStrings) -> String {
    let none = ui_strings.get_or("UIIT_STT_WITH_OUT_GUILD", "Did not join any guild");
    ui_strings
        .get_or("UIIT_STT_SOMEONESITEM_GUILD", "[%s - %s]'s item")
        .replacen("%s", name, 1)
        .replacen("%s", guild.unwrap_or(none), 1)
}

/// What each cell of a pane shows: the item of its number in the offer. One
/// the tables have no picture for leaves its cell empty.
fn cells<'a>(
    items: impl IntoIterator<Item = &'a InventoryItem>,
    item_data: &ClientItemData,
) -> [Option<ShownItem>; EXCHANGE_SLOTS] {
    let mut shown: [Option<ShownItem>; EXCHANGE_SLOTS] = Default::default();
    for item in items {
        if let Some(cell) = shown.get_mut(usize::from(item.slot)) {
            *cell = ShownItem::of(item, item_data);
        }
    }
    shown
}

/// The transitions, one per packet. They are pure, so a test needs no app
/// (KONZEPT/06 §6.4.1). What the state cannot do itself stays with
/// `super::net`, which reads the packets: it looks up who trades, tells a
/// refusal and settles the bag.
impl ExchangeState {
    /// Open the trade against `partner`, unless it is already open: a server
    /// may announce one trade on both 0xB081 and 0x3085 (ours did), and the
    /// second must not wipe what the first opened. `names` looks up who
    /// trades, for a new trade only.
    fn open_trade(&mut self, partner: u32, names: impl FnOnce(u32) -> TradeNames) {
        if self.session.as_ref().map(|s| s.partner_unique_id) != Some(partner) {
            self.session = Some(ExchangeSession {
                names: names(partner),
                ..ExchangeSession::new(partner)
            });
        }
    }

    /// 0x3085 — the trade opened against `partner_unique_id` (the target's side).
    pub fn apply_started(&mut self, msg: &ExchangeStarted, names: impl FnOnce(u32) -> TradeNames) {
        info!(
            "exchange: started with partner {} (0x3085)",
            msg.partner_unique_id
        );
        self.open_trade(msg.partner_unique_id, names);
    }

    /// 0x308C — the offer of one side, replaced wholesale. The list of our own
    /// side also says where each item lies in our bag.
    pub fn apply_items(&mut self, msg: &ExchangeItemsUpdate, item_data: &ClientItemData) {
        let Some(session) = self.session.as_mut() else {
            warn!("exchange: 0x308C with no open trade — ignored");
            return;
        };
        if msg.player_unique_id != session.partner_unique_id {
            match msg.own_items(item_data) {
                Some(items) => {
                    session.own_cells = cells(items.iter().map(|own| &own.item), item_data);
                    session.own_items = items;
                }
                None => warn!("exchange: could not decode our own offer — pane left unchanged"),
            }
            return;
        }
        let Some(items) = msg.items(item_data) else {
            // A partial list would misrepresent what the peer is offering, so
            // the accessor returns None rather than a prefix.
            warn!("exchange: could not decode the partner's staged items — pane left unchanged");
            return;
        };
        if items.len() > EXCHANGE_SLOTS {
            // The 12-slot capacity is [S], inferred from the window grid
            // rather than observed (docs/re/systems/exchange.md §9.9). If the
            // server ever exceeds it, that assumption is wrong and the extra
            // records would render nowhere — so say so instead of dropping
            // them silently.
            warn!(
                "exchange: partner staged {} items but the vanilla pane holds {} — \
                 capacity assumption refuted, capture packet_dump/0x308C.log",
                items.len(),
                EXCHANGE_SLOTS
            );
        }
        debug!("exchange: partner staged {} item(s)", items.len());
        session.partner_cells = cells(&items, item_data);
        session.partner_items = items;
    }

    /// 0x3089 — the partner's staged gold. Its item form changes nothing here:
    /// the partner's pane is replaced wholesale by 0x308C.
    pub fn apply_partner_gold(&mut self, msg: &ExchangeGoldUpdate) {
        let Some(session) = self.session.as_mut() else {
            warn!("exchange: 0x3089 with no open trade — ignored");
            return;
        };
        match msg {
            ExchangeGoldUpdate::Gold(gold) => {
                debug!("exchange: partner staged {gold} gold");
                session.partner_gold = *gold;
            }
            other => debug!("exchange: 0x3089 {other:?} — no gold"),
        }
    }

    /// 0xB034 op 13 — our own staged gold. A refusal is told by
    /// `inventory::model::on_inventory_operation_response`.
    pub fn apply_own_gold(&mut self, msg: &InventoryOperationResponse) {
        let Some(InventoryOperationResult::InventoryGoldToExchange { amount }) = msg.operation
        else {
            return;
        };
        if let Some(session) = self.session.as_mut() {
            session.own_gold = amount;
        }
    }

    /// 0x3086 — the partner locked their offer.
    pub fn apply_partner_confirmed(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        info!("exchange: partner confirmed (0x3086)");
        session.partner_confirmed = true;
    }

    /// 0xB082 — ack for our confirm. Only a successful ack locks our side; a
    /// refusal must leave the window editable, or the player is stuck.
    pub fn apply_confirm_response(&mut self, msg: &ExchangeConfirmResponse) -> Option<Refusal> {
        let session = self.session.as_mut()?;
        if msg.result == 1 {
            info!("exchange: our offer is locked (0xB082)");
            session.own_confirmed = true;
            return None;
        }
        warn!(
            "exchange: confirm refused (0xB082 code {:?})",
            msg.error_code
        );
        msg.error_code.map(Refusal::ItemOperation)
    }

    /// 0xB083 — ack for our approve.
    pub fn apply_approve_response(&mut self, msg: &ExchangeApproveResponse) -> Option<Refusal> {
        let session = self.session.as_mut()?;
        if msg.result == 1 {
            info!("exchange: approved, waiting for the partner (0xB083)");
            session.own_approved = true;
            return None;
        }
        warn!(
            "exchange: approve refused (0xB083 code {:?})",
            msg.error_code
        );
        msg.error_code.map(Refusal::ItemOperation)
    }

    /// 0x3087 — the trade went through, and the trade it closes comes back for
    /// the client to apply the transfer locally ([`settle`]).
    ///
    /// Gold is deliberately **not** touched here. The server sends the
    /// authoritative new total separately (0x304E), and applying the staged
    /// amounts on top of it double-counts — the same trap that made a storage
    /// deposit read as twice the gold until a relog (see
    /// `hud/storage/model.rs::on_storage_response`).
    pub fn apply_completed(&mut self) -> Option<ExchangeSession> {
        let session = self.session.take()?;
        info!(
            "exchange: completed (0x3087) — {} item(s) in, {} out",
            session.partner_items.len(),
            session.own_items.len()
        );
        Some(session)
    }

    /// 0x3088 — the trade was called off by the peer or the server. The code
    /// says which.
    pub fn apply_canceled(&mut self, msg: &ExchangeCanceled) -> Option<Refusal> {
        if self.session.take().is_some() {
            info!("exchange: cancelled (0x3088, reason {:?})", msg.code);
        }
        msg.code.map(Refusal::ItemOperation)
    }

    /// 0xB084 — ack for our exit. The window closes on the ack, not on the
    /// click, so a refused exit keeps the trade visible instead of desyncing us
    /// from a trade the server still considers open.
    pub fn apply_exit_response(&mut self, msg: &ExchangeExitResponse) -> Option<Refusal> {
        if msg.result != 1 {
            warn!(
                "exchange: exit refused (0xB084 code {:?}) — window stays open",
                msg.error_code
            );
            return msg.error_code.map(Refusal::ItemOperation);
        }
        if self.session.take().is_some() {
            info!("exchange: exited (0xB084)");
        }
        None
    }

    /// 0xB081 — the inviter's side of our own 0x7081.
    ///
    /// `Accepted` opens the trade: a vSRO server sends the inviter no 0x3085
    /// (see [`ExchangeInviteResponse`]). A refusal is told as every other of
    /// the trade.
    pub fn apply_invite_response(
        &mut self,
        msg: &ExchangeInviteResponse,
        names: impl FnOnce(u32) -> TradeNames,
    ) -> Option<Refusal> {
        match msg {
            ExchangeInviteResponse::Accepted { unique_id } => {
                info!("exchange: {unique_id} accepted, trade open (0xB081)");
                self.open_trade(*unique_id, names);
                None
            }
            ExchangeInviteResponse::Refused { error } => {
                warn!("exchange: invite refused (0xB081 code {error:#06x})");
                Some(Refusal::ItemOperation(*error))
            }
            ExchangeInviteResponse::Other(result) => {
                warn!("exchange: invite answered with result {result} and no code (0xB081)");
                None
            }
        }
    }
}

/// Our own staged records leave the bag and the partner's land in its free
/// slots (`InfoManager.cs:967-1001`), first come, first slot. Free is what was
/// free before the trade: the slots ours leave stay empty. The vSRO server
/// placed the items of both traders of 2026-08-20 so (their 0x3013 before and
/// after) `[V capture, peer vSRO]`. Whether every item had room.
pub(super) fn settle(inventory: &mut Inventory, session: &ExchangeSession) -> bool {
    let free: Vec<u8> = (BAG_FIRST_SLOT..inventory.size())
        .filter(|slot| inventory.get(*slot).is_none())
        .collect();
    for own in &session.own_items {
        inventory.take_slot(own.bag_slot);
    }
    for (item, slot) in session.partner_items.iter().zip(&free) {
        let mut item = item.clone();
        item.slot = *slot;
        inventory.gain_item(item);
    }
    session.partner_items.len() <= free.len()
}

#[cfg(test)]
pub(crate) mod test {
    use std::collections::HashMap;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::features::exchange::net::{
        on_exchange_canceled, on_exchange_started, on_invite_response, on_items, on_own_gold,
    };
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::net::entities::{DisplayName, NetworkEntities, NetworkId};
    use crate::plugins::net::guild::GuildRoster;
    use crate::plugins::player::Player;
    use crate::plugins::textdata::Tables;
    use packets::agent::character_data::{ItemTypeData, RentInfo};
    use packets::agent::spawn_reader::GuildTag;

    pub fn item(slot: u8, ref_id: u32) -> InventoryItem {
        InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id,
            data: ItemTypeData::Expendable {
                stack_count: 1,
                assimilation_prob: None,
                mag_params: vec![],
            },
        }
    }

    /// Declining an invite, refusing a step and calling the trade off each
    /// come with a code, and the player reads what it means.
    #[test]
    fn every_refusal_of_a_trade_is_told() {
        let mut app = App::new();
        app.init_resource::<ExchangeState>()
            .init_resource::<NetworkEntities>()
            .init_resource::<GuildRoster>()
            .init_resource::<Tables>()
            .add_message::<ExchangeInviteResponse>()
            .add_message::<ExchangeCanceled>()
            .add_message::<Refusal>()
            .add_systems(Update, (on_invite_response, on_exchange_canceled).chain());
        app.world_mut()
            .write_message(ExchangeInviteResponse::Refused { error: 0x1828 });
        app.world_mut()
            .write_message(ExchangeCanceled { code: Some(0x182C) });
        app.update();

        let told = refusals_told(&mut app);
        assert_eq!(
            told,
            [
                Refusal::ItemOperation(0x1828),
                Refusal::ItemOperation(0x182C)
            ]
        );
        assert!(told.iter().all(|refusal| refusal.row().is_some()));
    }

    /// A vSRO server opens the inviter's trade with 0xB081 alone — openroad
    /// waited for a 0x3085 that never came. Our stub announced the trade on
    /// both, so the second announcement must keep what the first opened. The
    /// trade names both traders when it opens.
    #[test]
    fn the_inviters_trade_opens_on_0xb081_and_a_repeat_keeps_it() {
        let mut app = App::new();
        app.init_resource::<ExchangeState>()
            .init_resource::<NetworkEntities>()
            .init_resource::<GuildRoster>()
            .init_resource::<Tables>()
            .add_message::<Refusal>()
            .add_message::<ExchangeInviteResponse>()
            .add_message::<ExchangeStarted>()
            .add_systems(Update, (on_invite_response, on_exchange_started));
        app.world_mut()
            .spawn((Player, DisplayName(String::from("Ann"))));
        app.world_mut().spawn((
            NetworkId(7),
            DisplayName(String::from("Bob")),
            GuildTag {
                name: String::from("Foxes"),
                granted_nick: String::new(),
            },
        ));

        app.world_mut()
            .write_message(ExchangeInviteResponse::Accepted { unique_id: 7 });
        app.update();
        let state = app.world_mut().resource_mut::<ExchangeState>();
        let session = state
            .into_inner()
            .session
            .as_mut()
            .expect("no trade opened");
        assert_eq!(session.partner_unique_id, 7);
        assert_eq!(
            session.names,
            TradeNames {
                own_line: String::from("[Ann - Did not join any guild]'s item"),
                partner_line: String::from("[Bob - Foxes]'s item"),
            }
        );
        session.own_confirmed = true;

        app.world_mut().write_message(ExchangeStarted {
            partner_unique_id: 7,
        });
        app.update();
        let session = app.world().resource::<ExchangeState>().session.clone();
        assert!(
            session.expect("the trade closed").own_confirmed,
            "0x3085 reset the open trade"
        );
    }

    #[test]
    fn a_pane_names_its_owner_and_the_guild() {
        let strings = ClientUiStrings::default();
        let ann = |guild| owner_line("Ann", guild, &strings);
        assert_eq!(ann(Some("Foxes")), "[Ann - Foxes]'s item");
        assert_eq!(ann(None), "[Ann - Did not join any guild]'s item");
    }

    /// The anti-scam gate is the whole point of the two-stage lock: approve
    /// must stay closed until BOTH sides are locked, so the partner cannot
    /// restage after we agreed.
    #[test]
    fn approve_opens_only_after_both_sides_confirmed() {
        let mut session = ExchangeSession::new(7);
        assert!(session.can_confirm());
        assert!(!session.can_approve());

        session.partner_confirmed = true;
        assert!(
            !session.can_approve(),
            "the partner's confirm alone must not open approve"
        );

        session.partner_confirmed = false;
        session.own_confirmed = true;
        assert!(
            !session.can_approve(),
            "our own confirm alone must not open approve"
        );
        assert!(!session.can_confirm(), "confirm is spent once locked");
        assert!(session.awaiting_approve());
        assert!(!session.offer_open(), "the offer is locked");

        session.partner_confirmed = true;
        assert!(session.can_approve());

        session.own_approved = true;
        assert!(!session.can_approve(), "approve is sent once");
    }

    /// A list replaces the side it names and leaves the other, and each cell
    /// shows the item of its number. Gold of our own comes in the answer to the
    /// request.
    #[test]
    fn each_side_shows_what_the_server_says_it_offers() {
        let mut columns = vec![String::from("0"); 161];
        // a potion, 3/3/1/1, with its picture and stacks of up to 50
        for (column, value) in [(9, "3"), (10, "3"), (11, "1"), (12, "1")]
            .into_iter()
            .chain([(54, "item\\etc\\potion.ddj"), (57, "50")])
        {
            columns[column] = String::from(value);
        }
        let row = crate::assets::textdata::test_row(columns);
        let items = ClientItemData::from_data(ItemData(HashMap::from([(42, row)])));
        let offered = |bag_slot, number| StagedItem {
            bag_slot,
            item: item(number, 42),
        };
        let ours = |offer: &[StagedItem]| ExchangeItemsUpdate::for_owner(1, offer, &items);
        let both = ours(&[offered(20, 0), offered(21, 1)]).expect("potions");
        let one_back = ours(&[offered(21, 0)]).expect("a potion");
        let theirs = ExchangeItemsUpdate::for_partner(7, &[offered(13, 0)], &items);

        let mut app = App::new();
        app.insert_resource(ExchangeState {
            session: Some(ExchangeSession::new(7)),
        })
        .insert_resource(Tables {
            item_data: items,
            ..default()
        })
        .add_message::<ExchangeItemsUpdate>()
        .add_message::<InventoryOperationResponse>()
        .add_systems(Update, (on_items, on_own_gold));

        app.world_mut().write_message(both);
        app.world_mut().write_message(theirs.expect("a potion"));
        app.update();
        let session = app.world().resource::<ExchangeState>().session.clone();
        let potion = ShownItem {
            icon: String::from("media://icon/item/etc/potion.ddj"),
            count: Some(1),
        };
        let first = |n: usize| {
            let mut cells: [Option<ShownItem>; EXCHANGE_SLOTS] = Default::default();
            cells[..n].fill(Some(potion.clone()));
            cells
        };
        let mut want = ExchangeSession {
            own_items: vec![offered(20, 0), offered(21, 1)],
            own_cells: first(2),
            partner_items: vec![item(0, 42)],
            partner_cells: first(1),
            ..ExchangeSession::new(7)
        };
        assert_eq!(session.as_ref(), Some(&want));

        app.world_mut().write_message(one_back);
        app.world_mut().write_message(InventoryOperationResponse {
            result: 1,
            operation: Some(InventoryOperationResult::InventoryGoldToExchange { amount: 100 }),
            error: None,
        });
        app.update();
        want.own_items = vec![offered(21, 0)];
        want.own_cells = first(1);
        want.own_gold = 100;
        assert_eq!(app.world().resource::<ExchangeState>().session, Some(want));
    }

    /// 0x3087 moves the partner's records into the BAG slots that were free
    /// before the trade — never over the equipment slots below
    /// `BAG_FIRST_SLOT`, nor into the slot our own staged record leaves.
    #[test]
    fn completion_lands_partner_items_in_free_bag_slots() {
        let mut inventory = Inventory {
            slots: vec![None; BAG_FIRST_SLOT as usize + 3],
            avatar_slots: Vec::new(),
            gold: 500,
        };
        inventory.slots[BAG_FIRST_SLOT as usize] = Some(item(BAG_FIRST_SLOT, 111));

        let session = ExchangeSession {
            partner_unique_id: 7,
            partner_items: vec![item(4, 222), item(9, 333)],
            own_items: vec![StagedItem {
                bag_slot: BAG_FIRST_SLOT,
                item: item(0, 111),
            }],
            ..default()
        };

        assert!(settle(&mut inventory, &session), "both items have room");

        let bag: Vec<_> = (BAG_FIRST_SLOT..inventory.size())
            .map(|slot| inventory.get(slot).map(|item| item.ref_id))
            .collect();
        assert_eq!(
            bag,
            [None, Some(222), Some(333)],
            "the slot our item left stays empty"
        );
        assert!(
            (0..BAG_FIRST_SLOT).all(|slot| inventory.get(slot).is_none()),
            "equipment slots must never receive a traded item"
        );
        assert_eq!(inventory.gold, 500, "gold is corrected by 0x304E, not here");
    }
}
