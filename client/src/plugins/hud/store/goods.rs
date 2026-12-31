//! The trade between the towns, at the store of a trader.
//!
//! A good that is let go over the bag of the transport, or one out of that bag over the store,
//! opens the box of `resinfo/ifspecialtydeal.txt`: what the goods cost, and for a sale what the
//! trader pays and what that earns. A purchase also has a scale of stars, by how much its goods
//! will count. OK asks for one stack after the other (0x7034 op 19 and 20),
//! the next one with the answer to the last `[F OpenVSRO, e404152d5: CIFSpecialtyDeal]`.

use std::collections::{HashMap, VecDeque};

use bevy::ecs::system::SystemParam;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use packets::agent::character_data::{
    InventoryItem, ItemClass, ItemClassResolver, ItemTypeData, RentInfo,
};
use packets::agent::inventory::{
    CargoBuyRequest, CargoSellRequest, InventoryOperationRequest, InventoryOperationResponse,
    InventoryOperationResult,
};
use packets::agent::market::GoodsPricesUpdate;
use packets::agent::pet::CosKind;

use super::closing::BargainSale;
use super::model::{record_buyback, StoreState};
use super::ui::{QuantityPrompt, StoreCarry, StoreCarryData, StoreWindowRoot, Trade};
use crate::assets::resinfo::interface_text::Value;
use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::combo_box::{ComboBox, EntryPicked};
use crate::plugins::hud::cos::carry::CosCarry;
use crate::plugins::hud::cos::inventory::{CosGridCell, ShownBag};
use crate::plugins::hud::cos::model::{CosPage, CosWindowState};
use crate::plugins::hud::cos::state::{Cos, CosState};
use crate::plugins::hud::cos_command::CosBarSubject;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::inventory::drop_item::let_go;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::DragGhost;
use crate::plugins::hud::message_box::{change, place, read_number, write_number, MessageBoxes};
use crate::plugins::hud::npc_dialog::model::{NpcDialogState, OpenStore, ROBBED_GOODS, TRADE};
use crate::plugins::hud::npc_dialog::taxes::{with_tax, TownTax};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::inventory::{stack_count, Inventory};
use crate::plugins::player::Player;
use crate::plugins::textdata::{item_name, ClientItemData, ClientUiStrings, Tables};
use crate::scenes::SceneState;

const FILE: &str = "media://resinfo/ifspecialtydeal.txt";
const SECTION: &str = "Create";
const SIZE: (f32, f32) = (241.0, 298.0);

// Its controls, by their `ID`.
const NAME: i32 = 18;
const PROFIT_LABEL: i32 = 22;
const PAID_LABEL: i32 = 23;
const SCALE_LABEL: i32 = 24;
const COUNT: i32 = 30;
const COST: i32 = 31;
const PROFIT: i32 = 32;
const PAID: i32 = 33;
const SCALE: i32 = 34;
const OK: i32 = 40;
/// With them the frames of the amounts and two more captions.
const SHOWN: [i32; 16] = [
    10,
    11,
    12,
    13,
    NAME,
    20,
    21,
    PROFIT_LABEL,
    PAID_LABEL,
    SCALE_LABEL,
    COUNT,
    COST,
    PROFIT,
    PAID,
    SCALE,
    OK,
];
const SCALE_SIZE: (f32, f32) = (104.0, 20.0);
const STARS: [(&str, &str); 5] = [
    ("UIIT_STT_TRADE_TRADESCALE1", "1 Star"),
    ("UIIT_STT_TRADE_TRADESCALE2", "2 Stars"),
    ("UIIT_STT_TRADE_TRADESCALE3", "3 Stars"),
    ("UIIT_STT_TRADE_TRADESCALE4", "4 Stars"),
    ("UIIT_STT_TRADE_TRADESCALE5", "5 Stars"),
];
/// A caption without an amount.
const UNUSED: Color = Color::srgb_u8(0x99, 0x99, 0x99);

/// The box that stands while there are stacks left to buy, the section it has its controls from,
/// and those by their `ID`.
const PROGRESS_SIZE: (f32, f32) = (360.0, 151.0);
const PROGRESS_SECTION: &str = "MsgBoxSimple";
const PROGRESS: i32 = 251;
const STOP: i32 = 253;

/// Why nothing but goods goes from the store into the bag of a transport.
const GOODS_ONLY: Refusal = Refusal::ItemOperation(0x183B);

/// What the trader pays now for one of a good, by the good's itemdata id (0x30E0). One that is not
/// named goes for its price in the table.
#[derive(Resource, Default)]
pub struct GoodsPrices(pub(super) HashMap<u32, u64>);

impl GoodsPrices {
    /// What the open store pays for one of an item: the price it names, or else itemdata col 31,
    /// gated by col 17 `CanSell`. `None` for an item no NPC buys (quest/mall).
    pub fn paid(&self, items: &ClientItemData, ref_id: u32) -> Option<u64> {
        let named = self.0.get(&ref_id).copied();
        named.or_else(|| items.get(&(ref_id as i32))?.sell_price())
    }
}

/// The trade the box asks about. The box is open while there is one.
#[derive(Resource, Default)]
pub struct DealPrompt(pub Option<Deal>);

/// The trades that were agreed on, until the last stack is answered.
#[derive(Resource, Default)]
pub struct Trading(Option<Agreed>);

impl Trading {
    pub(super) fn is_over(&self) -> bool {
        self.0.is_none()
    }

    /// Trade all of these, one after the other, unless another trade goes on.
    pub(super) fn begin(&mut self, deals: VecDeque<Deal>, out: &NetOut) {
        if self.is_over() {
            self.0 = Agreed::first_of(deals, out);
        }
    }
}

struct Agreed {
    deal: Deal,
    /// How many of the good are still to be asked for.
    left: u64,
    /// The trades that come after it.
    then: VecDeque<Deal>,
}

impl Agreed {
    fn first_of(mut deals: VecDeque<Deal>, out: &NetOut) -> Option<Agreed> {
        let deal = deals.pop_front()?;
        let left = deal.ask(deal.most, out);
        Some(Agreed {
            deal,
            left,
            then: deals,
        })
    }

    /// The last stack was answered: ask for the next one, if there is any.
    fn go_on(self, out: &NetOut) -> Option<Agreed> {
        match self.left {
            0 => Agreed::first_of(self.then, out),
            left => Some(Agreed {
                left: self.deal.ask(left, out),
                ..self
            }),
        }
    }

    fn has_more(&self) -> bool {
        self.left > 0 || !self.then.is_empty()
    }

    /// The stack that was asked for still comes.
    fn stop(&mut self) {
        self.left = 0;
        self.then.clear();
    }
}

/// A trade of one good.
#[derive(Clone, Debug, PartialEq)]
pub struct Deal {
    way: Way,
    /// The good, by its itemdata id.
    good: u32,
    pet: u32,
    npc_id: u32,
    /// What one costs in the store that has it.
    price: u64,
    /// How many can be traded, and how many with one request.
    most: u64,
    stack: u16,
    /// How many have one star at the most, how many two, three and four, and how many the
    /// transport has room for. A sale has none.
    stars: Option<[u64; 5]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// From this place in the store of the trader.
    Buy { tab: u8, slot: u8 },
    /// Out of this slot of the bag, for `paid` each.
    Sell { slot: u8, paid: u64 },
}

impl Deal {
    /// Ask for the next stack of the `left` pieces, and say how many are left then.
    fn ask(&self, left: u64, out: &NetOut) -> u64 {
        let quantity = left.min(self.stack.into()) as u16;
        let (cos_unique_id, npc_unique_id) = (self.pet, self.npc_id);
        out.send(match self.way {
            Way::Buy { tab, slot } => InventoryOperationRequest::BuyIntoPet(CargoBuyRequest {
                cos_unique_id,
                tab,
                slot,
                quantity,
                npc_unique_id,
            }),
            Way::Sell { slot, .. } => InventoryOperationRequest::SellFromPet(CargoSellRequest {
                cos_unique_id,
                slot,
                quantity,
                npc_unique_id,
            }),
        });
        left - u64::from(quantity)
    }
}

pub(super) fn is_good(items: &ClientItemData, ref_id: u32) -> bool {
    matches!(
        items.item_class(ref_id),
        ItemClass::Expendable { tid3: 8, .. }
    )
}

/// Some goods are sold only while there is a sale of them, and the store of their trader is empty
/// until then `[F OpenVSRO, e404152d5: CIFStoreForPackage::LoadStoreData]`.
pub fn is_for_a_sale(items: &ClientItemData, ref_id: u32) -> bool {
    items.item_class(ref_id) == ItemClass::Expendable { tid3: 8, tid4: 2 }
}

/// 0x30E0: the trader names its prices once its store is open, and anew when goods were sold to it.
pub fn on_goods_prices(
    mut opened: MessageReader<OpenStore>,
    mut updates: MessageReader<GoodsPricesUpdate>,
    mut prices: ResMut<GoodsPrices>,
    mut trading: ResMut<Trading>,
) {
    if opened.read().count() > 0 {
        prices.0.clear();
        trading.0 = None;
    }
    let named = updates.read().flat_map(|update| &update.prices);
    prices
        .0
        .extend(named.map(|good| (good.item, good.price.into())));
}

/// The store of a trader opens with the bag of the transport, and not with the player's own
/// `[F OpenVSRO, e404152d5: CGInterface]`.
pub fn open_transport_bag(
    mut opened: MessageReader<OpenStore>,
    summons: Res<CosState>,
    mut subject: ResMut<CosBarSubject>,
    mut window: ResMut<CosWindowState>,
) {
    let of_traders = opened.read().filter(|store| store.bargains.is_some());
    if of_traders.count() == 0 {
        return;
    }
    if summons.first_of_kind(CosKind::Transport).is_some() {
        subject.0 = Some(CosKind::Transport);
        window.open = true;
        window.page = CosPage::Inventory;
    }
}

/// Who buys at the store, and the bags that what is bought can be let go over.
#[derive(SystemParam)]
pub struct Buyer<'w, 's> {
    inventories: Query<'w, 's, &'static Inventory, With<Player>>,
    records: Query<'w, 's, &'static CharacterInfo, With<Player>>,
    vitals: Res<'w, PlayerVitals>,
    own: Res<'w, InventoryState>,
    cells: Query<'w, 's, &'static Hovered, With<CosGridCell>>,
    shown: ShownBag<'w>,
    tables: Res<'w, Tables>,
}

impl Buyer<'_, '_> {
    /// [`Deal::stars`] of a good that `transport` has in stacks of so many.
    fn stars(&self, transport: &Cos, stack: u16) -> Option<[u64; 5]> {
        let row = self
            .tables
            .character_data
            .get(&(transport.ref_obj_id as i32));
        let is_rare = row.is_some_and(|row| row.rarity() == 2);
        let record = self.records.single().ok().and_then(|info| info.stats);
        let highest_level = record.map_or(0, |stats| stats.max_level);
        let level = highest_level.max(self.vitals.level);
        let up_to = |stars| self.tables.trade_scale.pieces(stars, level, is_rare);
        let room = u64::from(transport.body.inventory_size) * u64::from(stack);
        Some([up_to(1)?, up_to(2)?, up_to(3)?, up_to(4)?, room])
    }
}

/// A good of the store is let go over a bag: that of the transport takes goods and nothing else,
/// and no other bag takes them. An item for the player's own is left to
/// [`super::ui::finish_store_carry`].
pub fn buy_drop_on_bag(
    buttons: Res<ButtonInput<MouseButton>>,
    buyer: Buyer,
    mut carry: ResMut<StoreCarry>,
    mut prompt: ResMut<DealPrompt>,
    mut log: ResMut<SystemMessageLog>,
    mut refusals: MessageWriter<Refusal>,
    mut commands: Commands,
) {
    let over_pet = buyer.cells.iter().any(|hovered| hovered.get());
    let over_own = buyer.own.hovered_slot.is_some();
    if !let_go(&buttons) || !(over_pet || over_own) {
        return;
    }
    let Tables {
        item_data,
        ui_strings,
        ..
    } = &*buyer.tables;
    let is_good = |carried: &StoreCarryData| is_good(item_data, carried.prompt.ref_id as u32);
    let taken = |carried: &mut StoreCarryData| over_pet || is_good(carried);
    let Some(carried) = carry.0.take_if(taken) else {
        return;
    };
    commands.entity(carried.ghost).despawn();
    let transport = buyer.shown.owner().filter(|_| over_pet);
    let transport = transport.filter(|cos| cos.kind == CosKind::Transport);
    match (transport, is_good(&carried)) {
        (Some(transport), true) => {
            let gold = buyer.inventories.single().map_or(0, |own| own.gold);
            let stars = buyer.stars(transport, carried.prompt.max);
            let deal = purchase(&carried.prompt, transport.unique_id, gold);
            prompt.0 = deal.map(|deal| Deal { stars, ..deal });
        }
        (Some(_), false) => {
            refusals.write(GOODS_ONLY);
        }
        (None, true) => tell_goods_need_transport(&mut log, ui_strings),
        (None, false) => {}
    }
}

pub(super) fn tell_goods_need_transport(log: &mut SystemMessageLog, ui_strings: &ClientUiStrings) {
    log.tell(ui_strings.get_or(
        "UIIT_MSG_COS_CANNOT_BUY_SPECIALTY_TO_INVENTORY",
        "Special products can be put into the transport's inventory only.",
    ));
}

/// The trade of one full stack, whether or not the player has the gold.
pub(super) fn one_stack(carried: &QuantityPrompt, pet: u32) -> Option<Deal> {
    let deal = purchase(carried, pet, 0)?;
    Some(Deal {
        most: deal.stack.into(),
        ..deal
    })
}

/// The trade that a good of the store is carried for, by who has this much `gold`.
fn purchase(carried: &QuantityPrompt, pet: u32, gold: u64) -> Option<Deal> {
    let Trade::Buy { tab, slot, .. } = carried.trade else {
        return None;
    };
    let price = with_tax(carried.prices.first()?.1, carried.tax);
    Some(Deal {
        way: Way::Buy { tab, slot },
        good: carried.ref_id as u32,
        pet,
        npc_id: carried.npc_id,
        price,
        most: gold.checked_div(price)?,
        stack: carried.max,
        stars: None,
    })
}

/// The store that is open, and what it knows about the goods.
#[derive(SystemParam)]
pub struct Counter<'w, 's> {
    windows: Query<'w, 's, &'static Hovered, With<StoreWindowRoot>>,
    store: Res<'w, StoreState>,
    dialog: Res<'w, NpcDialogState>,
    prices: Res<'w, GoodsPrices>,
    tax: TownTax<'w>,
    tables: Res<'w, Tables>,
}

impl Counter<'_, '_> {
    /// A trader takes the goods of a transport, and nothing else goes straight from the bag of a
    /// COS into a store.
    fn takes_from(&self, cos: &Cos) -> bool {
        let trades = self.dialog.listed_offers().contains(&TRADE);
        trades && cos.kind == CosKind::Transport
    }

    /// The trades of all that lies in the bag of a COS, from its first slot to its last.
    pub(super) fn sales(&self, cos: &Cos) -> VecDeque<Deal> {
        if !self.takes_from(cos) {
            return VecDeque::new();
        }
        let mut goods: Vec<&InventoryItem> = cos.body.items.iter().collect();
        goods.sort_by_key(|good| good.slot);
        let sale = |good: &InventoryItem| self.sale(good, cos.unique_id);
        goods.into_iter().filter_map(sale).collect()
    }

    /// The trade of `item`, out of the bag of `cos`. If the store does not take it, the player is
    /// told so.
    pub(super) fn offer(
        &self,
        cos: &Cos,
        item: &InventoryItem,
        log: &mut SystemMessageLog,
    ) -> Option<Deal> {
        if self.takes_from(cos) {
            return self.sale(item, cos.unique_id);
        }
        log.tell(self.tables.ui_strings.get_or(
            "UIIT_MSG_COSPETERR_CANT_TRADE_SHOP",
            "You cannot trade items in the pet inventory directly with stores.",
        ));
        None
    }

    /// The trade of all that lies in one slot of the bag of `pet`.
    fn sale(&self, good: &InventoryItem, pet: u32) -> Option<Deal> {
        let row = self.tables.item_data.get(&(good.ref_id as i32))?;
        let paid = match self.dialog.listed_offers().contains(&ROBBED_GOODS) {
            // Who buys robbed goods names no price [F OpenVSRO, e404152d5].
            true => row.price() * 3 / 4,
            false => self.prices.paid(&self.tables.item_data, good.ref_id)?,
        };
        let stack = stack_count(good)?;
        Some(Deal {
            way: Way::Sell {
                slot: good.slot,
                paid: with_tax(paid, -self.tax.percent()),
            },
            good: good.ref_id,
            pet,
            npc_id: self.store.session.as_ref()?.npc_id,
            price: row.price(),
            most: stack.into(),
            stack,
            stars: None,
        })
    }
}

/// What was lifted out of the bag of a COS is let go over the store.
pub fn sell_drop_on_store(
    buttons: Res<ButtonInput<MouseButton>>,
    counter: Counter,
    pets: Res<CosState>,
    ghosts: Query<Entity, With<DragGhost>>,
    (mut carry, mut prompt): (ResMut<CosCarry>, ResMut<DealPrompt>),
    mut log: ResMut<SystemMessageLog>,
    mut commands: Commands,
) {
    let over_store = counter.windows.iter().any(|hovered| hovered.get());
    let Some((cos, item)) = carry.item(&pets).filter(|_| over_store) else {
        return;
    };
    if !let_go(&buttons) {
        return;
    }
    prompt.0 = counter.offer(cos, item, &mut log);
    carry.end(&ghosts, &mut commands);
}

/// The box that asks about a [`Deal`].
#[derive(Component)]
pub struct DealBox;

/// The field for how many to trade.
#[derive(Component)]
pub struct Pieces;

/// The list of the stars that so many have.
#[derive(Component)]
pub struct Scale;

/// An amount on the box, by what it is for one piece.
#[derive(Component)]
pub struct Amount(i64);

/// Draw the box anew when it asks about another trade, and once its file has come.
pub fn draw_deal(
    prompt: Res<DealPrompt>,
    drawn: Query<Entity, With<DealBox>>,
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
) {
    if prompt.is_changed() {
        for old in &drawn {
            boxes.commands.entity(old).despawn();
            focus.clear();
        }
    } else if !drawn.is_empty() {
        return;
    }
    let Some(deal) = &prompt.0 else {
        return;
    };
    let Some(mut controls) = boxes.controls_in(FILE, SECTION, &SHOWN) else {
        return;
    };
    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (DealBox, gone_with, Name::from("Goods Deal"));
    let title = ("UIIT_PAG_TRADE_CALCULATOR", "Special goods trade window");
    let Some(asked) = boxes.open(root, SIZE, title) else {
        return;
    };
    let Tables {
        item_data,
        text_names,
        ..
    } = &*boxes.tables;
    let name = item_name(item_data, text_names, deal.good);
    change(&mut controls, NAME, "Text", Value::Str(name));

    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    let price = deal.price as i64;
    let (amounts, count) = match deal.way {
        Way::Buy { .. } => (vec![(COST, price)], deal.stack.into()),
        Way::Sell { paid, .. } => {
            let paid = paid as i64;
            let amounts = vec![(COST, price), (PAID, paid), (PROFIT, paid - price)];
            (amounts, deal.most)
        }
    };
    let mut unused = Vec::new();
    if amounts.len() == 1 {
        unused.extend([PAID_LABEL, PROFIT_LABEL]);
    }
    let mut stars = Vec::new();
    if deal.stars.is_some() {
        let strings = &boxes.tables.ui_strings;
        stars.extend(STARS.map(|(key, english)| strings.get_or(key, english).to_string()));
    } else {
        unused.push(SCALE_LABEL);
    }
    for id in unused {
        let text = drawn.text_by_id[&id];
        boxes.commands.entity(text).insert(TextColor(UNUSED));
    }
    let mut scale = boxes.combo_box(drawn.by_id[&SCALE], SCALE_SIZE, stars);
    scale.insert(Scale).observe(on_scale);
    for (id, each) in amounts {
        let text = drawn.text_by_id[&id];
        boxes.commands.entity(text).insert(Amount(each));
    }
    let [pieces, ok] = [COUNT, OK].map(|id| drawn.by_id[&id]);
    boxes.button(ok, "ifcommon/com_button").observe(on_ok);
    let cross = boxes.cross(&asked).observe(on_cross).id();
    boxes.answers(&asked, ok, cross);
    let mut field = boxes.number_field(pieces, count.min(deal.most), deal.most);
    field.insert(Pieces);
    focus.set(field.id(), FocusCause::Navigated);
}

/// The amounts and the stars are for the number in the field. One above what can be traded becomes
/// that.
pub fn repaint_deal(
    prompt: Res<DealPrompt>,
    mut fields: Query<&mut EditableText, With<Pieces>>,
    mut amounts: Query<(&Amount, &mut Text)>,
    mut scales: Query<&mut ComboBox, With<Scale>>,
) {
    let (Some(deal), Ok(field)) = (&prompt.0, fields.single_mut()) else {
        return;
    };
    let count = read_number(field, deal.most).unwrap_or(0);
    if let (Some([up_to @ .., _]), Ok(mut scale)) = (deal.stars, scales.single_mut()) {
        let chosen = up_to.iter().filter(|&&most| most < count).count();
        if scale.chosen != chosen {
            scale.chosen = chosen;
        }
    }
    for (Amount(each), mut text) in &mut amounts {
        let all = each * count as i64;
        let sign = if all < 0 { "-" } else { "" };
        let digits = format_thousands(all.unsigned_abs());
        text.set_if_neq(Text(format!("{sign}{digits}")));
    }
}

/// So many have the stars that were picked, if the transport has room for them and the player the
/// gold.
fn on_scale(
    picked: On<EntryPicked>,
    prompt: Res<DealPrompt>,
    mut fields: Query<&mut EditableText, With<Pieces>>,
) {
    let (Some(deal), Ok(mut field)) = (&prompt.0, fields.single_mut()) else {
        return;
    };
    if let Some(stars) = deal.stars {
        let room = stars[STARS.len() - 1];
        write_number(&mut field, stars[picked.index].min(room).min(deal.most));
    }
}

/// To sell none is an answer as well. To buy none is not. The last answer to the trade before is
/// waited for.
fn on_ok(
    _: On<Activate>,
    mut fields: Query<&mut EditableText, With<Pieces>>,
    mut prompt: ResMut<DealPrompt>,
    mut trading: ResMut<Trading>,
    out: NetOut,
) {
    let (Some(deal), Ok(field), None) = (&prompt.0, fields.single_mut(), &trading.0) else {
        return;
    };
    let count = read_number(field, deal.most).unwrap_or(0);
    if count == 0 && matches!(deal.way, Way::Buy { .. }) {
        return;
    }
    if let Some(mut deal) = prompt.0.take().filter(|_| count > 0) {
        deal.most = count;
        trading.begin([deal].into(), &out);
    }
}

fn on_cross(_: On<Activate>, mut prompt: ResMut<DealPrompt>) {
    prompt.0 = None;
}

/// 0xB034 for a stack of goods: the bag of the transport changes, and the next stack is asked
/// for. A refusal is the end of the trade, and `hud::inventory` tells it.
pub fn on_goods_traded(
    mut answers: MessageReader<InventoryOperationResponse>,
    tables: Res<Tables>,
    mut pets: ResMut<CosState>,
    mut store: ResMut<StoreState>,
    mut trading: ResMut<Trading>,
    mut sale: ResMut<BargainSale>,
    out: NetOut,
) {
    for answer in answers.read() {
        match &answer.operation {
            None => trading.0 = None,
            Some(InventoryOperationResult::BuyIntoPet {
                cos_unique_id,
                tab,
                slot,
                destinations,
                quantity,
            }) => {
                // The answer does not say what was bought, only where in the store it lay.
                let (tab, slot) = (*tab, *slot);
                let deal = trading.0.as_ref().map(|agreed| &agreed.deal);
                let deal = deal.filter(|deal| deal.way == Way::Buy { tab, slot });
                let (Some(deal), Some(pet)) = (deal, pets.get_mut(*cos_unique_id)) else {
                    warn!("store: goods nobody asked for, of tab {tab} and slot {slot}");
                    continue;
                };
                if is_for_a_sale(&tables.item_data, deal.good) {
                    sale.bought = true;
                }
                let class = tables.item_data.item_class(deal.good);
                let data = ItemTypeData::new_item(class, *quantity, 0);
                if let (Some(data), Some(&slot)) = (data, destinations.first()) {
                    pet.bag_put(InventoryItem {
                        slot,
                        rent: RentInfo::default(),
                        ref_id: deal.good,
                        data,
                    });
                }
            }
            Some(InventoryOperationResult::SellFromPet {
                cos_unique_id,
                slot,
                quantity,
                number,
                ..
            }) => {
                let pet = pets.get_mut(*cos_unique_id);
                if let Some(sold) = pet.and_then(|pet| pet.bag_split(*slot, *quantity)) {
                    record_buyback(&mut store.buyback, *number, sold);
                }
            }
            Some(_) => continue,
        }
        trading.0 = trading.0.take().and_then(|agreed| agreed.go_on(&out));
    }
}

/// The box that stands while there are stacks left to ask for.
#[derive(Component)]
pub struct ProgressBox;

pub fn draw_progress(
    trading: Res<Trading>,
    drawn: Query<Entity, With<ProgressBox>>,
    mut boxes: MessageBoxes,
) {
    let agreed = trading.0.as_ref().filter(|agreed| agreed.has_more());
    let Some(agreed) = agreed else {
        for old in &drawn {
            boxes.commands.entity(old).despawn();
        }
        return;
    };
    if !drawn.is_empty() {
        return;
    }
    let shown = [PROGRESS, STOP];
    let Some(mut controls) = boxes.controls(PROGRESS_SECTION, &shown) else {
        return;
    };
    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (ProgressBox, gone_with, Name::from("Goods Progress"));
    let title = ("UIIT_STT_EVENTGUIDE", "Alarm");
    let Some(told) = boxes.open(root, PROGRESS_SIZE, title) else {
        return;
    };
    place(&mut controls, PROGRESS, [30, 65, 300, 29]);
    place(&mut controls, STOP, [142, 114, 76, 24]);
    let cancel = Value::Str("UIIT_CTL_CANCEL".into());
    change(&mut controls, STOP, "Text", cancel);
    let drawn = boxes.draw(&told, 0.0, &controls, |id| shown.contains(&id));
    let words = boxes.word(match agreed.deal.way {
        Way::Buy { .. } => (
            "UIIT_MSG_SPECIALTY_ALLBUY_PROGRESS_WINDOW",
            "You are currently purchasing special goods.",
        ),
        Way::Sell { .. } => (
            "UIIT_MSG_SPECIALTY_ALLSELL_PROGRESS_WINDOW",
            "You are currently selling special goods.",
        ),
    });
    boxes.write(&drawn, PROGRESS, words);
    let stop = drawn.by_id[&STOP];
    boxes.button(stop, "ifcommon/com_button").observe(on_stop);
    boxes.answers(&told, None::<Entity>, stop);
}

fn on_stop(_: On<Activate>, mut trading: ResMut<Trading>) {
    if let Some(agreed) = &mut trading.0 {
        agreed.stop();
    }
}

/// The trade ends with the store.
pub fn end_deal_with_store(
    store: Res<StoreState>,
    mut prompt: ResMut<DealPrompt>,
    mut trading: ResMut<Trading>,
) {
    if store.session.is_some() {
        return;
    }
    if prompt.0.is_some() {
        prompt.0 = None;
    }
    if let Some(agreed) = &mut trading.0 {
        agreed.stop();
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::net::TcpStream;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::text::TextEdit;
    use packets::agent::inventory::BUYBACK_SLOT_NONE;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::shops::ShopCurrency;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cos::pet::test::pet;
    use crate::plugins::cos::ActiveCosList;
    use crate::plugins::hud::message_box::testing::{
        box_app, control, file_comes, file_comes_in, text_on, type_into,
    };
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::npc_dialog::taxes::test::say_rate;
    use crate::plugins::hud::store::ui::testing::{stack, store_of};

    /// It costs 100, and in the table a trader pays 90 for it.
    pub(crate) const GOOD: u32 = 7;
    const POTION: u32 = 8;
    /// Another good, which is only sold at times.
    const BARGAIN: u32 = 9;
    pub(crate) const PET: u32 = 11;
    pub(crate) const TRADER: u32 = 3;
    const BUY: Way = Way::Buy { tab: 1, slot: 4 };

    fn deal(way: Way, most: u64, stack: u16) -> Deal {
        Deal {
            way,
            good: GOOD,
            pet: PET,
            npc_id: TRADER,
            price: 100,
            most,
            stack,
            stars: None,
        }
    }

    /// The player stands at the store of a trader, with a COS that has 20 goods in its slot 2.
    pub(crate) fn fill(world: &mut World, kind: CosKind) {
        let row = |tid3: &str, tid4: &str| {
            let mut fields = vec![String::from("0"); 161];
            let values = [
                (9, "3"),
                (10, "3"),
                (11, tid3),
                (12, tid4),
                (17, "1"),
                (26, "100"),
                (31, "90"),
            ];
            for (column, value) in values {
                fields[column] = value.into();
            }
            test_row(fields)
        };
        let rows = [
            (GOOD as i32, row("8", "1")),
            (POTION as i32, row("1", "1")),
            (BARGAIN as i32, row("8", "2")),
        ];
        let rows = ItemData(rows.into());
        world.insert_resource(Tables {
            item_data: ClientItemData::from_data(rows),
            ..default()
        });
        let mut cos = pet(kind, 0);
        cos.body.items = vec![InventoryItem {
            slot: 2,
            ..stack(GOOD, 20)
        }];
        world.insert_resource(CosState { cos: vec![cos] });
        world.insert_resource(store_of(TRADER));
    }

    /// The same, while the left button is let go.
    fn letting_go(kind: CosKind) -> World {
        let mut world = World::new();
        fill(&mut world, kind);
        let mut buttons = ButtonInput::default();
        buttons.press(MouseButton::Left);
        world.insert_resource(buttons);
        world.init_resource::<DealPrompt>();
        world.init_resource::<SystemMessageLog>();
        say_rate(&mut world, 0);
        world
    }

    #[test]
    fn goods_go_into_the_bag_of_a_transport_and_into_no_other() {
        use CosKind::{GrabPet, Transport};
        for (item, kind, over_own, is_asked, told, refused, is_carried) in [
            (GOOD, Transport, false, true, 0, 0, false),
            (GOOD, GrabPet, false, false, 1, 0, false),
            (GOOD, Transport, true, false, 1, 0, false),
            (POTION, Transport, false, false, 0, 1, false),
            (POTION, Transport, true, false, 0, 0, true),
        ] {
            let mut world = letting_go(kind);
            world.init_resource::<CosBarSubject>();
            world.init_resource::<ActiveCosList>();
            world.init_resource::<Messages<Refusal>>();
            world.init_resource::<PlayerVitals>();
            world.insert_resource(InventoryState {
                hovered_slot: over_own.then_some(13),
                ..default()
            });
            world.spawn((CosGridCell { index: 5 }, Hovered(!over_own)));
            let gold = 950;
            world.spawn((Player, Inventory { gold, ..default() }));
            let prompt = QuantityPrompt {
                trade: Trade::Buy {
                    tab: 1,
                    slot: 4,
                    opt_level: 0,
                },
                ref_id: item as i32,
                name: String::new(),
                prices: vec![(ShopCurrency::Gold, 100)],
                tax: 0,
                max: 200,
                npc_id: TRADER,
            };
            let ghost = world.spawn_empty().id();
            world.insert_resource(StoreCarry(Some(StoreCarryData {
                prompt,
                ghost,
                just_picked: false,
            })));

            world
                .run_system_once(buy_drop_on_bag)
                .expect("the system runs");
            let case = format!("item {item}, {kind:?}, over the own bag: {over_own}");
            let asks = is_asked.then(|| deal(BUY, 9, 200));
            assert_eq!(world.resource::<DealPrompt>().0, asks, "{case}");
            assert_eq!(world.resource::<SystemMessageLog>().len(), told, "{case}");
            let refusals = world.resource::<Messages<Refusal>>();
            assert_eq!(refusals.len(), refused, "{case}");
            let carried = &world.resource::<StoreCarry>().0;
            assert_eq!(carried.is_some(), is_carried, "{case}");
            assert_eq!(world.get_entity(ghost).is_ok(), is_carried, "{case}");
        }
    }

    /// So many are for sale as the gold is enough for with the tax.
    #[test]
    fn a_good_costs_its_price_and_the_tax() {
        let (tab, slot) = (1, 4);
        let prompt = QuantityPrompt {
            trade: Trade::Buy {
                tab,
                slot,
                opt_level: 0,
            },
            ref_id: GOOD as i32,
            name: String::new(),
            prices: vec![(ShopCurrency::Gold, 100)],
            tax: 10,
            max: 200,
            npc_id: TRADER,
        };
        let deal = purchase(&prompt, PET, 950).expect("a good of the store");
        assert_eq!((deal.price, deal.most), (110, 8));
    }

    #[test]
    fn a_trader_buys_goods_out_of_the_bag_of_a_transport() {
        use CosKind::{GrabPet, Transport};
        const STORE: u8 = 1;
        let trader = [STORE, TRADE];
        for (kind, offers, tax, named, paid) in [
            (Transport, &trader[..], 0, Some(150), Some(150)),
            (Transport, &trader, 0, None, Some(90)),
            (Transport, &trader, 5, Some(150), Some(143)),
            (Transport, &trader, -5, Some(150), Some(157)),
            (Transport, &[STORE, TRADE, ROBBED_GOODS], 0, None, Some(75)),
            (GrabPet, &trader, 0, Some(150), None),
            (Transport, &[STORE], 0, Some(150), None),
        ] {
            let mut world = letting_go(kind);
            say_rate(&mut world, tax);
            world.insert_resource(NpcDialogState::Open {
                npc: Entity::PLACEHOLDER,
                page: DialogPage::Options,
                offers: offers.to_vec(),
            });
            let prices = named.into_iter().map(|price| (GOOD, price));
            world.insert_resource(GoodsPrices(prices.collect()));
            world.insert_resource(CosCarry(Some((PET, 2))));
            world.spawn((StoreWindowRoot, Hovered(true)));
            let ghost = world.spawn(DragGhost).id();

            world
                .run_system_once(sell_drop_on_store)
                .expect("the system runs");
            let case = format!("{kind:?}, offers {offers:?}, price {named:?}, tax {tax}");
            let asks = paid.map(|paid| deal(Way::Sell { slot: 2, paid }, 20, 20));
            let told = usize::from(asks.is_none());
            assert_eq!(world.resource::<DealPrompt>().0, asks, "{case}");
            assert_eq!(world.resource::<SystemMessageLog>().len(), told, "{case}");
            assert!(world.get_entity(ghost).is_err(), "{case}");
        }
    }

    /// The box asks about this trade, and so many are typed.
    fn asked(way: Way, most: u64, stack: u16, typed: &str) -> (App, TcpStream) {
        let mut app = box_app();
        let (connection, peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        fill(app.world_mut(), CosKind::Transport);
        app.insert_resource(DealPrompt(Some(deal(way, most, stack))))
            .init_resource::<Trading>()
            .init_resource::<BargainSale>()
            .add_message::<InventoryOperationResponse>()
            .add_systems(
                Update,
                (
                    end_deal_with_store,
                    on_goods_traded,
                    draw_deal,
                    repaint_deal,
                    draw_progress,
                )
                    .chain(),
            );
        app.update();
        file_comes_in(&mut app, FILE, SECTION, SHOWN);
        type_into::<Pieces>(&mut app, typed);
        app.update();
        (app, peer)
    }

    pub(crate) fn press(app: &mut App, id: i32) {
        let world = app.world_mut();
        let entity = control(world, id).expect("the box is drawn");
        world.trigger(Activate { entity });
        app.update();
    }

    pub(crate) fn sent(app: &mut App) -> Vec<(u16, Vec<u8>)> {
        let world = app.world_mut();
        let mut connections = world.query::<&SilkroadConnection>();
        connections.single(world).expect("the connection").queued()
    }

    /// The server answers: this was done, or nothing.
    pub(crate) fn answered(app: &mut App, operation: Option<InventoryOperationResult>) {
        let is_done = operation.is_some();
        app.world_mut().write_message(InventoryOperationResponse {
            result: if is_done { 1 } else { 2 },
            operation,
            error: (!is_done).then_some(0x1815),
        });
        app.update();
    }

    /// The slots of the transport's bag, and how much lies in them.
    pub(crate) fn bag(app: &App) -> Vec<(u8, u16)> {
        let transport = app.world().resource::<CosState>().get(PET);
        let items = &transport.expect("the transport").body.items;
        let stacks = items.iter().map(|item| (item.slot, stack_count(item)));
        stacks.map(|(slot, count)| (slot, count.unwrap())).collect()
    }

    /// Each is asked for with the answer to the last. What was asked for comes also when the
    /// player stops the trade then, or leaves the store.
    #[test]
    fn goods_are_bought_stack_by_stack() {
        type Does = fn(&mut App);
        let waits: Does = |_| {};
        let stops: Does = |app| press(app, STOP);
        let leaves: Does = |app| {
            app.world_mut().resource_mut::<StoreState>().session = None;
            app.update();
        };
        for (does, stacks) in [
            (waits, vec![200, 200, 50]),
            (stops, vec![200]),
            (leaves, vec![200]),
        ] {
            let (mut app, _peer) = asked(BUY, 1000, 200, "450");
            press(&mut app, OK);
            file_comes(&mut app, PROGRESS_SECTION, [PROGRESS, STOP]);
            does(&mut app);

            let mut landed: Vec<(u8, u16)> = vec![(2, 20)];
            for (&quantity, slot) in stacks.iter().zip(3..) {
                let request = vec![19, 11, 0, 0, 0, 1, 4, quantity, 0, 3, 0, 0, 0];
                assert_eq!(sent(&mut app), [(0x7034, request)]);
                landed.push((slot, quantity.into()));
                let bought = InventoryOperationResult::BuyIntoPet {
                    cos_unique_id: PET,
                    tab: 1,
                    slot: 4,
                    destinations: vec![slot],
                    quantity: quantity.into(),
                };
                answered(&mut app, Some(bought));
            }
            assert!(sent(&mut app).is_empty());
            assert_eq!(bag(&app), landed);
            for id in [OK, STOP] {
                assert_eq!(control(app.world_mut(), id), None, "no box is left");
            }
        }
    }

    /// The player buys no more of those for a while, and the store asks before it closes.
    #[test]
    fn a_store_knows_who_has_bought_bargain_goods() {
        for (good, is_bargain) in [(GOOD, false), (BARGAIN, true)] {
            let (mut app, _peer) = asked(BUY, 9, 200, "1");
            let mut prompt = app.world_mut().resource_mut::<DealPrompt>();
            prompt.0.as_mut().expect("the deal").good = good;
            press(&mut app, OK);
            let bought = InventoryOperationResult::BuyIntoPet {
                cos_unique_id: PET,
                tab: 1,
                slot: 4,
                destinations: vec![3],
                quantity: 1,
            };
            answered(&mut app, Some(bought));
            let sale = app.world().resource::<BargainSale>();
            assert_eq!(sale.bought, is_bargain, "good {good}");
        }
    }

    #[test]
    fn the_store_of_a_trader_opens_with_the_bag_of_the_transport() {
        use CosKind::{GrabPet, Transport};
        for (kind, bargains, opens) in [
            (Transport, Some(false), true),
            (Transport, None, false),
            (GrabPet, Some(false), false),
        ] {
            let mut world = World::new();
            let cos = vec![pet(kind, 0)];
            world.insert_resource(CosState { cos });
            world.init_resource::<CosBarSubject>();
            world.init_resource::<CosWindowState>();
            world.init_resource::<Messages<OpenStore>>();
            let npc = Entity::PLACEHOLDER;
            world.write_message(OpenStore { npc, bargains });

            world
                .run_system_once(open_transport_bag)
                .expect("the system runs");
            let case = format!("{kind:?}, bargain goods {bargains:?}");
            let subject = world.resource::<CosBarSubject>().0;
            assert_eq!(subject, opens.then_some(Transport), "{case}");
            let window = world.resource::<CosWindowState>();
            assert_eq!(window.open, opens, "{case}");
            assert_eq!(window.page == CosPage::Inventory, opens, "{case}");
        }
    }

    #[test]
    fn the_next_trade_waits_until_the_one_before_is_over() {
        let (mut app, _peer) = asked(BUY, 1000, 200, "450");
        press(&mut app, OK);
        assert_eq!(sent(&mut app).len(), 1);
        app.insert_resource(DealPrompt(Some(deal(BUY, 1000, 200))));
        app.update();
        press(&mut app, OK);
        assert!(sent(&mut app).is_empty());

        // a refusal ends the first one, whatever is left of it
        answered(&mut app, None);
        assert!(sent(&mut app).is_empty());
        press(&mut app, OK);
        assert_eq!(sent(&mut app).len(), 1);
    }

    #[test]
    fn goods_that_are_sold_are_gone() {
        let sale = Way::Sell { slot: 2, paid: 150 };
        let (mut app, _peer) = asked(sale, 20, 20, "5");
        press(&mut app, OK);
        let request = vec![20, 11, 0, 0, 0, 2, 5, 0, 3, 0, 0, 0];
        assert_eq!(sent(&mut app), [(0x7034, request)]);
        let sold = InventoryOperationResult::SellFromPet {
            cos_unique_id: PET,
            slot: 2,
            quantity: 5,
            npc_unique_id: TRADER,
            number: BUYBACK_SLOT_NONE,
        };
        answered(&mut app, Some(sold));
        assert_eq!(bag(&app), [(2, 15)]);
        assert!(app.world().resource::<StoreState>().buyback.is_empty());
    }

    /// 35 are typed, and the 20 there are count.
    #[test]
    fn the_box_names_what_a_sale_earns_or_loses() {
        for (paid, amounts) in [
            (150, ["2,000", "3,000", "1,000"]),
            (80, ["2,000", "1,600", "-400"]),
        ] {
            let (mut app, _peer) = asked(Way::Sell { slot: 2, paid }, 20, 20, "35");
            let shown = [COST, PAID, PROFIT].map(|id| text_on(app.world_mut(), id));
            assert_eq!(shown.map(Option::unwrap), amounts);
            let mut scales = app.world_mut().query::<&ComboBox>();
            let scale = scales.single(app.world()).expect("one scale");
            assert!(scale.entries.is_empty());
        }
    }

    /// The gold is enough for 320, and the transport has room for 350.
    #[test]
    fn the_stars_go_by_the_number_and_the_number_by_the_star_that_is_picked() {
        let (mut app, _peer) = asked(BUY, 320, 50, "1");
        let stars = Some([100, 200, 300, 400, 350]);
        let buys = Deal {
            stars,
            ..deal(BUY, 320, 50)
        };
        app.insert_resource(DealPrompt(Some(buys)));
        app.update();

        for (typed, chosen) in [("0", 0), ("100", 0), ("101", 1), ("320", 3)] {
            type_into::<Pieces>(&mut app, typed);
            app.update();
            let world = app.world_mut();
            let mut scales = world.query_filtered::<&ComboBox, With<Scale>>();
            let scale = scales.single(world).expect("one scale");
            assert_eq!((scale.entries.len(), scale.chosen), (5, chosen), "{typed}");
        }
        for (index, pieces) in [(0, "100"), (2, "300"), (3, "320"), (4, "320")] {
            let world = app.world_mut();
            let entity = control(world, SCALE).expect("the box is drawn");
            world.trigger(EntryPicked { entity, index });
            let mut fields = world.query_filtered::<&EditableText, With<Pieces>>();
            let edits = &fields.single(world).expect("one field").pending_edits;
            let typed = [TextEdit::SelectAll, TextEdit::Insert(pieces.into())];
            assert!(edits.ends_with(&typed), "{index}: {edits:?}");
        }
    }

    #[test]
    fn to_sell_none_closes_the_box_and_to_buy_none_does_nothing() {
        for (way, is_open) in [(BUY, true), (Way::Sell { slot: 2, paid: 150 }, false)] {
            let (mut app, _peer) = asked(way, 20, 20, "0");
            press(&mut app, OK);
            assert!(sent(&mut app).is_empty());
            assert_eq!(control(app.world_mut(), OK).is_some(), is_open);
        }
    }
}
