//! NPC shop inventories, denormalized from the vSRO ref-shop chain.
//!
//! Idea: the archive describes shops relationally across seven files —
//!   refshopgroup (group → NPC codename)
//!   → refmappingshopgroup (group → store)
//!   → refmappingshopwithtab (store → tab group)
//!   → refshoptab (tab group → tabs, with SN_/UIIT_ name keys)
//!   → refshopgoods (tab → slot → package codename)
//!   → refscrapofpackageitem (package → item codename + opt level)
//!   → refpricepolicyofitem (package → its prices, one per currency)
//! — resolved once at load into `ShopTable`: NPC codename → tabs → slotted
//! goods. Join keys verified against the v1.188 data (e.g. NPC_CH_SMITH →
//! GROUP_STORE_CH_SMITH → STORE_CH_SMITH → STORE_CH_SMITH_GROUP1 →
//! STORE_CH_SMITH_TAB1 → PACKAGE_ITEM_CH_BLADE_01_A → ITEM_CH_BLADE_01_A /
//! 890 gold). The legacy shopdata/shoptabdata/shopitemdata files describe the
//! same shops in the old id-keyed form and are not used. Docs:
//! `docs/formats/shops.md`.
//!
//! **Two indexes, because the first join excludes a shop that exists.** The
//! chain starts at an NPC codename, and 7 of the 92 `refshopgroup` rows carry
//! `xxx` there, so those shops resolve to no NPC and used to end at that
//! condition rather than at a missing row. [`ShopTable::by_store`] keys them by
//! store codename instead: the item mall's five storefronts — and one that is
//! **not** a mall: `GROUP_STORE_SD_ACCESSORY` → `STORE_SD_ACCESSORY`, three
//! tabs and 31 goods (its tab codenames even read `STORE_SE_*`). A reader of
//! that index must expect an ordinary store in it, not only mall pages;
//! whether the original reaches it through an NPC after all is unknown.

use std::collections::HashMap;

use packets::agent::character_data::ItemClass;

use crate::{LoadError, Row, Table};

/// The packages of what it takes to take equipment and alchemy material apart. The alchemy
/// window's own hints say that the grocery shop sells both, but no shop in the game data has
/// either. So each alchemy tab, and those are in the grocery shops, sells them: that is ours.
const RONDOS: [&str; 2] = [
    "PACKAGE_ITEM_ETC_ARCHEMY_RONDO_02",
    "PACKAGE_ITEM_ETC_ARCHEMY_RONDO_01",
];

const ALCHEMY_TAB: &str = "SN_TAB_ALCHEMY";

#[derive(Debug, Clone, Default)]
pub struct ShopTable {
    pub by_npc: HashMap<String, ShopLayout>,
    /// Shops whose `refshopgroup` row names **no** NPC (`xxx`), keyed by their
    /// store codename instead — the item mall's five storefronts and one
    /// NPC-less store group. Measured in the v1.188 archive: 7 of the 92
    /// `refshopgroup` rows carry `xxx` (`GROUP_MALL` plus the five dead
    /// `GROUP_MALL_<KIND>` rows that `refmappingshopgroup` never mentions, and
    /// `GROUP_STORE_SD_ACCESSORY`). `GROUP_MALL` alone maps to the five
    /// `MALL_*` stores, and the store codename is the key
    /// `mallitemmenulistdata.txt` uses for the mall's own menu entries, so the
    /// window's tab strip and this catalog join on it.
    pub by_store: HashMap<String, ShopLayout>,
}

#[derive(Debug, Clone, Default)]
pub struct ShopLayout {
    /// One page per ref tab group — e.g. the Jangan armor shop's male and
    /// female pages, each with its own (≤4) tab strip. The vanilla page
    /// spinner flips through these.
    pub pages: Vec<ShopPage>,
}

impl ShopLayout {
    /// The wire tab index of a tab: its position in the store-wide flattened
    /// group→tab order (what the 0x7034 buy request's `tab` field means).
    pub fn wire_tab_index(&self, page: usize, tab: usize) -> u8 {
        let earlier: usize = self.pages[..page.min(self.pages.len())]
            .iter()
            .map(|group| group.tabs.len())
            .sum();
        (earlier + tab).min(u8::MAX as usize) as u8
    }

    /// The tab with this wire index ([`Self::wire_tab_index`]).
    pub fn tab(&self, wire_index: u8) -> Option<&ShopTab> {
        let mut tabs = self.pages.iter().flat_map(|page| &page.tabs);
        tabs.nth(usize::from(wire_index))
    }
}

#[derive(Debug, Clone, Default)]
pub struct ShopPage {
    pub tabs: Vec<ShopTab>,
}

#[derive(Debug, Clone, Default)]
pub struct ShopTab {
    /// Tab label string id — `SN_*` (textdataname) or `UIIT_*` (textuisystem).
    pub name_key: String,
    /// Sorted by slot.
    pub goods: Vec<ShopGood>,
}

/// `refpricepolicyofitem` column 3: which currency the row's price is in.
///
/// The file never spells the currencies out — these readings come from the
/// tabs and NPCs each flag reaches (see `docs/formats/shops.md`). The others
/// stay [`ShopCurrency::Other`] and render as a bare amount: naming the wrong
/// currency is worse than naming none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShopCurrency {
    /// Flag 1 — every normal `STORE_*` tab across 66 real NPCs.
    #[default]
    Gold,
    /// Flag 2 — only ever on `MALL_*` tabs, which have no NPC.
    Silk,
    /// Flag 8 — only on `STORE_*_GUILD_TAB*` at `NPC_*_GUILD`.
    GuildPoints,
    /// Flag 32 — only on `STORE_{CH,KT,WC}_HONOR_TAB1/2` at the warehouses.
    HonorPoints,
    /// Flag 1024 — only on `STORE_BATTLE_ARENA_CH_TAB2` at
    /// `NPC_BATTLE_ARENA_EXCHANGER`.
    ArenaCoins,
    /// Flags 64, 128, 256 and 512 count `ITEM_ETC_SD_TOKEN_01` to `_04` in the
    /// buyer's bag [F OpenVSRO, e404152d5].
    CopperCoins,
    IronCoins,
    SilverCoins,
    GoldCoins,
    Other(u32),
}

impl ShopCurrency {
    fn from_flag(flag: u32) -> Self {
        match flag {
            1 => Self::Gold,
            2 => Self::Silk,
            8 => Self::GuildPoints,
            32 => Self::HonorPoints,
            64 => Self::CopperCoins,
            128 => Self::IronCoins,
            256 => Self::SilverCoins,
            512 => Self::GoldCoins,
            1024 => Self::ArenaCoins,
            other => Self::Other(other),
        }
    }

    /// The unit shown next to a price, or `None` for [`Self::Other`] — callers
    /// then render the bare number.
    pub fn label(&self) -> Option<&'static str> {
        match self {
            Self::Gold => Some("Gold"),
            Self::Silk => Some("Silk"),
            Self::GuildPoints => Some("Guild Points"),
            Self::HonorPoints => Some("Honor Points"),
            Self::ArenaCoins => Some("Arena Coins"),
            Self::CopperCoins => Some("Copper Coins"),
            Self::IronCoins => Some("Iron Coins"),
            Self::SilverCoins => Some("Silver Coins"),
            Self::GoldCoins => Some("Gold Coins"),
            Self::Other(_) => None,
        }
    }

    /// The code name of the item a price of tokens is paid with, `None` for what is no item.
    /// Only a buy of its own (op 43 of 0x7034) pays with tokens [F OpenVSRO, e404152d5].
    pub fn token(&self) -> Option<&'static str> {
        match self {
            Self::CopperCoins => Some("ITEM_ETC_SD_TOKEN_01"),
            Self::IronCoins => Some("ITEM_ETC_SD_TOKEN_02"),
            Self::SilverCoins => Some("ITEM_ETC_SD_TOKEN_03"),
            Self::GoldCoins => Some("ITEM_ETC_SD_TOKEN_04"),
            Self::ArenaCoins => Some("ITEM_ETC_ARENA_COIN"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ShopGood {
    /// 0-based slot within the tab (6-wide grid rows).
    pub slot: u8,
    /// Codename of the package that is sold (`PACKAGE_ITEM_*`).
    pub package: String,
    /// itemdata codename of the sold item (`ITEM_*`).
    pub item_codename: String,
    /// Enhancement level the store sells the item at (usually 0).
    pub opt_level: u8,
    /// Buy price (0 when no price policy row exists), in [`Self::currency`].
    pub price: u64,
    /// What [`Self::price`] is denominated in. Not always gold: 140 packages
    /// have no gold row at all.
    pub currency: ShopCurrency,
    /// What the good costs besides [`Self::price`], in its other currencies.
    /// A buyer pays all of it: the package's row in `refpackageitem.txt` says
    /// `EXPAND_TERM_ALL`, as all 933 do [V PK2], [F OpenVSRO, e404152d5].
    pub besides: Vec<(ShopCurrency, u64)>,
    /// The package row's Data (`refscrapofpackageitem` column 6). The original
    /// client reads a buy of a stack whose Data is 0 as one inventory slot and
    /// one rent block, of anything else as one of each per piece
    /// [V original handler]. Of a stack it is what one piece holds: 11 global
    /// chats, or 15,000 potions.
    pub data: u32,
}

impl ShopGood {
    /// The most that one buy gives of a good that lands piece by piece
    /// ([`Self::per_piece`]) [F OpenVSRO, e404152d5].
    pub const MOST_PIECES: u16 = 5;

    /// Whether a buy lands piece by piece, one slot each. That is anything but a
    /// stack whose [`Self::data`] is 0. `class` is that of the good's item.
    pub fn per_piece(&self, class: ItemClass) -> bool {
        !matches!(class, ItemClass::Expendable { .. }) || self.data != 0
    }

    /// How many slots a buy of `quantity` fills, and how many of the item lie in
    /// each of them [F OpenVSRO, e404152d5]. `class` is that of the good's item.
    pub fn stacks(&self, class: ItemClass, quantity: u16) -> (u16, u16) {
        match (self.per_piece(class), class) {
            (false, _) => (1, quantity),
            (true, ItemClass::Expendable { .. }) => {
                (quantity, u16::try_from(self.data).unwrap_or(u16::MAX))
            }
            (true, _) => (quantity, 1),
        }
    }

    /// All that a buyer pays for one, [`Self::price`] first.
    pub fn prices(&self) -> Vec<(ShopCurrency, u64)> {
        let mut prices = vec![(self.currency, self.price)];
        prices.extend(&self.besides);
        prices
    }
}

/// `refshopgroup.txt`: a shop group and the NPC it stands behind (`xxx`
/// for none).
#[derive(Debug, Clone, Row)]
#[row(files = ["refshopgroup.txt"], columns = 13, service)]
pub struct ShopGroupRow {
    #[row(skip = 1)]
    pub(crate) id: u16,
    pub(crate) group: String,
    npc: String,
}

/// `refmappingshopgroup.txt`: a shop group's stores.
#[derive(Debug, Clone, Row)]
#[row(files = ["refmappingshopgroup.txt"], columns = 5, service)]
pub struct ShopGroupStoreRow {
    #[row(skip = 1)]
    pub(crate) group: String,
    pub(crate) store: String,
}

/// `refmappingshopwithtab.txt`: a store's tab groups (its pages).
#[derive(Debug, Clone, Row)]
#[row(files = ["refmappingshopwithtab.txt"], columns = 5, service)]
pub struct StoreTabGroupRow {
    #[row(skip = 1)]
    store: String,
    tab_group: String,
}

/// `refshoptab.txt`: a tab of a tab group, ordered by its id.
#[derive(Debug, Clone, Row)]
#[row(files = ["refshoptab.txt"], columns = 7, service)]
pub struct ShopTabRow {
    #[row(skip = 1)]
    id: u32,
    tab: String,
    tab_group: String,
    name_key: String,
}

/// `refshopgoods.txt`: a package in a tab's slot.
#[derive(Debug, Clone, Row)]
#[row(files = ["refshopgoods.txt"], columns = 14, service)]
pub struct ShopGoodsRow {
    #[row(skip = 1)]
    tab: String,
    package: String,
    slot: u8,
}

/// `refscrapofpackageitem.txt`: the item a package sells.
#[derive(Debug, Clone, Row)]
#[row(files = ["refscrapofpackageitem.txt"], columns = 30, service)]
pub struct PackageItemRow {
    #[row(skip = 1)]
    package: String,
    item: String,
    opt_level: u8,
    #[row(skip = 1)]
    data: u32,
}

/// `refpricepolicyofitem.txt`: a package's price in one currency.
#[derive(Debug, Clone, Row)]
#[row(files = ["refpricepolicyofitem.txt"], columns = 15, service)]
pub struct PackagePriceRow {
    #[row(skip = 1)]
    package: String,
    currency: u32,
    #[row(skip = 1)]
    price: u64,
}

impl ShopTable {
    pub fn get(&self, npc_codename: &str) -> Option<&ShopLayout> {
        self.by_npc.get(npc_codename)
    }

    /// A shop that has no NPC to stand behind, by its store codename (e.g.
    /// `MALL_CONSUME`). See [`Self::by_store`].
    pub fn store(&self, store_codename: &str) -> Option<&ShopLayout> {
        self.by_store.get(store_codename)
    }

    /// Assemble the denormalized table from the seven decoded file contents.
    pub fn assemble(
        shopgroup: &str,
        mapping_group: &str,
        mapping_tab: &str,
        shoptab: &str,
        goods: &str,
        scrap: &str,
        prices: &str,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(
            Table::parse(shopgroup)?,
            Table::parse(mapping_group)?,
            Table::parse(mapping_tab)?,
            Table::parse(shoptab)?,
            Table::parse(goods)?,
            Table::parse(scrap)?,
            Table::parse(prices)?,
        ))
    }

    fn new(
        shopgroup: Table<ShopGroupRow>,
        mapping_group: Table<ShopGroupStoreRow>,
        mapping_tab: Table<StoreTabGroupRow>,
        shoptab: Table<ShopTabRow>,
        goods: Table<ShopGoodsRow>,
        scrap: Table<PackageItemRow>,
        prices: Table<PackagePriceRow>,
    ) -> Self {
        // group codename -> npc codename
        let mut npc_of_group: HashMap<String, String> = HashMap::new();
        // the same file's NPC-less groups, in row order: their stores are
        // keyed by store codename instead (see `ShopTable::by_store`)
        let mut npcless_groups: Vec<String> = Vec::new();
        for row in shopgroup.into_rows() {
            if !row.npc.is_empty() && row.npc != "xxx" {
                npc_of_group.insert(row.group, row.npc);
            } else {
                npcless_groups.push(row.group);
            }
        }
        let mut stores_of_group: HashMap<String, Vec<String>> = HashMap::new();
        for row in mapping_group.into_rows() {
            stores_of_group
                .entry(row.group)
                .or_default()
                .push(row.store);
        }
        let mut tabgroups_of_store: HashMap<String, Vec<String>> = HashMap::new();
        for row in mapping_tab.into_rows() {
            tabgroups_of_store
                .entry(row.store)
                .or_default()
                .push(row.tab_group);
        }
        // tab group -> tabs ordered by id
        let mut tabs_of_group: HashMap<String, Vec<(u32, String, String)>> = HashMap::new();
        for row in shoptab.into_rows() {
            let tab = (row.id, row.tab, row.name_key);
            tabs_of_group.entry(row.tab_group).or_default().push(tab);
        }
        for tabs in tabs_of_group.values_mut() {
            tabs.sort_by_key(|(id, _, _)| *id);
        }
        let mut goods_of_tab: HashMap<String, Vec<(u8, String)>> = HashMap::new();
        for row in goods.into_rows() {
            goods_of_tab
                .entry(row.tab)
                .or_default()
                .push((row.slot, row.package));
        }
        for rondo in RONDOS {
            let mut sold = goods_of_tab.values().flatten();
            if sold.any(|(_, package)| package == rondo) {
                continue;
            }
            let tabs = tabs_of_group.values().flatten();
            for (_, tab, _) in tabs.filter(|(_, _, name_key)| name_key == ALCHEMY_TAB) {
                let goods = goods_of_tab.entry(tab.clone()).or_default();
                let free = goods.iter().map(|(slot, _)| slot + 1).max().unwrap_or(0);
                goods.push((free, rondo.to_owned()));
            }
        }
        let mut item_of_package: HashMap<String, (String, u8, u32)> = HashMap::new();
        for row in scrap.into_rows() {
            item_of_package.insert(row.package, (row.item, row.opt_level, row.data));
        }
        // A package has one row per currency it costs, 237 of 933 more than
        // one. Gold goes first, wherever its row stands; 140 packages have none.
        let mut prices_of_package: HashMap<String, Vec<(ShopCurrency, u64)>> = HashMap::new();
        for row in prices.into_rows() {
            let currency = ShopCurrency::from_flag(row.currency);
            let prices = prices_of_package.entry(row.package).or_default();
            let at = match currency {
                ShopCurrency::Gold => 0,
                _ => prices.len(),
            };
            prices.insert(at, (currency, row.price));
        }

        // group id order for determinism, and MERGE multi-group NPCs: one NPC
        // is mapped by two shop groups (NPC_WC_WAREHOUSE_W's two honor shops)
        // — a plain insert would keep an arbitrary one per run (HashMap
        // iteration order). NPC_TD_THIEF_SELL has a single group and was
        // previously conflated with NPC_TD_THIEF_BUY.
        // One store's pages, from the five maps above. Shared by both indexes:
        // the mall walks the same chain as an NPC store and differs only in
        // what it is keyed by.
        let layout_of_store = |store: &str| -> ShopLayout {
            let mut layout = ShopLayout::default();
            for tabgroup in tabgroups_of_store.get(store).into_iter().flatten() {
                let mut page = ShopPage::default();
                for (_, tab_codename, name_key) in tabs_of_group.get(tabgroup).into_iter().flatten()
                {
                    let mut tab = ShopTab {
                        name_key: name_key.clone(),
                        goods: Vec::new(),
                    };
                    for (slot, package) in goods_of_tab.get(tab_codename).into_iter().flatten() {
                        let Some((item_codename, opt_level, data)) = item_of_package.get(package)
                        else {
                            continue;
                        };
                        let mut prices = prices_of_package
                            .get(package)
                            .into_iter()
                            .flatten()
                            .copied();
                        let (currency, price) = prices.next().unwrap_or_default();
                        tab.goods.push(ShopGood {
                            slot: *slot,
                            package: package.clone(),
                            item_codename: item_codename.clone(),
                            opt_level: *opt_level,
                            price,
                            currency,
                            besides: prices.collect(),
                            data: *data,
                        });
                    }
                    tab.goods.sort_by_key(|good| good.slot);
                    page.tabs.push(tab);
                }
                if !page.tabs.is_empty() {
                    layout.pages.push(page);
                }
            }
            layout
        };

        let mut groups: Vec<(&String, &String)> = npc_of_group.iter().collect();
        groups.sort_by(|a, b| a.0.cmp(b.0));
        let mut by_npc: HashMap<String, ShopLayout> = HashMap::new();
        for (group, npc) in groups {
            let mut layout = ShopLayout::default();
            for store in stores_of_group.get(group).into_iter().flatten() {
                layout.pages.append(&mut layout_of_store(store).pages);
            }
            if !layout.pages.is_empty() {
                by_npc
                    .entry(npc.clone())
                    .or_default()
                    .pages
                    .append(&mut layout.pages);
            }
        }

        let mut by_store: HashMap<String, ShopLayout> = HashMap::new();
        for group in &npcless_groups {
            for store in stores_of_group.get(group).into_iter().flatten() {
                let layout = layout_of_store(store);
                if !layout.pages.is_empty() {
                    by_store.insert(store.clone(), layout);
                }
            }
        }
        ShopTable { by_npc, by_store }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn assembles_the_smith_chain() {
        let shopgroup = "1\t15\t978\tGROUP_STORE_CH_SMITH\tNPC_CH_SMITH\t-1\txxx\n\
                         1\t15\t977\tGROUP_MALL\txxx\t-1\txxx\n";
        let mapping_group = "1\t15\tGROUP_STORE_CH_SMITH\tSTORE_CH_SMITH\n";
        let mapping_tab = "1\t15\tSTORE_CH_SMITH\tSTORE_CH_SMITH_GROUP1\n";
        let shoptab = "1\t15\t2403\tSTORE_CH_SMITH_TAB2\tSTORE_CH_SMITH_GROUP1\tSN_TAB_SHIELD\n\
                       1\t15\t2402\tSTORE_CH_SMITH_TAB1\tSTORE_CH_SMITH_GROUP1\tSN_TAB_WEAPON\n";
        let goods = "1\t15\tSTORE_CH_SMITH_TAB1\tPACKAGE_ITEM_CH_BLADE_01_A\t3\n\
                     1\t15\tSTORE_CH_SMITH_TAB1\tPACKAGE_ITEM_CH_SWORD_01_A\t0\n";
        let scrap = "1\t15\tPACKAGE_ITEM_CH_SWORD_01_A\tITEM_CH_SWORD_01_A\t0\t0\t62\n\
                     1\t15\tPACKAGE_ITEM_CH_BLADE_01_A\tITEM_CH_BLADE_01_A\t0\t0\t69\n";
        let prices = "1\t15\tPACKAGE_ITEM_CH_SWORD_01_A\t1\t0\t150\n\
                      1\t15\tPACKAGE_ITEM_CH_BLADE_01_A\t1\t0\t890\n";

        let table = ShopTable::assemble(
            shopgroup,
            mapping_group,
            mapping_tab,
            shoptab,
            goods,
            scrap,
            prices,
        )
        .unwrap();
        let smith = table.get("NPC_CH_SMITH").unwrap();
        assert_eq!(smith.pages.len(), 1);
        let tabs = &smith.pages[0].tabs;
        assert_eq!(tabs.len(), 2);
        // tabs ordered by their refshoptab row id
        assert_eq!(tabs[0].name_key, "SN_TAB_WEAPON");
        // goods ordered by slot
        let goods = &tabs[0].goods;
        assert_eq!(goods[0].slot, 0);
        assert_eq!(goods[0].item_codename, "ITEM_CH_SWORD_01_A");
        assert_eq!(goods[0].price, 150);
        assert_eq!(goods[1].slot, 3);
        assert_eq!(goods[1].item_codename, "ITEM_CH_BLADE_01_A");
        assert_eq!(goods[1].price, 890);
        // groups without an NPC produce no *NPC* shop — the `GROUP_MALL` row
        // above maps to no store here, so neither index gains anything from it
        assert_eq!(table.by_npc.len(), 1);
        assert!(table.by_store.is_empty());
    }

    /// The item mall's catalog, with literal rows of the player's own files:
    /// `GROUP_MALL` carries `xxx` where an NPC codename would be, which is why
    /// it is keyed by its store codename. Rows taken from
    /// `refshopgroup.txt` (id 1051), `refmappingshopgroup.txt`,
    /// `refmappingshopwithtab.txt`, `refshoptab.txt` (ids 2397/2399),
    /// `refshopgoods.txt`, `refscrapofpackageitem.txt` and
    /// `refpricepolicyofitem.txt` — the astral stone's price really is 2 silk
    /// (currency flag 2, which all 101 mall goods carry).
    #[test]
    fn the_mall_has_no_npc_and_is_keyed_by_its_store() {
        let shopgroup = "1\t15\t1051\tGROUP_MALL\txxx\t-1\txxx\n";
        let mapping_group = "1\t15\tGROUP_MALL\tMALL_CONSUME\n\
                             1\t15\tGROUP_MALL\tMALL_ARCHEMY\n";
        let mapping_tab = "1\t15\tMALL_ARCHEMY\tMALL_ARCHEMY_GROUP1\n\
                           1\t15\tMALL_CONSUME\tMALL_CONSUME_GROUP1\n";
        let shoptab = "1\t15\t2399\tMALL_CONSUME_POTION\tMALL_CONSUME_GROUP1\tUIIT_STT_SILKMALL_POTION\n\
                       1\t15\t2397\tMALL_CONSUME_SPECIAL\tMALL_CONSUME_GROUP1\tUIIT_STT_SILKMALL_SPECIAL\n\
                       1\t15\t2430\tMALL_ARCHEMY_ASTRAL\tMALL_ARCHEMY_GROUP1\tUIIT_STT_SILKMALL_ARCHEMY_ASTRAL\n";
        let goods =
            "1\t15\tMALL_ARCHEMY_ASTRAL\tPACKAGE_ITEM_ETC_ARCHEMY_MAGICSTONE_ASTRAL_01\t0\n";
        let scrap = "1\t15\tPACKAGE_ITEM_ETC_ARCHEMY_MAGICSTONE_ASTRAL_01\tITEM_ETC_ARCHEMY_MAGICSTONE_ASTRAL\t0\t0\t1\n";
        let prices = "1\t15\tPACKAGE_ITEM_ETC_ARCHEMY_MAGICSTONE_ASTRAL_01\t2\t0\t2\n";

        let table = ShopTable::assemble(
            shopgroup,
            mapping_group,
            mapping_tab,
            shoptab,
            goods,
            scrap,
            prices,
        )
        .unwrap();
        // no NPC anywhere in this chain
        assert!(table.by_npc.is_empty());
        // A tab with no goods row still exists as a tab: `MALL_CONSUME` keeps
        // both of its, ordered by their `refshoptab` row id (2397 before
        // 2399). The real archive has such a tab too — `MALL_AVATAR` carries
        // one with no goods at all.
        let consume = table.store("MALL_CONSUME").expect("mall store");
        let consume_tabs = &consume.pages[0].tabs;
        assert_eq!(consume_tabs.len(), 2);
        assert_eq!(consume_tabs[0].name_key, "UIIT_STT_SILKMALL_SPECIAL");
        assert!(consume_tabs[0].goods.is_empty());

        let archemy = table.store("MALL_ARCHEMY").expect("mall store");
        assert_eq!(archemy.pages.len(), 1);
        let tabs = &archemy.pages[0].tabs;
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].name_key, "UIIT_STT_SILKMALL_ARCHEMY_ASTRAL");
        let good = &tabs[0].goods[0];
        assert_eq!(good.item_codename, "ITEM_ETC_ARCHEMY_MAGICSTONE_ASTRAL");
        assert_eq!(good.price, 2);
        assert_eq!(good.currency, ShopCurrency::Silk);
        assert_eq!(good.currency.label(), Some("Silk"));
    }

    #[test]
    fn keeps_tab_groups_as_pages() {
        // armor-shop shape: one store, two tab groups (male/female)
        let shopgroup = "1\t15\t979\tGROUP_STORE_CH_ARMOR\tNPC_CH_ARMOR\t-1\txxx\n";
        let mapping_group = "1\t15\tGROUP_STORE_CH_ARMOR\tSTORE_CH_ARMOR\n";
        let mapping_tab = "1\t15\tSTORE_CH_ARMOR\tSTORE_CH_ARMOR_GROUP1\n\
                           1\t15\tSTORE_CH_ARMOR\tSTORE_CH_ARMOR_GROUP2\n";
        let shoptab = "1\t15\t2405\tSTORE_CH_ARMOR_TAB1\tSTORE_CH_ARMOR_GROUP1\tSN_TAB_HEAVYARMOR\n\
                       1\t15\t2406\tSTORE_CH_ARMOR_TAB2\tSTORE_CH_ARMOR_GROUP1\tSN_TAB_LIGHTARMOR\n\
                       1\t15\t2408\tSTORE_CH_ARMOR_TAB4\tSTORE_CH_ARMOR_GROUP2\tSN_TAB_HEAVYARMOR\n";
        let goods = "1\t15\tSTORE_CH_ARMOR_TAB4\tPACKAGE_ITEM_CH_W_HEAVY_01_BA_A\t0\n";
        let scrap = "1\t15\tPACKAGE_ITEM_CH_W_HEAVY_01_BA_A\tITEM_CH_W_HEAVY_01_BA_A\t0\t0\t40\n";
        let prices = "1\t15\tPACKAGE_ITEM_CH_W_HEAVY_01_BA_A\t1\t0\t250\n";

        let table = ShopTable::assemble(
            shopgroup,
            mapping_group,
            mapping_tab,
            shoptab,
            goods,
            scrap,
            prices,
        )
        .unwrap();
        let armor = table.get("NPC_CH_ARMOR").unwrap();
        assert_eq!(armor.pages.len(), 2);
        assert_eq!(armor.pages[0].tabs.len(), 2);
        assert_eq!(armor.pages[1].tabs.len(), 1);
        assert_eq!(
            armor.pages[1].tabs[0].goods[0].item_codename,
            "ITEM_CH_W_HEAVY_01_BA_A"
        );
        // the wire tab index counts across all groups: page-2 tab 0 = tab 2
        assert_eq!(armor.wire_tab_index(1, 0), 2);
        assert_eq!(armor.wire_tab_index(0, 1), 1);
    }

    #[test]
    fn merges_multi_group_npcs_deterministically() {
        // real shape: NPC_WC_WAREHOUSE_W is mapped by GROUP_STORE_WC_HONOR
        // AND GROUP_STORE_WC_HONOR2 — both shops must survive, ordered by
        // group codename (a plain insert dropped one at random)
        let shopgroup = "1\t15\t990\tGROUP_STORE_WC_HONOR2\tNPC_WC_WAREHOUSE_W\t-1\txxx\n\
                         1\t15\t989\tGROUP_STORE_WC_HONOR\tNPC_WC_WAREHOUSE_W\t-1\txxx\n";
        let mapping_group = "1\t15\tGROUP_STORE_WC_HONOR\tSTORE_A\n\
                             1\t15\tGROUP_STORE_WC_HONOR2\tSTORE_B\n";
        let mapping_tab = "1\t15\tSTORE_A\tGROUP_A1\n\
                           1\t15\tSTORE_B\tGROUP_B1\n";
        let shoptab = "1\t15\t2500\tTAB_A\tGROUP_A1\tSN_TAB_HONOR\n\
                       1\t15\t2501\tTAB_B\tGROUP_B1\tSN_TAB_HONOR2\n";
        let goods = "1\t15\tTAB_A\tPACKAGE_A\t0\n\
                     1\t15\tTAB_B\tPACKAGE_B\t0\n";
        let scrap = "1\t15\tPACKAGE_A\tITEM_A\t0\t0\t1\n\
                     1\t15\tPACKAGE_B\tITEM_B\t0\t0\t1\n";
        let prices = "1\t15\tPACKAGE_A\t1\t0\t10\n\
                      1\t15\tPACKAGE_B\t1\t0\t20\n";

        let table = ShopTable::assemble(
            shopgroup,
            mapping_group,
            mapping_tab,
            shoptab,
            goods,
            scrap,
            prices,
        )
        .unwrap();
        let shop = table.get("NPC_WC_WAREHOUSE_W").unwrap();
        assert_eq!(shop.pages.len(), 2);
        // sorted by group codename: HONOR before HONOR2
        assert_eq!(shop.pages[0].tabs[0].goods[0].item_codename, "ITEM_A");
        assert_eq!(shop.pages[1].tabs[0].goods[0].item_codename, "ITEM_B");
    }

    /// Build a one-NPC, one-tab store around a single package's price rows.
    fn assemble_one_good(prices: &str) -> ShopGood {
        let table = ShopTable::assemble(
            "1\t15\t1\tGROUP_X\tNPC_X\t-1\txxx\n",
            "1\t15\tGROUP_X\tSTORE_X\n",
            "1\t15\tSTORE_X\tGROUP_X1\n",
            "1\t15\t1\tTAB_X\tGROUP_X1\tSN_TAB_X\n",
            "1\t15\tTAB_X\tPACKAGE_X\t0\n",
            "1\t15\tPACKAGE_X\tITEM_X\t0\t0\t1\n",
            prices,
        )
        .unwrap();
        table.get("NPC_X").unwrap().pages[0].tabs[0].goods[0].clone()
    }

    /// No shop of the game data has rondo of either kind, so an alchemy tab sells both,
    /// behind its last good and for the price the data give. It gets no second one of a
    /// kind that they have.
    #[test]
    fn an_alchemy_tab_sells_rondo() {
        let powder = "1\t15\tTAB_X\tPACKAGE_X\t12\n";
        let rondo = "1\t15\tTAB_X\tPACKAGE_ITEM_ETC_ARCHEMY_RONDO_02\t2\n";
        let sold = |goods: &str, name_key: &str| {
            let table = ShopTable::assemble(
                "1\t15\t1\tGROUP_X\tNPC_X\t-1\txxx\n",
                "1\t15\tGROUP_X\tSTORE_X\n",
                "1\t15\tSTORE_X\tGROUP_X1\n",
                &format!("1\t15\t1\tTAB_X\tGROUP_X1\t{name_key}\n"),
                goods,
                "1\t15\tPACKAGE_X\tITEM_X\t0\t0\t1\n\
                 1\t15\tPACKAGE_ITEM_ETC_ARCHEMY_RONDO_01\tITEM_ETC_ARCHEMY_RONDO_01\t0\t0\t0\n\
                 1\t15\tPACKAGE_ITEM_ETC_ARCHEMY_RONDO_02\tITEM_ETC_ARCHEMY_RONDO_02\t0\t0\t0\n",
                "1\t15\tPACKAGE_ITEM_ETC_ARCHEMY_RONDO_01\t1\t0\t20\n\
                 1\t15\tPACKAGE_ITEM_ETC_ARCHEMY_RONDO_02\t1\t0\t400\n",
            );
            let goods = &table.unwrap().by_npc["NPC_X"].pages[0].tabs[0].goods;
            let sold = goods.iter().filter(|good| good.item_codename != "ITEM_X");
            sold.map(|good| (good.slot, good.item_codename.clone(), good.price))
                .collect::<Vec<_>>()
        };
        let destroyer = |slot| (slot, "ITEM_ETC_ARCHEMY_RONDO_02".to_owned(), 400);
        let void = |slot| (slot, "ITEM_ETC_ARCHEMY_RONDO_01".to_owned(), 20);
        assert_eq!(sold(powder, "SN_TAB_ALCHEMY"), [destroyer(13), void(14)]);
        assert_eq!(sold(powder, "SN_TAB_WEAPON"), []);
        let both = [powder, rondo].concat();
        assert_eq!(sold(&both, "SN_TAB_ALCHEMY"), [destroyer(2), void(13)]);
    }

    /// The package row's Data column (6) travels with the good: the helper's
    /// package row carries 1 there.
    #[test]
    fn a_goods_package_data_is_read() {
        let good = assemble_one_good("1\t15\tPACKAGE_X\t1\t0\t890\n");
        assert_eq!((good.package.as_str(), good.data), ("PACKAGE_X", 1));
    }

    /// Three packages of 11 global chats (Data 11) are three stacks. Of a scroll
    /// without Data three are one stack, and each dress has a slot of its own.
    #[test]
    fn a_package_of_several_lands_as_a_stack() {
        let good = |data| ShopGood {
            data,
            ..ShopGood::default()
        };
        let chat = ItemClass::Expendable { tid3: 3, tid4: 5 };
        assert_eq!(good(11).stacks(chat, 3), (3, 11));
        assert_eq!(good(0).stacks(chat, 3), (1, 3));
        assert_eq!(good(0).stacks(ItemClass::Equipment, 3), (3, 1));
    }

    /// refpricepolicyofitem col 3 is a currency bitflag, and a package carries
    /// one row per currency it costs. 140 packages have no gold row at all;
    /// those used to render their silk price as gold.
    #[test]
    fn price_currency_comes_from_the_policy_flag() {
        let gold = assemble_one_good("1\t15\tPACKAGE_X\t1\t0\t890\n");
        assert_eq!((gold.price, gold.currency), (890, ShopCurrency::Gold));

        // a mall-only package: flag 2, no gold row anywhere
        let silk = assemble_one_good("1\t15\tPACKAGE_X\t2\t0\t25\n");
        assert_eq!((silk.price, silk.currency), (25, ShopCurrency::Silk));

        let honor = assemble_one_good("1\t15\tPACKAGE_X\t32\t0\t1000\n");
        assert_eq!(honor.currency, ShopCurrency::HonorPoints);
    }

    /// The honour blade costs gold and honour points (refpricepolicyofitem.txt:9
    /// and 10): the gold is its price in whichever order the rows stand, and the
    /// honour points are due besides.
    #[test]
    fn a_package_costs_all_its_rows_and_gold_is_its_price() {
        let gold = "1\t15\tPACKAGE_X\t1\t0\t2700000\n";
        let honor = "1\t15\tPACKAGE_X\t32\t0\t1000\n";
        for prices in [[gold, honor], [honor, gold]] {
            let good = assemble_one_good(&prices.concat());
            assert_eq!((good.price, good.currency), (2700000, ShopCurrency::Gold));
            let besides = (ShopCurrency::HonorPoints, 1000);
            assert_eq!(good.besides, [besides]);
            assert_eq!(good.prices(), [(ShopCurrency::Gold, 2700000), besides]);
        }
    }

    /// A flag nobody knows must not be labelled: it renders as a bare amount.
    #[test]
    fn unmapped_currency_flags_stay_unlabelled() {
        let good = assemble_one_good("1\t15\tPACKAGE_X\t16\t0\t26\n");
        assert_eq!(good.currency, ShopCurrency::Other(16));
        assert_eq!(good.currency.label(), None);
        for (flag, expected) in [
            (1, Some("Gold")),
            (2, Some("Silk")),
            (8, Some("Guild Points")),
            (32, Some("Honor Points")),
            (64, Some("Copper Coins")),
            (128, Some("Iron Coins")),
            (256, Some("Silver Coins")),
            (512, Some("Gold Coins")),
            (1024, Some("Arena Coins")),
            (4, None),
        ] {
            assert_eq!(
                ShopCurrency::from_flag(flag).label(),
                expected,
                "flag {flag}"
            );
        }
    }

    /// A package with no price row at all stays free-but-gold rather than
    /// silently inheriting another package's currency.
    #[test]
    fn missing_price_row_defaults_to_zero_gold() {
        let good = assemble_one_good("1\t15\tPACKAGE_OTHER\t2\t0\t99\n");
        assert_eq!((good.price, good.currency), (0, ShopCurrency::Gold));
    }
}
