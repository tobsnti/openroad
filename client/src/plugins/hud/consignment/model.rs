//! What the account has with the merchant for consigned goods, and what a search there found.
//!
//! The merchant tells of every change, so nothing here runs ahead of its answers. The goods belong
//! to the account, not to a place: the client asks for them once after the entry, wherever the
//! character is `[V capture, peer vSRO]`, and hears of what becomes of them after that. The rest is
//! `[F OpenVSRO, e404152d5: CNetProcessThird, CGInterface::ShowOpenMarketWindow]`.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use bevy::prelude::*;
use packets::agent::character_data::InventoryItem;
use packets::agent::consignment::consignment_terms::{Terms, COMMON};
use packets::agent::consignment::{
    consignment_page, consignment_search, consignment_state, ConsignedGood, ConsignmentBuyResponse,
    ConsignmentChange, ConsignmentCloseRequest, ConsignmentCloseResponse, ConsignmentItemRequest,
    ConsignmentListRequest, ConsignmentListResponse, ConsignmentOffer, ConsignmentRegisterResponse,
    ConsignmentSearchRequest, ConsignmentSearchResponse, ConsignmentSettleResponse,
    ConsignmentTicketEnd, ConsignmentTicketExtend, ConsignmentTicketStart,
    ConsignmentUnregisterResponse, ConsignmentUpdate, FoundGood, RegisteredGood,
};
use packets::agent::prelude::CharacterDataEnd;

use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::market_search::{Inquiry, Search, Step};
use crate::plugins::hud::npc_dialog::model::{NpcDialogState, OpenConsignment};
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::{item_name, Tables};

/// How many goods a page of the window shows.
pub const ROWS: usize = 10;

const SOLD: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_SELL",
    "(%s) has been sold through consignment.",
);
const EXPIRED: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_SELL_TIME_OVER",
    "The consignment period for (%s) has expired.",
);
const GONE: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_ITEM_DELETE",
    "It has been 28 days since (%s) was registered for (sold through) consignment.  \
     The item has now been deleted.",
);
const SOON_GONE: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_DELETE_WARNING",
    "(%s) registered for (sold through) consignment will be deleted in %d day(s).",
);
const BOUGHT: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_SELL_COMMODITY",
    "You have purchased [%s].",
);
/// So many days before a good is gone the player is reminded of it.
const REMIND_AT: [u32; 4] = [10, 5, 2, 1];

/// The pages of the window, in the order of its tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Search,
    Register,
    Settle,
}

/// The good that a row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// One that the merchant has, by its number.
    Good(u32),
    /// One that still lies in this slot of the bag.
    Waiting(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Until then, in seconds since 1970.
    ForSale(u32),
    Sold,
    Expired,
    Waiting,
}

/// What a row shows of a good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub which: Which,
    pub ref_id: u32,
    pub pieces: u32,
    pub price: u64,
    pub fate: Fate,
}

impl From<&ConsignedGood> for Line {
    fn from(good: &ConsignedGood) -> Self {
        Self {
            which: Which::Good(good.id),
            ref_id: good.ref_id,
            pieces: good.pieces,
            price: good.price,
            fate: match good.state {
                consignment_state::SOLD => Fate::Sold,
                consignment_state::EXPIRED => Fate::Expired,
                _ => Fate::ForSale(good.ends),
            },
        }
    }
}

impl From<&FoundGood> for Line {
    fn from(good: &FoundGood) -> Self {
        Self {
            which: Which::Good(good.id),
            ref_id: good.ref_id,
            pieces: good.pieces,
            price: good.price,
            fate: Fate::ForSale(good.ends),
        }
    }
}

impl From<&ConsignmentOffer> for Line {
    fn from(offer: &ConsignmentOffer) -> Self {
        Self {
            which: Which::Waiting(offer.slot),
            ref_id: offer.ref_id,
            pieces: offer.pieces,
            price: offer.price,
            fate: Fate::Waiting,
        }
    }
}

/// What the player takes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeBack {
    Chosen(Line),
    AllWaiting,
    AllExpired,
}

/// The gold of the sold goods.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Balance {
    pub prices: u64,
    pub selling_fees: u64,
    pub deposits: u64,
}

impl Balance {
    /// What the player gets.
    pub fn left(&self) -> u64 {
        (self.prices + self.deposits).saturating_sub(self.selling_fees)
    }
}

/// A ticket of the item mall, which betters the terms of the merchant for a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub ref_id: u32,
    /// In seconds since 1970.
    pub ends: u32,
    /// For how many seconds one ticket runs.
    pub runs: u32,
    pub terms: Terms,
}

impl Ticket {
    /// In seconds.
    pub fn left(&self) -> u32 {
        self.ends.saturating_sub(now())
    }

    /// How much of one ticket is left. Several run one after the other.
    pub fn fraction(&self) -> f32 {
        (self.left() as f32 / self.runs.max(1) as f32).min(1.0)
    }
}

#[derive(Resource, Default)]
pub struct Consignment {
    /// The merchant that the player deals with. The window is there as long as this is.
    pub npc: Option<Entity>,
    pub page: Page,
    pub chosen: Option<Which>,
    /// The goods of the account, also the sold ones and those that nobody bought.
    pub own: Vec<ConsignedGood>,
    /// Goods with a price that the player has not left yet.
    pub waiting: Vec<ConsignmentOffer>,
    /// Goods that the merchant was asked to take, until it answers.
    leaving: Vec<ConsignmentOffer>,
    pub ticket: Option<Ticket>,
    /// Which ten of the goods that are not sold show, from 0, and which ten of the sold ones.
    own_page: u8,
    sold_page: u8,
    /// What the player searches for, and what the merchant found of it.
    pub search: Search<FoundGood>,
    /// Whether the merchant keeps what it found, until it hears that the window closed.
    searched: bool,
    /// All that there is to know of the goods that the player asked about, by their numbers.
    pub known: BTreeMap<u32, InventoryItem>,
    asked: bool,
}

impl Consignment {
    pub fn open(&mut self, npc: Entity) {
        self.npc = Some(npc);
        self.search = Search::default();
        (self.own_page, self.sold_page) = (0, 0);
        self.show(Page::Search);
    }

    /// What was not left yet stays in the bag.
    pub fn close(&mut self) {
        self.npc = None;
        self.chosen = None;
        self.waiting.clear();
    }

    pub fn show(&mut self, page: Page) {
        self.page = page;
        self.chosen = None;
    }

    /// What the merchant asks for now.
    pub fn terms(&self) -> Terms {
        self.ticket.map_or(COMMON, |ticket| ticket.terms)
    }

    /// The goods that show.
    pub fn lines(&self) -> Vec<Line> {
        let own = |sold: bool, page: u8| {
            let goods = self.own.iter().map(Line::from);
            let goods = goods.filter(move |line| (line.fate == Fate::Sold) == sold);
            goods.skip(usize::from(page) * ROWS).take(ROWS)
        };
        match self.page {
            Page::Search => self.search.shown().iter().map(Line::from).collect(),
            Page::Register => {
                let in_the_bag = self.leaving.iter().chain(&self.waiting).map(Line::from);
                own(false, self.own_page).chain(in_the_bag).collect()
            }
            Page::Settle => own(true, self.sold_page).collect(),
        }
    }

    /// Over how many pages these goods go, and which one shows.
    pub fn pages(&self) -> (u8, u8) {
        let sold = self.sold().len();
        // Goods that a ticket left behind keep their pages.
        let room = self.terms().most_goods.max(self.own.len() - sold);
        match self.page {
            Page::Search => (self.search.pages, self.search.page),
            Page::Register => (page_count(room), self.own_page),
            Page::Settle => (page_count(sold), self.sold_page),
        }
    }

    /// The pages of goods that are not sold, up to the first that has room. The merchant takes
    /// goods page by page.
    fn begun_pages(&self) -> u8 {
        let left = self.own.len() - self.sold().len();
        let has_room = left < self.terms().most_goods;
        page_count(left + usize::from(has_room))
    }

    /// Show another ten of the own goods, unless a page before them has room. What waits goes back
    /// to the bag.
    pub fn turn_to(&mut self, page: u8) -> bool {
        if self.page == Page::Settle {
            self.sold_page = page;
        } else if page < self.begun_pages() && self.leaving.is_empty() {
            self.own_page = page;
            self.waiting.clear();
        } else {
            return false;
        }
        self.chosen = None;
        true
    }

    /// Goods that went may have taken the page that shows with them.
    fn turn_back(&mut self) {
        let last = self.begun_pages() - 1;
        if self.own_page > last {
            self.own_page = last;
            self.waiting.clear();
        }
        let last = page_count(self.sold().len()).saturating_sub(1);
        self.sold_page = self.sold_page.min(last);
    }

    /// Whether no more goods can be left on the page that shows.
    pub fn is_full(&self) -> bool {
        self.lines().len() >= ROWS || self.count() >= self.terms().most_goods
    }

    pub fn chosen_line(&self) -> Option<Line> {
        let chosen = self.chosen?;
        self.lines().into_iter().find(|line| line.which == chosen)
    }

    /// The chosen good, or else all that waits, or else all that nobody bought.
    pub fn to_take_back(&self) -> Option<TakeBack> {
        if let Some(line) = self.chosen_line() {
            Some(TakeBack::Chosen(line))
        } else if !self.waiting.is_empty() {
            Some(TakeBack::AllWaiting)
        } else {
            let mut own = self.own.iter();
            let expired = own.any(|good| good.state == consignment_state::EXPIRED);
            expired.then_some(TakeBack::AllExpired)
        }
    }

    /// The chosen one of the goods of all players.
    pub fn found_good(&self) -> Option<&FoundGood> {
        let good = |good: &&FoundGood| self.chosen == Some(Which::Good(good.id));
        let found = (self.page == Page::Search).then(|| self.search.shown());
        found?.iter().find(good)
    }

    /// The question for all that there is to know of a good on the page that shows. The merchant
    /// finds one of another player by that one's name.
    pub fn item_request(&self, line: &Line) -> Option<ConsignmentItemRequest> {
        let Which::Good(id) = line.which else {
            return None;
        };
        let mut found = self.search.shown().iter();
        let (page, seller) = match self.page {
            Page::Search => {
                let good = found.find(|good| good.id == id)?;
                (consignment_page::FOUND, good.seller.clone())
            }
            Page::Register | Page::Settle => (consignment_page::OWN, String::new()),
        };
        Some(ConsignmentItemRequest {
            page,
            seller,
            id,
            ref_id: line.ref_id,
        })
    }

    /// Whether the merchant is to get what lies in this slot of the bag.
    pub fn holds(&self, slot: u8) -> bool {
        let mut offers = self.leaving.iter().chain(&self.waiting);
        offers.any(|offer| offer.slot == slot)
    }

    /// How many goods the account has, or will have once all that waits is left.
    pub fn count(&self) -> usize {
        self.own.len() + self.leaving.len() + self.waiting.len()
    }

    /// What the seller paid for the goods that are not sold.
    pub fn deposits(&self) -> u64 {
        let goods = self.own.iter();
        let not_sold = goods.filter(|good| good.state != consignment_state::SOLD);
        not_sold.map(|good| good.deposit).sum()
    }

    pub fn balance(&self) -> Balance {
        let goods = self.own.iter();
        let sold = goods.filter(|good| good.state == consignment_state::SOLD);
        sold.fold(Balance::default(), |sum, good| Balance {
            prices: sum.prices + good.price,
            selling_fees: sum.selling_fees + good.selling_fee,
            deposits: sum.deposits + good.deposit,
        })
    }

    /// The numbers of the sold goods.
    pub fn sold(&self) -> Vec<u32> {
        let goods = self.own.iter();
        let sold = goods.filter(|good| good.state == consignment_state::SOLD);
        sold.map(|good| good.id).collect()
    }

    /// Whether the merchant can be asked to take what waits. Its answer does not say which question
    /// it belongs to, so there is one at a time.
    pub fn can_leave(&self) -> bool {
        self.leaving.is_empty() && !self.waiting.is_empty()
    }

    /// The merchant was asked to take all that waits.
    pub fn leave(&mut self) {
        self.leaving.append(&mut self.waiting);
    }

    /// The merchant has a good now. It does not repeat the pieces and the price.
    fn registered(&mut self, good: &RegisteredGood) {
        let mut offers = self.leaving.iter();
        let Some(at) = offers.position(|offer| offer.slot == good.slot) else {
            return;
        };
        let ConsignmentOffer { pieces, price, .. } = self.leaving.remove(at);
        self.own.push(ConsignedGood {
            id: good.id,
            state: good.state,
            ref_id: good.ref_id,
            pieces,
            price,
            deposit: good.deposit,
            selling_fee: good.selling_fee,
            ends: good.ends,
        });
    }

    fn change(&mut self, change: &ConsignmentChange) {
        if change.state == consignment_state::GONE {
            self.remove(change.id);
        } else if let Some(good) = self.own.iter_mut().find(|good| good.id == change.id) {
            good.state = change.state;
            good.ends = change.ends;
            self.turn_back();
        }
    }

    /// The merchant does not have this good any longer.
    fn remove(&mut self, id: u32) {
        self.own.retain(|good| good.id != id);
        self.search.retain(|good| good.id != id);
        self.chosen = self.chosen.filter(|chosen| *chosen != Which::Good(id));
        self.turn_back();
    }
}

/// How many pages so many goods fill.
fn page_count(goods: usize) -> u8 {
    u8::try_from(goods.div_ceil(ROWS)).unwrap_or(u8::MAX)
}

/// The question for the merchant. One for another page does not name the grade again.
fn search_request(next: Inquiry) -> ConsignmentSearchRequest {
    let (step, grade) = match next.step {
        Step::First => (consignment_search::FIRST, next.grade),
        Step::Again => (consignment_search::AGAIN, next.grade),
        Step::Page => (consignment_search::PAGE, 0),
    };
    ConsignmentSearchRequest {
        step,
        page: next.page,
        kind: next.kind,
        grade,
        name: String::new(),
    }
}

/// Seconds since 1970, as the merchant counts.
pub fn now() -> u32 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        u32::try_from(since.as_secs()).unwrap_or(u32::MAX)
    })
}

/// What there is to say of a good in this state.
fn news(state: u8) -> Option<(&'static str, &'static str)> {
    match state {
        consignment_state::SOLD => Some(SOLD),
        consignment_state::EXPIRED => Some(EXPIRED),
        consignment_state::GONE => Some(GONE),
        _ => None,
    }
}

/// After how many days a good is gone, if that is a day to remind the player.
fn reminder(good: &ConsignedGood, now: u32) -> Option<u32> {
    let days = good.ends.saturating_sub(now) / (24 * 60 * 60);
    let waits = good.state != consignment_state::FOR_SALE;
    (waits && REMIND_AT.contains(&days)).then_some(days)
}

/// A line about an item.
fn line_about(tables: &Tables, (key, english): (&str, &str), ref_id: u32, days: u32) -> String {
    let name = item_name(&tables.item_data, &tables.text_names, ref_id);
    let words = tables.ui_strings.get_or(key, english);
    format_template(words, &[&name, &days.to_string()])
}

pub fn ask_for_own_goods(
    mut entries: MessageReader<CharacterDataEnd>,
    out: NetOut,
    mut state: ResMut<Consignment>,
) {
    if entries.read().count() > 0 && !state.asked {
        state.asked = out.send(ConsignmentListRequest);
    }
}

/// 0xB50E.
pub fn on_own_goods(
    mut answers: MessageReader<ConsignmentListResponse>,
    tables: Res<Tables>,
    mut state: ResMut<Consignment>,
    mut log: ResMut<SystemMessageLog>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        let goods = match answer {
            ConsignmentListResponse::Goods { goods } => goods,
            ConsignmentListResponse::Refused { code } => {
                refusals.write(Refusal::Consignment(*code));
                continue;
            }
        };
        let now = now();
        for good in goods {
            let reminder = reminder(good, now).map(|days| (SOON_GONE, days));
            let news = news(good.state).map(|words| (words, 0));
            for (words, days) in news.into_iter().chain(reminder) {
                log.tell(line_about(&tables, words, good.ref_id, days));
            }
        }
        state.own.clone_from(goods);
    }
}

/// 0x350D.
pub fn on_change(
    mut updates: MessageReader<ConsignmentUpdate>,
    tables: Res<Tables>,
    mut state: ResMut<Consignment>,
    mut log: ResMut<SystemMessageLog>,
) {
    for change in updates.read().flat_map(|update| &update.goods) {
        if let Some(words) = news(change.state) {
            log.tell(line_about(&tables, words, change.ref_id, 0));
        }
        state.change(change);
    }
}

/// 0x3530 to 0x3532.
pub fn on_ticket(
    mut starts: MessageReader<ConsignmentTicketStart>,
    mut extensions: MessageReader<ConsignmentTicketExtend>,
    mut ends: MessageReader<ConsignmentTicketEnd>,
    tables: Res<Tables>,
    mut state: ResMut<Consignment>,
) {
    let start = |start: &ConsignmentTicketStart| (start.ref_id, start.seconds_left);
    let extension = |more: &ConsignmentTicketExtend| (more.ref_id, more.seconds_left);
    let runs = starts.read().map(start);
    for (ref_id, seconds_left) in runs.chain(extensions.read().map(extension)) {
        let row = tables.item_data.get(&(ref_id as i32));
        let gives = row.and_then(|row| row.consignment_ticket());
        state.ticket = gives.map(|(runs, terms)| Ticket {
            ref_id,
            ends: now().saturating_add(seconds_left),
            runs,
            terms,
        });
    }
    if ends.read().count() > 0 {
        state.ticket = None;
        state.turn_back();
    }
}

/// 0xB508: the goods left the bag, all of them or none.
pub fn on_registered(
    mut answers: MessageReader<ConsignmentRegisterResponse>,
    mut bags: Query<&mut Inventory, With<Player>>,
    mut state: ResMut<Consignment>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        match answer {
            ConsignmentRegisterResponse::Registered { goods } => {
                for good in goods {
                    state.registered(good);
                    for mut bag in &mut bags {
                        bag.take_slot(good.slot);
                    }
                }
            }
            ConsignmentRegisterResponse::Refused { code } => {
                refusals.write(Refusal::Consignment(*code));
                let state = &mut *state;
                if state.npc.is_some() {
                    state.waiting.append(&mut state.leaving);
                }
            }
        }
        state.leaving.clear();
    }
}

/// 0xB509: goods are back in the bag.
pub fn on_returned(
    mut answers: MessageReader<ConsignmentUnregisterResponse>,
    tables: Res<Tables>,
    mut bags: Query<&mut Inventory, With<Player>>,
    mut state: ResMut<Consignment>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        if let ConsignmentUnregisterResponse::Refused { code } = answer {
            refusals.write(Refusal::Consignment(*code));
            continue;
        }
        let Some(goods) = answer.goods(&tables.item_data) else {
            warn!("consignment: 0xB509 does not read, relog to see the goods");
            continue;
        };
        for good in goods {
            state.remove(good.id);
            for mut bag in &mut bags {
                bag.gain_item(good.item.clone());
            }
        }
    }
}

/// 0xB50A: a good of someone else is ours.
pub fn on_bought(
    mut answers: MessageReader<ConsignmentBuyResponse>,
    tables: Res<Tables>,
    mut bags: Query<&mut Inventory, With<Player>>,
    mut state: ResMut<Consignment>,
    mut log: ResMut<SystemMessageLog>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        if let ConsignmentBuyResponse::Refused { code } = answer {
            refusals.write(Refusal::Consignment(*code));
            continue;
        }
        let Some(good) = answer.good(&tables.item_data) else {
            warn!("consignment: 0xB50A does not read, relog to see the good");
            continue;
        };
        log.tell(line_about(&tables, BOUGHT, good.item.ref_id, 0));
        state.remove(good.id);
        for mut bag in &mut bags {
            bag.gain_item(good.item.clone());
        }
    }
}

/// 0xB50B: the player has the gold of these goods.
pub fn on_settled(
    mut answers: MessageReader<ConsignmentSettleResponse>,
    mut state: ResMut<Consignment>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        match answer {
            ConsignmentSettleResponse::Settled { ids } => {
                ids.iter().for_each(|id| state.remove(*id));
            }
            ConsignmentSettleResponse::Refused { code } => {
                refusals.write(Refusal::Consignment(*code));
            }
        }
    }
}

/// 0xB50C.
pub fn on_found(
    mut answers: MessageReader<ConsignmentSearchResponse>,
    tables: Res<Tables>,
    mut state: ResMut<Consignment>,
    mut refusals: MessageWriter<Refusal>,
    mut log: ResMut<SystemMessageLog>,
) {
    for answer in answers.read() {
        match answer {
            ConsignmentSearchResponse::Found { pages, goods, .. } => {
                state.search.answered(Some(*pages), goods.clone());
                state.search.tell_if_empty(&mut log, &tables.ui_strings);
            }
            ConsignmentSearchResponse::Refused { code } => {
                refusals.write(Refusal::Consignment(*code));
                state.search.answered(None, Vec::new());
            }
        }
    }
}

/// 0x750C, whenever the page that shows is not there yet.
pub fn ask_for_goods(out: NetOut, mut state: ResMut<Consignment>) {
    let next = state.bypass_change_detection().search.next_inquiry();
    if let Some(next) = next {
        state.searched = true;
        out.send(search_request(next));
    }
}

/// 0x7507, once the window has closed after a search.
pub fn end_search(out: NetOut, mut state: ResMut<Consignment>) {
    if state.npc.is_none() && state.searched {
        out.send(ConsignmentCloseRequest);
        state.searched = false;
    }
}

/// 0xB507.
pub fn on_search_ended(
    mut answers: MessageReader<ConsignmentCloseResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        if let ConsignmentCloseResponse::Refused { code } = answer {
            refusals.write(Refusal::Consignment(*code));
        }
    }
}

/// The merchant agreed to a talk about its goods.
pub fn open_window(mut requests: MessageReader<OpenConsignment>, mut state: ResMut<Consignment>) {
    for &OpenConsignment { npc } in requests.read() {
        state.open(npc);
    }
}

/// The window closes with the talk: the player walked away, or picked another target.
pub fn close_with_dialog(dialog: Res<NpcDialogState>, mut state: ResMut<Consignment>) {
    if state.npc.is_some() && dialog.npc() != state.npc {
        state.close();
    }
}

#[cfg(test)]
pub(super) mod test {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use packets::agent::character_data::ItemTypeData;

    pub fn good(id: u32, state: u8) -> ConsignedGood {
        ConsignedGood {
            id,
            state,
            ref_id: 3630,
            pieces: 1,
            price: 2_000_000,
            deposit: 20_000,
            selling_fee: 60_000,
            ends: 0,
        }
    }

    fn offer(slot: u8) -> ConsignmentOffer {
        ConsignmentOffer {
            slot,
            pieces: 5,
            ref_id: 4,
            kind: 0,
            price: 300,
        }
    }

    fn registered(slot: u8, id: u32) -> RegisteredGood {
        RegisteredGood {
            slot,
            state: consignment_state::FOR_SALE,
            id,
            ref_id: 4,
            deposit: 0,
            selling_fee: 0,
            ends: 99,
        }
    }

    fn change(id: u32, state: u8) -> ConsignmentChange {
        ConsignmentChange {
            id,
            ref_id: 4,
            state,
            ends: 100,
        }
    }

    fn found(id: u32) -> FoundGood {
        FoundGood {
            id,
            seller: "Seller".to_owned(),
            state: consignment_state::FOR_SALE,
            ref_id: 4,
            pieces: 1,
            price: 300,
            ends: 99,
        }
    }

    fn rows(state: &mut Consignment, page: Page) -> Vec<Which> {
        state.show(page);
        state.lines().iter().map(|line| line.which).collect()
    }

    #[test]
    fn a_good_goes_from_the_bag_to_the_merchant_and_becomes_gold() {
        use Which::{Good, Waiting};
        let mut state = Consignment {
            own: vec![good(1, consignment_state::EXPIRED)],
            waiting: vec![offer(13), offer(14)],
            ..default()
        };
        let all = [Good(1), Waiting(13), Waiting(14)];
        assert_eq!(rows(&mut state, Page::Register), all);

        assert!(state.can_leave());
        state.leave();
        assert!(!state.can_leave(), "one question at a time");
        assert_eq!(rows(&mut state, Page::Register), all);
        assert!(state.holds(13) && !state.holds(15));

        state.registered(&registered(13, 2));
        let left = state.own[1].clone();
        assert_eq!((left.pieces, left.price, left.ends), (5, 300, 99));
        assert!(!state.holds(13));
        assert_eq!(state.count(), 3);

        state.change(&change(2, consignment_state::SOLD));
        assert_eq!(rows(&mut state, Page::Register), [Good(1), Waiting(14)]);
        assert_eq!(rows(&mut state, Page::Settle), [Good(2)]);
        assert_eq!(state.sold(), [2]);

        state.change(&change(2, consignment_state::GONE));
        assert!(rows(&mut state, Page::Settle).is_empty());
    }

    #[test]
    fn a_ticket_gives_pages_that_fill_one_after_the_other() {
        let for_sale = |id| good(id, consignment_state::FOR_SALE);
        let terms = Terms {
            most_goods: 40,
            ..COMMON
        };
        let mut state = Consignment {
            page: Page::Register,
            own: (1..=9).map(for_sale).collect(),
            ticket: Some(Ticket {
                ref_id: 35582,
                ends: 0,
                runs: 0,
                terms,
            }),
            ..default()
        };
        assert_eq!(state.pages(), (4, 0));
        assert!(!state.is_full() && !state.turn_to(1), "this one has room");
        state.own.push(for_sale(10));
        assert!(state.is_full() && !state.turn_to(2));
        assert!(state.turn_to(1) && !state.is_full());
        state.waiting.push(offer(13));
        assert_eq!(rows(&mut state, Page::Register), [Which::Waiting(13)]);

        state.change(&change(1, consignment_state::SOLD));
        assert_eq!(state.pages(), (4, 0));
        assert_eq!(state.lines().len(), 9);
        assert!(state.waiting.is_empty(), "it was left on another page");
    }

    #[test]
    fn two_tickets_fill_the_gauge_of_one() {
        let fraction = |seconds| {
            let ticket = Ticket {
                ref_id: 35582,
                ends: now() + seconds,
                runs: 1000,
                terms: COMMON,
            };
            (ticket.fraction() * 10.0).round()
        };
        assert_eq!([500, 1500].map(fraction), [5.0, 10.0]);
    }

    #[test]
    fn goods_that_a_ticket_left_behind_keep_their_pages() {
        let goods = |state| (1..=13).map(move |id| good(id, state));
        let mut state = Consignment {
            page: Page::Register,
            own: goods(consignment_state::EXPIRED).collect(),
            ..default()
        };
        assert_eq!(state.pages(), (2, 0));
        assert!(state.turn_to(1));
        assert_eq!(state.lines().len(), 3);
        assert!(state.is_full(), "without a ticket ten are the most");

        state.own = goods(consignment_state::SOLD).collect();
        assert_eq!(rows(&mut state, Page::Settle).len(), 10);
        assert!(state.turn_to(1));
        assert_eq!(state.lines().len(), 3);
        (11..=13).for_each(|id| state.remove(id));
        assert_eq!(state.pages(), (1, 0));
    }

    #[test]
    fn the_merchant_hears_once_that_the_window_closed_after_a_search() {
        let mut app = App::new();
        app.init_resource::<Consignment>()
            .add_systems(Update, (end_search, ask_for_goods).chain());
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        let mut opcodes = |npc: Option<Entity>, search: bool| {
            let mut state = app.world_mut().resource_mut::<Consignment>();
            state.npc = npc;
            if search {
                state.search.look_for(33, 7);
            }
            app.update();
            let mut servers = app.world_mut().query::<&SilkroadConnection>();
            let sent = servers.single(app.world()).expect("one server").queued();
            sent.iter().map(|(opcode, _)| *opcode).collect::<Vec<_>>()
        };
        let (merchant, nothing) = (Some(Entity::PLACEHOLDER), [0; 0]);
        assert_eq!(opcodes(merchant, false), nothing);
        assert_eq!(opcodes(None, false), nothing, "there was no search");
        assert_eq!(opcodes(merchant, true), [0x750C]);
        assert_eq!(opcodes(None, false), [0x7507]);
        assert_eq!(opcodes(None, false), nothing);
    }

    #[test]
    fn the_gold_of_the_sold_goods_is_the_price_and_the_deposit_less_the_fee() {
        let state = Consignment {
            own: vec![
                good(1, consignment_state::SOLD),
                good(2, consignment_state::FOR_SALE),
                good(3, consignment_state::SOLD),
            ],
            ..default()
        };
        let want = Balance {
            prices: 4_000_000,
            selling_fees: 120_000,
            deposits: 40_000,
        };
        assert_eq!(state.balance(), want);
        assert_eq!(want.left(), 3_920_000);
        assert_eq!(state.deposits(), 20_000);
    }

    #[test]
    fn a_question_for_another_page_does_not_name_the_grade() {
        let asked = |step| {
            let request = search_request(Inquiry {
                step,
                page: 1,
                kind: 33,
                grade: 7,
            });
            (request.step, request.page, request.kind, request.grade)
        };
        assert_eq!(asked(Step::First), (1, 1, 33, 7));
        assert_eq!(asked(Step::Again), (2, 1, 33, 7));
        assert_eq!(asked(Step::Page), (3, 1, 33, 0));
    }

    #[test]
    fn a_question_about_a_found_good_names_its_seller() {
        let mut state = Consignment {
            own: vec![good(1, consignment_state::FOR_SALE)],
            waiting: vec![offer(13)],
            ..default()
        };
        state.search.look_for(3, 0);
        state.search.next_inquiry();
        state.search.answered(Some(1), vec![found(7)]);
        let mut questions = |page| {
            state.show(page);
            let lines = state.lines();
            let questions = lines.iter().map(|line| state.item_request(line));
            questions.collect::<Vec<_>>()
        };
        let question = |page, seller: &str, id, ref_id| {
            Some(ConsignmentItemRequest {
                page,
                seller: seller.to_owned(),
                id,
                ref_id,
            })
        };
        let of_seven = question(consignment_page::FOUND, "Seller", 7, 4);
        assert_eq!(questions(Page::Search), [of_seven]);
        let of_one = question(consignment_page::OWN, "", 1, 3630);
        assert_eq!(questions(Page::Register), [of_one, None]);
    }

    #[test]
    fn a_bought_good_leaves_the_page_and_the_choice() {
        let mut state = Consignment::default();
        state.search.look_for(33, 0);
        state.search.next_inquiry();
        state.search.answered(Some(1), vec![found(1), found(2)]);
        state.chosen = Some(Which::Good(1));
        assert_eq!(state.chosen_line().map(|line| line.price), Some(300));
        state.remove(1);
        assert_eq!(state.chosen, None);
        assert_eq!(rows(&mut state, Page::Search), [Which::Good(2)]);
    }

    #[test]
    fn four_days_remind_of_a_good_that_waits_for_its_seller() {
        const DAY: u32 = 24 * 60 * 60;
        let after = |state, days| {
            let good = ConsignedGood {
                ends: 1_000 + days * DAY,
                ..good(1, state)
            };
            reminder(&good, 1_000)
        };
        let days: Vec<_> = (0..29).filter_map(|days| after(1, days)).collect();
        assert_eq!(days, [1, 2, 5, 10]);
        assert_eq!(after(consignment_state::EXPIRED, 5), Some(5));
        assert_eq!(after(consignment_state::FOR_SALE, 2), None);
    }

    fn potion(slot: u8) -> InventoryItem {
        InventoryItem {
            slot,
            rent: default(),
            ref_id: 4,
            data: ItemTypeData::Expendable {
                stack_count: 5,
                assimilation_prob: None,
                mag_params: vec![],
            },
        }
    }

    #[test]
    fn what_the_merchant_takes_leaves_the_bag_and_what_it_refuses_stays() {
        let mut app = App::new();
        app.init_resource::<Tables>()
            .add_message::<ConsignmentRegisterResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, on_registered);
        let world = app.world_mut();
        let mut state = Consignment {
            waiting: vec![offer(13)],
            ..default()
        };
        state.npc = Some(world.spawn_empty().id());
        state.leave();
        world.insert_resource(state);
        let mut bag = Inventory::default();
        bag.gain_item(potion(13));
        let player = world.spawn((Player, bag)).id();

        world.write_message(ConsignmentRegisterResponse::Refused { code: 0x7008 });
        app.update();
        let state = app.world().resource::<Consignment>();
        assert_eq!(state.waiting, [offer(13)], "it can be left again");
        assert!(app
            .world()
            .get::<Inventory>(player)
            .unwrap()
            .get(13)
            .is_some());

        let world = app.world_mut();
        world.resource_mut::<Consignment>().leave();
        world.write_message(ConsignmentRegisterResponse::Registered {
            goods: vec![registered(13, 2)],
        });
        app.update();
        assert!(app
            .world()
            .get::<Inventory>(player)
            .unwrap()
            .get(13)
            .is_none());
        assert_eq!(app.world().resource::<Consignment>().count(), 1);
    }

    #[test]
    fn the_client_asks_for_the_own_goods_once() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.init_resource::<Consignment>()
            .add_message::<CharacterDataEnd>()
            .add_systems(Update, ask_for_own_goods);
        let world = app.world_mut();
        let agent = world.spawn((connection, AgentConnection)).id();
        for _ in 0..2 {
            app.world_mut().write_message(CharacterDataEnd);
            app.update();
        }
        let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
        assert_eq!(connection.queued().len(), 1);
    }
}
