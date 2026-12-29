//! What the window of the item mall shows: its tabs, their goods, and what the
//! player reserved to buy later. All of it comes from the user's own tables.

use bevy::prelude::*;
use packets::agent::character_data::ItemClassResolver;
use packets::agent::mall::MallBuyRequest;

use crate::assets::textdata::shops::{ShopGood, ShopTab};
use crate::plugins::textdata::{plain_text, Tables};

/// The rows of the menu that have no shop, by their text keys.
const HOT_STORE: &str = "UIIT_STT_SILKMALL_HOT_STORE";
const RESERVED: &str = "UIIT_STT_SILKMALL_SHOPPING_BASKET_LIST";

/// Where a good stands, as a buy names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub shop: u8,
    pub tab: u8,
    pub slot: u8,
}

/// What the tiles show.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Page {
    /// What is new, popular or recommended, a list for each.
    #[default]
    Main,
    Shop {
        shop: u8,
        tab: u8,
    },
    /// One list of the main page, by its bit.
    List(u32),
    Reserved,
    /// The goods with this in their name.
    Found(String),
}

#[derive(Resource, Default)]
pub struct ItemMallState {
    pub open: bool,
    /// The main tab whose lists stand below it, by its text key.
    pub unfolded: Option<String>,
    pub page: Page,
    /// What the player reserved, in the order it did.
    pub reserved: Vec<Place>,
}

impl ItemMallState {
    /// Reserves a good, or takes it back.
    pub fn reserve(&mut self, place: Place) {
        match self.reserved.iter().position(|other| *other == place) {
            Some(at) => {
                self.reserved.remove(at);
            }
            None => self.reserved.push(place),
        }
    }

    /// The key of the word on the button that does so.
    pub fn reserve_key(&self, place: Place) -> &'static str {
        match self.reserved.contains(&place) {
            true => "UIIT_STT_SILKMALL_DEL",
            false => "UIIT_STT_SILKMALL_DO_ZZIM",
        }
    }
}

/// A good of the mall.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub place: Place,
    /// The package it is sold as, by its code name and its number.
    package: String,
    package_id: u32,
    pub ref_id: u32,
    pub name: String,
    pub about: String,
    pub icon: String,
    /// In silk.
    pub price: u64,
    /// How many of the item are in the package.
    pub pieces: u16,
    /// Whether each package goes into a slot of its own.
    pub one_by_one: bool,
    /// The most that one buy gives.
    pub most: u16,
    /// Which lists of the main page it stands in, a bit for each.
    pub tags: u32,
}

impl Offer {
    fn new(tables: &Tables, place: Place, good: &ShopGood) -> Option<Self> {
        let package = tables.mall.package(&good.package)?;
        let id = tables.item_index.id(&good.item_codename)?;
        let ref_id = u32::try_from(id).ok()?;
        let class = tables.item_data.item_class(ref_id);
        let one_by_one = good.per_piece(class);
        let stack = tables.item_data.get(&id)?.max_stack().unwrap_or(1);
        let text = |key| tables.text_names.name(key).unwrap_or(key);
        Some(Self {
            place,
            package: good.package.clone(),
            package_id: package.id,
            ref_id,
            name: text(&package.name_key).to_owned(),
            about: plain_text(text(&package.about_key)),
            icon: format!("media://icon64/{}", package.icon()),
            price: good.price,
            pieces: good.stacks(class, 1).1,
            one_by_one,
            most: match one_by_one {
                true => ShopGood::MOST_PIECES,
                false => u16::try_from(stack).unwrap_or(u16::MAX),
            },
            tags: package.tags,
        })
    }

    /// The buy of `quantity` packages.
    pub fn buy(&self, tables: &Tables, quantity: u16) -> MallBuyRequest {
        let Place { shop, tab, slot } = self.place;
        MallBuyRequest {
            group: tables.mall.group,
            shop,
            tab,
            slot,
            package: self.package.clone(),
            quantity,
            points: 0,
            package_id: self.package_id,
        }
    }
}

/// The good that the mall sells at `place`.
pub fn good_at(tables: &Tables, group: u16, place: Place) -> Option<&ShopGood> {
    let shop = tables.mall.shop(group, place.shop)?;
    let tab = tables.shops.shop_for_store(shop)?.tab(place.tab)?;
    tab.goods.iter().find(|good| good.slot == place.slot)
}

/// All that the mall sells at `now`, by the server's clock, in the order of its shops, tabs and
/// slots.
pub fn offers(tables: &Tables, now: u64) -> Vec<Offer> {
    let mut offers = Vec::new();
    for (shop, code) in (0_u8..).zip(&tables.mall.shops) {
        for (tab, goods) in (0_u8..).zip(tabs(tables, code)) {
            let goods = goods.goods.iter();
            let sold = goods.filter(|good| tables.mall.sells(&good.package, now));
            offers.extend(sold.filter_map(|good| {
                let slot = good.slot;
                Offer::new(tables, Place { shop, tab, slot }, good)
            }));
        }
    }
    offers
}

fn tabs<'a>(tables: &'a Tables, shop: &str) -> impl Iterator<Item = &'a ShopTab> {
    let pages = tables.shops.shop_for_store(shop).into_iter();
    pages.flat_map(|shop| shop.pages.iter().flat_map(|page| &page.tabs))
}

/// A main tab, and what stands below it when it is unfolded.
#[derive(Debug, PartialEq)]
pub struct MainTab {
    pub text_key: String,
    pub icon: String,
    /// The page that opens with the tab. Only what is reserved has one, and no lists.
    pub page: Option<Page>,
    /// Their text keys and their pages.
    pub lists: Vec<(String, Page)>,
}

/// The tabs on the left. One of a shop that sells nothing is not there, nor a list
/// without goods [F OpenVSRO, e404152d5].
pub fn main_tabs(tables: &Tables, offers: &[Offer]) -> Vec<MainTab> {
    let menu = tables.mall_menu.tabs().into_iter();
    let tabs = menu.filter_map(|row| {
        let lists: Vec<_> = match row.text_key.as_str() {
            RESERVED => Vec::new(),
            HOT_STORE => {
                let lists = tables.mall_menu.lists();
                let filled = lists.filter(|list| offers.iter().any(|o| o.tags & list.bit != 0));
                let named = filled.map(|list| (list.text_key.clone(), Page::List(list.bit)));
                named.collect()
            }
            _ => {
                let mut shops = (0_u8..).zip(&tables.mall.shops);
                let (shop, code) = shops.find(|(_, code)| **code == row.code)?;
                let tabs = (0_u8..).zip(tabs(tables, code));
                let is_filled = |tab| {
                    let mut places = offers.iter().map(|offer| offer.place);
                    places.any(|place| (place.shop, place.tab) == (shop, tab))
                };
                let filled = tabs.filter(|(tab, _)| is_filled(*tab));
                let named = filled.map(|(tab, goods)| {
                    let page = Page::Shop { shop, tab };
                    (goods.name_key.clone(), page)
                });
                named.collect()
            }
        };
        let page = (row.text_key == RESERVED).then_some(Page::Reserved);
        let tab = MainTab {
            text_key: row.text_key.clone(),
            icon: format!("media://{}", row.icon),
            page,
            lists,
        };
        (tab.page.is_some() || !tab.lists.is_empty()).then_some(tab)
    });
    tabs.collect()
}

/// What the player reserved and the mall still sells.
pub fn reserved<'a>(state: &ItemMallState, offers: &'a [Offer]) -> Vec<&'a Offer> {
    let find = |place: &Place| offers.iter().find(|offer| offer.place == *place);
    state.reserved.iter().filter_map(find).collect()
}

/// The goods on a page, in lists with the text keys of their headings.
pub fn on_page<'a>(
    state: &ItemMallState,
    tables: &'a Tables,
    offers: &'a [Offer],
) -> Vec<(Option<&'a str>, Vec<&'a Offer>)> {
    let with = |bit: u32| offers.iter().filter(move |offer| offer.tags & bit != 0);
    match &state.page {
        Page::Main => {
            // What stands in several lists is shown in the first of them.
            let mut before = 0;
            let lists = tables.mall_menu.lists().map(|list| {
                let new = with(list.bit).filter(|offer| offer.tags & before == 0);
                let new = new.collect::<Vec<_>>();
                before |= list.bit;
                (Some(list.text_key.as_str()), new)
            });
            lists.filter(|(_, goods)| !goods.is_empty()).collect()
        }
        Page::Shop { shop, tab } => {
            let here = |offer: &&Offer| (offer.place.shop, offer.place.tab) == (*shop, *tab);
            vec![(None, offers.iter().filter(here).collect())]
        }
        Page::List(bit) => vec![(None, with(*bit).collect())],
        Page::Reserved => vec![(None, reserved(state, offers))],
        Page::Found(name) => {
            let name = name.to_lowercase();
            let named = |offer: &&Offer| offer.name.to_lowercase().contains(&name);
            vec![(None, offers.iter().filter(named).collect())]
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::mall::MallTable;
    use crate::assets::textdata::mallmenu::MallMenuTable;
    use crate::assets::textdata::names::TextdataNames;
    use crate::assets::textdata::shops::ShopTable;
    use crate::plugins::textdata::{
        ClientItemData, ClientItemIndex, ClientMallMenu, ClientShops, ClientTextNames,
    };

    /// Chats in packages of eleven, a scroll that stacks and that the mall
    /// recommends, and a pine that it sold in one winter alone. The first shop
    /// sells nothing, and the menu has a row for a shop that is not there.
    pub(crate) fn mall() -> Tables {
        let group = "1\t15\t1051\tGROUP_MALL\txxx";
        let shops = "1\t15\tGROUP_MALL\tMALL_ARCHEMY\n1\t15\tGROUP_MALL\tMALL_CONSUME";
        let goods = ["CHAT", "SCROLL", "PINE"];
        let rows = |row: fn(usize, &str) -> String| {
            let rows = goods.iter().enumerate().map(|(at, code)| row(at, code));
            rows.collect::<Vec<_>>().join("\n")
        };
        let table = ShopTable::assemble(
            group,
            shops,
            "1\t15\tMALL_CONSUME\tPAGE",
            "1\t15\t1\tTAB\tPAGE\tSN_COMMUNITY\n1\t15\t2\tEMPTY\tPAGE\tSN_EMPTY",
            &rows(|at, code| format!("1\t15\tTAB\tP_{code}\t{at}")),
            &rows(|at, code| format!("1\t15\tP_{code}\t{code}\t0\t0\t{}", [11, 0, 1][at])),
            &rows(|at, code| format!("1\t15\tP_{code}\t2\t0\t{}", [20, 3, 2][at])),
        );
        let packages = rows(|at, code| {
            let tags = [0, 8, 32][at];
            format!("1\t15\t{at}\tP_{code}\t{tags}\tALL\tSN_{code}\tSN_{code}_TT\titem\\{code}.ddj")
        });
        let winter = "1\t15\tGROUP_MALL\tP_PINE\t2010-12-26 10:00:00\t2011-01-30 10:00:00\t0";
        let menu = "#section\tITEMMALL_MENU_LIST\n\
            1\t1\tMALL_CONSUME\tCONSUME\tt.ddj\ti.ddj\t0\t1\t1\t1\n\
            1\t2\tMALL_ARCHEMY\tARCHEMY\tt.ddj\ti.ddj\t0\t1\t1\t1\n\
            1\t3\tMALL_PACKAGE\tPACKAGE\tt.ddj\ti.ddj\t0\t1\t1\t1\n\
            1\t4\txxx\tUIIT_STT_SILKMALL_HOT_STORE\tt.ddj\ti.ddj\t0\t1\t1\t1\n\
            1\t5\txxx\tUIIT_STT_SILKMALL_SHOPPING_BASKET_LIST\tt.ddj\ti.ddj\t0\t1\t1\t0\n\
            #section\tITEMMALL_HOTITEM_LIST\n\
            1\tnew\t2\t1\tNEW\n\
            1\tgood\t4\t8\tGOOD\n";
        let items = (1..).zip(goods).map(|(id, code)| {
            let mut row = vec![String::from("0"); 161];
            for (column, value) in [(1, id), (9, 3), (10, 3), (57, 50)] {
                row[column] = value.to_string();
            }
            row[2] = code.to_string();
            row.join("\t")
        });
        let items = items.collect::<Vec<_>>().join("\n");
        let names = [
            ("SN_CHAT", "Global chatting"),
            ("SN_SCROLL", "Return Scroll"),
        ];
        let names = names.map(|(key, name)| (key.to_string(), name.to_string()));
        Tables {
            mall: MallTable::parse([group, shops, &packages, winter]).unwrap(),
            mall_menu: ClientMallMenu::from_table(MallMenuTable::parse(menu).unwrap()),
            shops: ClientShops::from_table(table.unwrap()),
            item_data: ClientItemData::from_data(ItemData::parse_shard(&items).unwrap()),
            item_index: ClientItemIndex::from_pairs(
                goods
                    .iter()
                    .zip(1..)
                    .map(|(code, id)| (code.to_string(), id)),
            ),
            text_names: ClientTextNames::from_table(TextdataNames(names.into())),
            ..default()
        }
    }

    /// 2011-03-13, after the winter of the pine.
    const SPRING: u64 = 1_300_000_000;

    fn names(state: &ItemMallState, tables: &Tables) -> Vec<(Option<String>, Vec<String>)> {
        let offers = offers(tables, SPRING);
        let lists = on_page(state, tables, &offers).into_iter();
        let named = lists.map(|(heading, goods)| {
            let goods = goods.iter().map(|offer| offer.name.clone());
            (heading.map(str::to_owned), goods.collect())
        });
        named.collect()
    }

    #[test]
    fn the_mall_sells_what_its_tables_say() {
        let tables = mall();
        let offers = offers(&tables, SPRING);
        let [chat, scroll] = &offers[..] else {
            panic!("the pine is out of season: {offers:?}");
        };
        assert_eq!((chat.pieces, chat.most, chat.one_by_one), (11, 5, true));
        assert_eq!(
            (scroll.pieces, scroll.most, scroll.one_by_one),
            (1, 50, false)
        );
        let buy = chat.buy(&tables, 2);
        assert_eq!((buy.group, buy.shop, buy.tab, buy.slot), (1051, 1, 0, 0));
        assert_eq!((buy.package.as_str(), buy.quantity), ("P_CHAT", 2));
        assert_eq!(
            good_at(&tables, 1051, chat.place).unwrap().package,
            "P_CHAT"
        );
    }

    #[test]
    fn a_tab_is_there_for_what_is_sold() {
        let tables = mall();
        let tabs = main_tabs(&tables, &offers(&tables, SPRING));
        let shown = tabs.into_iter().map(|tab| (tab.text_key, tab.lists));
        let community = ("SN_COMMUNITY".to_owned(), Page::Shop { shop: 1, tab: 0 });
        let recommended = ("GOOD".to_owned(), Page::List(8));
        let expected = [
            ("CONSUME".to_owned(), vec![community]),
            (HOT_STORE.to_owned(), vec![recommended]),
            (RESERVED.to_owned(), vec![]),
        ];
        assert_eq!(shown.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn each_page_has_its_goods() {
        let tables = mall();
        let mut state = ItemMallState::default();
        let (chat, scroll) = ("Global chatting".to_owned(), "Return Scroll".to_owned());
        let one = |goods: Vec<String>| vec![(None, goods)];
        let main = vec![(Some("GOOD".to_owned()), vec![scroll.clone()])];
        assert_eq!(names(&state, &tables), main);
        state.page = Page::Shop { shop: 1, tab: 0 };
        assert_eq!(
            names(&state, &tables),
            one(vec![chat.clone(), scroll.clone()])
        );
        state.page = Page::Found("GLOBAL".to_owned());
        assert_eq!(names(&state, &tables), one(vec![chat.clone()]));
        state.page = Page::Reserved;
        assert_eq!(names(&state, &tables), one(vec![]));
        state.reserved = vec![Place {
            shop: 1,
            tab: 0,
            slot: 0,
        }];
        assert_eq!(names(&state, &tables), one(vec![chat]));
    }
}
