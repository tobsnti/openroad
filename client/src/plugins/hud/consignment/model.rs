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
use packets::agent::consignment::{
    consignment_page, consignment_search, consignment_state, ConsignedGood, ConsignmentBuyResponse,
    ConsignmentChange, ConsignmentItemRequest, ConsignmentListRequest, ConsignmentListResponse,
    ConsignmentOffer, ConsignmentRegisterResponse, ConsignmentSearchRequest,
    ConsignmentSearchResponse, ConsignmentSettleResponse, ConsignmentUnregisterResponse,
    ConsignmentUpdate, FoundGood, RegisteredGood,
};
use packets::agent::prelude::CharacterDataEnd;

use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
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
    pub search: Search,
    /// All that there is to know of the goods that the player asked about, by their numbers.
    pub known: BTreeMap<u32, InventoryItem>,
    asked: bool,
}

impl Consignment {
    pub fn open(&mut self, npc: Entity) {
        self.npc = Some(npc);
        self.search = Search::default();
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

    /// The goods on the page that shows.
    pub fn lines(&self) -> Vec<Line> {
        let own = |sold: bool| {
            let goods = self.own.iter().map(Line::from);
            goods.filter(move |line| (line.fate == Fate::Sold) == sold)
        };
        match self.page {
            Page::Search => self.search.shown().iter().map(Line::from).collect(),
            Page::Register => {
                let in_the_bag = self.leaving.iter().chain(&self.waiting).map(Line::from);
                own(false).chain(in_the_bag).collect()
            }
            Page::Settle => own(true).collect(),
        }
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
        }
    }

    /// The merchant does not have this good any longer.
    fn remove(&mut self, id: u32) {
        self.own.retain(|good| good.id != id);
        for page in self.search.found.values_mut() {
            page.retain(|good| good.id != id);
        }
        self.chosen = self.chosen.filter(|chosen| *chosen != Which::Good(id));
    }
}

/// What the player searches for, and what the merchant found of it.
#[derive(Default)]
pub struct Search {
    /// The kind and the grade to search for next.
    wanted: Option<(u32, u8)>,
    kind: u32,
    /// The page that the next answer brings. An answer does not say which it is, so one is asked
    /// for at a time.
    asked: Option<u8>,
    repeated: bool,
    /// The page that shows, from 0.
    pub page: u8,
    pub pages: u8,
    found: BTreeMap<u8, Vec<FoundGood>>,
}

impl Search {
    pub fn look_for(&mut self, kind: u32, grade: u8) {
        self.wanted = Some((kind, grade));
    }

    pub fn shown(&self) -> &[FoundGood] {
        self.found.get(&self.page).map_or(&[], Vec::as_slice)
    }

    /// The question for a new search, or for the page that shows, if it is not there yet.
    fn next_request(&mut self) -> Option<ConsignmentSearchRequest> {
        if self.asked.is_some() {
            return None;
        }
        let (step, grade) = match self.wanted.take() {
            Some((kind, grade)) => {
                let step = match self.repeated {
                    true => consignment_search::AGAIN,
                    false => consignment_search::FIRST,
                };
                *self = Self {
                    kind,
                    repeated: true,
                    ..default()
                };
                (step, grade)
            }
            None if self.page < self.pages && !self.found.contains_key(&self.page) => {
                (consignment_search::PAGE, 0)
            }
            None => return None,
        };
        self.asked = Some(self.page);
        Some(ConsignmentSearchRequest {
            step,
            page: self.page,
            kind: self.kind,
            grade,
            name: String::new(),
        })
    }

    /// A page that the merchant refuses stays empty, or it would be asked for again and again.
    fn answered(&mut self, pages: Option<u8>, goods: Vec<FoundGood>) {
        if let Some(page) = self.asked.take() {
            self.pages = pages.unwrap_or(self.pages);
            self.found.insert(page, goods);
        }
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
    mut state: ResMut<Consignment>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        match answer {
            ConsignmentSearchResponse::Found { pages, goods, .. } => {
                state.search.answered(Some(*pages), goods.clone());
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
    let next = state.bypass_change_detection().search.next_request();
    if let Some(request) = next {
        state.set_changed();
        out.send(request);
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
mod test {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use packets::agent::character_data::ItemTypeData;

    fn good(id: u32, state: u8) -> ConsignedGood {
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
    fn a_search_asks_for_one_page_at_a_time() {
        let mut search = Search::default();
        let asked = |search: &mut Search| {
            let request = search.next_request()?;
            Some((request.step, request.page, request.kind, request.grade))
        };
        assert_eq!(asked(&mut search), None);
        search.look_for(33, 7);
        assert_eq!(asked(&mut search), Some((1, 0, 33, 7)));
        search.answered(Some(3), vec![found(1)]);
        assert_eq!(search.shown(), [found(1)]);

        // the player turns two pages before the first answer is here
        search.page = 1;
        assert_eq!(asked(&mut search), Some((3, 1, 33, 0)));
        search.page = 2;
        assert_eq!(asked(&mut search), None);
        search.answered(Some(3), vec![found(2)]);
        assert_eq!(asked(&mut search), Some((3, 2, 33, 0)));
        search.answered(Some(3), vec![found(3)]);
        assert_eq!(search.shown(), [found(3)]);

        search.page = 1;
        assert_eq!(asked(&mut search), None, "this page is here already");
        search.look_for(34, 0);
        assert_eq!(asked(&mut search), Some((2, 0, 34, 0)));
        assert!(search.shown().is_empty());
    }

    #[test]
    fn a_question_about_a_found_good_names_its_seller() {
        let mut state = Consignment {
            own: vec![good(1, consignment_state::FOR_SALE)],
            waiting: vec![offer(13)],
            ..default()
        };
        state.search.look_for(3, 0);
        state.search.next_request();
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
    fn a_refused_page_is_not_asked_for_again() {
        let mut search = Search {
            pages: 2,
            page: 1,
            ..default()
        };
        assert!(search.next_request().is_some());
        search.answered(None, Vec::new());
        assert_eq!(search.next_request(), None);
        assert_eq!(search.pages, 2);
    }

    #[test]
    fn a_bought_good_leaves_the_page_and_the_choice() {
        let mut state = Consignment::default();
        state.search.look_for(33, 0);
        state.search.next_request();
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
