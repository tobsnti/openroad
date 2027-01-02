//! The quick trade: with the store open, a click with Ctrl buys or sells a whole stack at once,
//! without the question how many `[F OpenVSRO, e404152d5]`.

use std::collections::VecDeque;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::pet::CosKind;

use super::for_good::SaleForGood;
use super::goods::{self, Counter, DealPrompt, Trading};
use super::model::{PendingStoreOp, StoreState};
use super::ui::{self, QuantityModal, QuantityPrompt, Till};
use crate::core::keys::{FixedKey, FixedKeys};
use crate::net::out::NetOut;
use crate::plugins::hud::cos::state::CosState;
use crate::plugins::hud::inventory::locks::{ItemLocks, IS_LOCKED};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::textdata::ClientItemData;

/// Why an item is not sold like that.
const TOO_DEAR: (&str, &str) = (
    "UIIT_MSG_STRGERR_CANT_QUICKSELL_CASHITEM",
    "This item can't be bought the quick way.",
);

/// What a click with Ctrl trades.
#[derive(Message, Clone, Debug)]
pub enum QuickTrade {
    /// As many of a good of the store as this names at the most.
    Buy(QuantityPrompt),
    /// What lies in this slot of the player's own bag.
    Sell(u8),
    /// What lies in this slot of the bag of a summon.
    SellFrom { cos: u32, slot: u8 },
}

/// Ctrl, held while the store is open.
#[derive(SystemParam)]
pub struct QuickHand<'w, 's> {
    keys: FixedKeys<'w, 's>,
    store: Res<'w, StoreState>,
    trades: MessageWriter<'w, QuickTrade>,
}

impl QuickHand<'_, '_> {
    /// Whether a click is this trade, and so lifts nothing.
    pub fn takes(&mut self, trade: QuickTrade) -> bool {
        let at_once = self.store.session.is_some() && self.keys.held(FixedKey::Ctrl);
        if at_once {
            self.trades.write(trade);
        }
        at_once
    }
}

/// An item of the mall or a rare one is not lost by one wrong click.
fn is_too_dear(items: &ClientItemData, ref_id: u32) -> bool {
    let row = items.get(&(ref_id as i32));
    row.is_some_and(|row| row.is_cash() || matches!(row.rarity(), 2 | 6))
}

/// Does what was clicked, unless a trade is still to be answered, by the player or by the store.
pub fn trade_at_once(
    mut trades: MessageReader<QuickTrade>,
    (till, counter): (Till, Counter),
    pets: Res<CosState>,
    (modal, deal): (Res<QuantityModal>, Res<DealPrompt>),
    (mut pending, mut trading): (ResMut<PendingStoreOp>, ResMut<Trading>),
    mut sale: ResMut<SaleForGood>,
    mut log: ResMut<SystemMessageLog>,
    locks: ItemLocks,
    out: NetOut,
) {
    for trade in trades.read() {
        let asks = modal.prompt.is_some() || deal.0.is_some() || sale.prompt.is_some();
        if asks || pending.0.is_some() || !trading.is_over() {
            continue;
        }
        let tables = &till.tables;
        match trade {
            QuickTrade::Buy(good) if goods::is_good(&tables.item_data, good.ref_id as u32) => {
                let transport = pets.first_of_kind(CosKind::Transport);
                match transport.and_then(|cos| goods::one_stack(good, cos.unique_id)) {
                    Some(deal) => trading.begin(VecDeque::from([deal]), &out),
                    None => goods::tell_goods_need_transport(&mut log, &tables.ui_strings),
                }
            }
            QuickTrade::Buy(good) => ui::trade(good.clone(), good.max, &out, &mut pending),
            QuickTrade::Sell(slot) if locks.holds(*slot) => log.tell(IS_LOCKED),
            QuickTrade::Sell(slot) => {
                let Some(item) = till.item(*slot) else {
                    continue;
                };
                if is_too_dear(&tables.item_data, item.ref_id) {
                    log.tell(tables.ui_strings.get_or(TOO_DEAR.0, TOO_DEAR.1));
                    continue;
                }
                let Some(prompt) = till.sale(item) else {
                    continue;
                };
                if till.gives_back(item) {
                    let all = prompt.max;
                    ui::trade(prompt, all, &out, &mut pending);
                } else {
                    sale.prompt = Some(prompt);
                    sale.at_once = true;
                }
            }
            QuickTrade::SellFrom { cos, slot } => {
                let cos = pets.get(*cos);
                let item = cos.and_then(|cos| Some((cos, cos.bag_get(*slot)?)));
                let deal = item.and_then(|(cos, item)| counter.offer(cos, item, &mut log));
                trading.begin(deal.into_iter().collect(), &out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::inventory::{CargoBuyRequest, CargoSellRequest};
    use packets::agent::prelude::{InventoryOperationRequest, StoreBuyRequest, StoreSellRequest};

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::shops::ShopCurrency;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::{queued, sent_by};
    use crate::plugins::hud::npc_dialog::model::{DialogPage, NpcDialogState, TRADE};
    use crate::plugins::hud::npc_dialog::taxes::test::say_rate;
    use crate::plugins::hud::player_mini_info::PlayerVitals;
    use crate::plugins::hud::store::goods::tests::{fill, GOOD, PET, TRADER};
    use crate::plugins::hud::store::goods::GoodsPrices;
    use crate::plugins::hud::store::model::StoreOp;
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::store::ui::Trade;
    use crate::plugins::net::inventory::Inventory;
    use crate::plugins::player::Player;
    use crate::plugins::settings::options::GameOptions;
    use crate::plugins::textdata::Tables;

    const POTION: u32 = 8;

    /// A player with 5 pieces of item 7 in slot 13 is at the open store of a trader, and has a COS
    /// with 20 goods in its slot 2.
    fn at_the_store(kind: CosKind) -> (World, TcpStream) {
        let mut world = World::new();
        let (connection, peer) = SilkroadConnection::loopback();
        world.spawn((connection, AgentConnection));
        fill(&mut world, kind);
        say_rate(&mut world, 0);
        world.insert_resource(NpcDialogState::Open {
            npc: Entity::PLACEHOLDER,
            page: DialogPage::Options,
            offers: vec![TRADE],
        });
        let mut slots = vec![None; 14];
        slots[13] = Some(stack(7, 5));
        world.spawn((Player, Inventory { slots, ..default() }));
        world.init_resource::<GoodsPrices>();
        world.init_resource::<QuantityModal>();
        world.init_resource::<DealPrompt>();
        world.init_resource::<PendingStoreOp>();
        world.init_resource::<Trading>();
        world.init_resource::<SaleForGood>();
        world.init_resource::<SystemMessageLog>();
        world.init_resource::<GameOptions>();
        world.init_resource::<PlayerVitals>();
        world.init_resource::<Messages<QuickTrade>>();
        (world, peer)
    }

    /// Up to 50 of a good from this place in the store.
    fn ware(item: u32) -> QuantityPrompt {
        QuantityPrompt {
            trade: Trade::Buy {
                tab: 1,
                slot: 4,
                opt_level: 0,
            },
            ref_id: item as i32,
            name: String::new(),
            prices: vec![(ShopCurrency::Gold, 100)],
            tax: 0,
            max: 50,
            npc_id: TRADER,
        }
    }

    /// What `trade` sends, and how many lines it writes into the chat.
    fn done(world: &mut World, trade: QuickTrade) -> (Vec<(u16, Vec<u8>)>, usize) {
        world.write_message(trade);
        world.run_system_once(trade_at_once).expect("it runs");
        let told = world.resource::<SystemMessageLog>().len();
        (queued::<AgentConnection>(world), told)
    }

    fn frames(request: Option<InventoryOperationRequest>) -> Vec<(u16, Vec<u8>)> {
        sent_by(move |out: NetOut| {
            if let Some(request) = request.clone() {
                out.send(request);
            }
        })
    }

    #[test]
    fn a_click_is_a_trade_with_ctrl_at_an_open_store_alone() {
        for (key, is_open, is_trade) in [
            (KeyCode::ControlLeft, true, true),
            (KeyCode::ControlLeft, false, false),
            (KeyCode::ShiftLeft, true, false),
        ] {
            let (mut world, _peer) = at_the_store(CosKind::Transport);
            if !is_open {
                world.insert_resource(StoreState::default());
            }
            let mut keys = ButtonInput::default();
            keys.press(key);
            world.insert_resource(keys);
            let takes =
                world.run_system_once(|mut hand: QuickHand| hand.takes(QuickTrade::Sell(13)));
            let case = format!("{key:?}, open {is_open}");
            assert_eq!(takes.expect("it runs"), is_trade, "{case}");
            let trades = world.resource::<Messages<QuickTrade>>().len();
            assert_eq!(trades, usize::from(is_trade), "{case}");
        }
    }

    /// What is rare or of the mall stays, and of what no store gives back the player says yes first.
    #[test]
    fn all_that_lies_in_a_slot_is_sold_unless_it_is_too_dear() {
        const CASH: usize = 7;
        const RARITY: usize = 15;
        const POTION: &str = "ITEM_ETC_HP_POTION_01";
        const GARLIC: &str = "ITEM_ETC_E051003_GARLIC";
        for (code_name, (column, value), is_sold, told, asks) in [
            (POTION, (RARITY, "0"), true, 0, false),
            (POTION, (RARITY, "2"), false, 1, false),
            (POTION, (RARITY, "6"), false, 1, false),
            (POTION, (CASH, "1"), false, 1, false),
            (GARLIC, (RARITY, "0"), false, 0, true),
        ] {
            let (mut world, _peer) = at_the_store(CosKind::Transport);
            let mut fields = vec![String::from("0"); 161];
            fields[2] = code_name.into();
            fields[17] = String::from("1");
            fields[31] = String::from("90");
            fields[column] = value.into();
            world.insert_resource(Tables {
                item_data: ClientItemData::from_data(ItemData([(7, test_row(fields))].into())),
                ..default()
            });
            let sale = InventoryOperationRequest::Sell(StoreSellRequest {
                slot: 13,
                quantity: 5,
                npc_unique_id: TRADER,
            });
            let want = (frames(is_sold.then_some(sale)), told);
            let case = format!("{code_name}, column {column}: {value}");
            assert_eq!(done(&mut world, QuickTrade::Sell(13)), want, "{case}");
            let sale = world.resource::<SaleForGood>();
            assert_eq!(
                (sale.prompt.is_some(), sale.at_once),
                (asks, asks),
                "{case}"
            );
        }
    }

    /// The goods of a trader go into a transport and out of it, all else into the player's own bag.
    #[test]
    fn a_ware_comes_by_the_stack_and_goods_go_by_it() {
        use CosKind::{GrabPet, Transport};
        let (cos_unique_id, npc_unique_id) = (PET, TRADER);
        let (tab, slot, quantity) = (1, 4, 50);
        let into_bag = InventoryOperationRequest::Buy(StoreBuyRequest {
            tab,
            slot,
            quantity,
            npc_unique_id,
        });
        let into_transport = InventoryOperationRequest::BuyIntoPet(CargoBuyRequest {
            cos_unique_id,
            tab,
            slot,
            quantity,
            npc_unique_id,
        });
        let out_of_it = InventoryOperationRequest::SellFromPet(CargoSellRequest {
            cos_unique_id,
            slot: 2,
            quantity: 20,
            npc_unique_id,
        });
        let sells = QuickTrade::SellFrom { cos: PET, slot: 2 };
        for (trade, kind, request, told) in [
            (QuickTrade::Buy(ware(POTION)), GrabPet, Some(into_bag), 0),
            (
                QuickTrade::Buy(ware(GOOD)),
                Transport,
                Some(into_transport),
                0,
            ),
            (QuickTrade::Buy(ware(GOOD)), GrabPet, None, 1),
            (sells.clone(), Transport, Some(out_of_it), 0),
            (sells, GrabPet, None, 1),
        ] {
            let (mut world, _peer) = at_the_store(kind);
            let case = format!("{trade:?}, {kind:?}");
            assert_eq!(done(&mut world, trade), (frames(request), told), "{case}");
        }
    }

    #[test]
    fn nothing_is_traded_while_an_answer_is_due() {
        let waits: [fn(&mut World); 4] = [
            |world| world.resource_mut::<QuantityModal>().prompt = Some(ware(POTION)),
            |world| world.resource_mut::<SaleForGood>().prompt = Some(ware(POTION)),
            |world| {
                let deal = goods::one_stack(&ware(GOOD), PET);
                world.resource_mut::<DealPrompt>().0 = deal;
            },
            |world| {
                let (slot, quantity) = (14, 1);
                world.resource_mut::<PendingStoreOp>().0 = Some(StoreOp::Sell { slot, quantity });
            },
        ];
        for (case, wait) in waits.into_iter().enumerate() {
            let (mut world, _peer) = at_the_store(CosKind::Transport);
            wait(&mut world);
            let nothing = (Vec::new(), 0);
            let trade = QuickTrade::Buy(ware(POTION));
            assert_eq!(done(&mut world, trade), nothing, "case {case}");
        }
    }
}
