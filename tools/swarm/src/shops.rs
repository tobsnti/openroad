//! Shoppers: bots that buy, sell, repair and store, and reckon what they are left with.
//!
//! Idea: every bot keeps a book of its gold, its bag and its storage. A step is a
//! request, the packets that have to follow it and the book after it, all of them
//! reckoned from the user's own tables. It is done when exactly those packets came;
//! a refusal is an answer like any other, with its code. At the start and at the end
//! the server says what the character has (0x3013, which a teleport to the same spot
//! brings), and that has to be what the book says: nothing came from nowhere and
//! nothing was lost.
//!
//! ```toml
//! [shops]
//! store = "NPC_CH_POTION"
//! smith = "NPC_CH_SMITH"
//! warehouse = "NPC_CH_WAREHOUSE_M"
//! ```
//! All bots go to the same three, at the same time. They set out within the radius of
//! the scene's centre, from where the straight way to each of the three has to be free:
//! the server walks nobody around a wall.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ops::{Range, RangeInclusive};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::character_data::{
    parse_character_info, InventoryItem, ItemClass, ItemClassResolver, ItemTypeData, RentInfo,
};
use packets::agent::ingame::{
    CharacterPointsUpdate, CloseTalkRequest, CloseTalkResponse, MovementRequest,
    SelectEntityRequest, TalkRequest, TalkResponse,
};
use packets::agent::inventory::{
    InventoryItemDurabilityUpdate, InventoryOperationRequest, InventoryOperationResponse,
    InventoryOperationResult, ItemRepairRequest, ItemRepairResponse, StorageGoldPutRequest,
    StorageGoldTakeRequest, StorageMoveRequest, StoragePutRequest, StorageTakeRequest,
    StoreBuyBackRequest, StoreBuyBackResponse, StoreBuyRequest, StoreSellRequest,
    BUYBACK_SLOT_NONE,
};
use packets::agent::storage::{
    parse_storage_items, StorageDataBegin, StorageDataRequest, StorageDataResponse,
};
use packets::region::REGION_SIZE;
use packets::Packet;
use serde::Deserialize;
use serde_json::Value;
use sro_textdata::characterdata::CharacterData;
use sro_textdata::itemdata::{ItemData, ItemDataRow, StatRange};
use sro_textdata::shops::{ShopCurrency, ShopGood, ShopTable};
use sro_textdata::{decode_textdata, LoadError};

use crate::ablauf::Frame;
use crate::accounts::Place;
use crate::bot::walk_target;
use crate::fight::ask;
use crate::scene::{Rng, Scene};

/// What a scene says about its shoppers: the code names of the merchants they go to.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// Sells what stacks.
    store: String,
    /// Sells weapons and repairs.
    smith: String,
    warehouse: String,
}

/// Where a shopper goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Store,
    Smith,
    Warehouse,
}

/// One of the three merchants.
struct Merchant {
    uid: u32,
    at: Place,
    /// By tab, as the request counts them, and by slot.
    goods: Vec<BTreeMap<u8, Ware>>,
}

/// What a merchant sells for gold.
#[derive(Clone, Copy, Debug)]
struct Ware {
    item: u32,
    price: u64,
    /// The most of it that one buy may ask for.
    most: u16,
    /// A buy of it fills one slot for each piece.
    in_pieces: bool,
}

/// What the tables say about an item, as far as a shopper needs it.
#[derive(Clone, Copy, Debug)]
struct Kind {
    class: ItemClass,
    /// How many of it one slot holds.
    stack: u16,
    /// What a store pays for one.
    sells_for: Option<u64>,
    can_be_bought_back: bool,
    /// What the warehouse asks for one, if it takes it.
    fee: Option<u64>,
    durability: u32,
    /// What it costs to repair all of its durability.
    repair: Option<u64>,
}

impl Kind {
    fn of(row: &ItemDataRow, class: ItemClass) -> Kind {
        let durability = row.stat_value(StatRange::Durability, 0, 0);
        let stack = row.max_stack().unwrap_or(1).max(1);
        Kind {
            class,
            stack: u16::try_from(stack).unwrap_or(u16::MAX),
            sells_for: row.sell_price(),
            can_be_bought_back: row.can_be_bought_back(),
            fee: row.can_be_stored().then(|| row.keeping_fee()),
            durability: durability.unwrap_or(0.0) as u32,
            repair: row.cost_repair().filter(|_| row.can_repair()),
        }
    }
}

/// What all shoppers share: the merchants, the tables and how it went.
pub struct Town {
    admin: String,
    /// The merchants, by [`Stop`].
    merchants: [Merchant; 3],
    kinds: HashMap<u32, Kind>,
    went: Mutex<Went>,
}

/// How the steps of all shoppers went.
#[derive(Default)]
struct Went {
    /// How long the answers took, by step and by the code of the refusal, 0 for none.
    took: BTreeMap<(&'static str, u16), Vec<Duration>>,
    bills: Vec<String>,
    wrong: usize,
}

impl ItemClassResolver for Town {
    fn item_class(&self, ref_id: u32) -> ItemClass {
        self.kinds
            .get(&ref_id)
            .map_or(ItemClass::Unknown, |kind| kind.class)
    }
}

/// The text of the table `name` in `textdata`.
fn table(textdata: &Path, name: &str) -> Result<String, String> {
    let path = textdata.join(name);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(decode_textdata(&bytes))
}

/// What `parse` reads from each of the tables in `textdata` whose names begin with `name`.
fn shards<T>(
    textdata: &Path,
    name: &str,
    parse: impl Fn(&str) -> Result<T, LoadError>,
) -> Result<Vec<T>, String> {
    let files = std::fs::read_dir(textdata).map_err(|e| format!("{}: {e}", textdata.display()))?;
    let names = files.filter_map(|file| file.ok()?.file_name().into_string().ok());
    let names = names.filter(|file| file.starts_with(name) && file.ends_with(".txt"));
    let read = |file: String| parse(&table(textdata, &file)?).map_err(|e| format!("{file}: {e}"));
    names.map(read).collect()
}

impl Town {
    /// The merchants of `rules` in the world of the server behind the socket `admin`,
    /// with the prices of the tables in `textdata`.
    pub fn new(rules: &Rules, textdata: &Path, admin: &str) -> Result<Town, String> {
        let mut kinds = HashMap::new();
        let mut by_name = HashMap::new();
        for items in shards(textdata, "itemdata_", ItemData::parse_shard)? {
            for (id, row) in &items.0 {
                let id = id.unsigned_abs();
                kinds.insert(id, Kind::of(row, items.item_class(id)));
                by_name.insert(row.code_name().clone(), id);
            }
        }
        let mut people = HashMap::new();
        for characters in shards(textdata, "characterdata_", CharacterData::parse_shard)? {
            let ids = characters.0.iter();
            people.extend(ids.map(|(id, row)| (row.code_name().clone(), id.unsigned_abs())));
        }
        let shops = ShopTable::assemble(
            &table(textdata, "refshopgroup.txt")?,
            &table(textdata, "refmappingshopgroup.txt")?,
            &table(textdata, "refmappingshopwithtab.txt")?,
            &table(textdata, "refshoptab.txt")?,
            &table(textdata, "refshopgoods.txt")?,
            &table(textdata, "refscrapofpackageitem.txt")?,
            &table(textdata, "refpricepolicyofitem.txt")?,
        )
        .map_err(|e| format!("the shops: {e}"))?;
        let npcs = ask(admin, "npcs")?;
        let ware = |good: &ShopGood| {
            let item = *by_name.get(&good.item_codename)?;
            let kind: &Kind = kinds.get(&item)?;
            let for_gold = good.currency == ShopCurrency::Gold && good.besides.is_empty();
            let in_pieces = good.per_piece(kind.class);
            let ware = Ware {
                item,
                price: good.price,
                most: if in_pieces {
                    ShopGood::MOST_PIECES
                } else {
                    kind.stack
                },
                in_pieces,
            };
            (for_gold && good.opt_level == 0).then_some((good.slot, ware))
        };
        let merchant = |name: &String| {
            let (uid, at) = people
                .get(name)
                .and_then(|id| standing(&npcs, *id))
                .ok_or(format!("{name} does not stand in this world"))?;
            let tabs = shops.get(name).into_iter().flat_map(|shop| &shop.pages);
            let tabs = tabs.flat_map(|page| &page.tabs);
            let goods = tabs.map(|tab| tab.goods.iter().filter_map(ware).collect());
            let goods = goods.collect();
            Ok::<_, String>(Merchant { uid, at, goods })
        };
        let merchants = [
            merchant(&rules.store)?,
            merchant(&rules.smith)?,
            merchant(&rules.warehouse)?,
        ];
        Ok(Town {
            admin: admin.to_owned(),
            merchants,
            kinds,
            went: Mutex::default(),
        })
    }

    fn merchant(&self, stop: Stop) -> &Merchant {
        &self.merchants[stop as usize]
    }

    fn kind(&self, item: &InventoryItem) -> Result<Kind, u16> {
        self.kinds.get(&item.ref_id).copied().ok_or(NOTHING_THERE)
    }

    /// `count` of the item `ref_id`, as a merchant hands it over, in `slot`.
    fn fresh(&self, ref_id: u32, slot: u8, count: u16) -> InventoryItem {
        let kind = self.kinds.get(&ref_id);
        let data = kind.and_then(|k| ItemTypeData::new_item(k.class, count, k.durability));
        InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id,
            data: data.unwrap_or(ItemTypeData::Unknown),
        }
    }

    /// How it went, one line for each step and one for each bot; whether all `bots`
    /// got to the end of it and nothing went wrong.
    pub fn print(&self, bots: usize) -> bool {
        let went = self.went.lock().expect("went");
        for ((step, code), took) in &went.took {
            let mut ms: Vec<u128> = took.iter().map(Duration::as_millis).collect();
            ms.sort_unstable();
            let at = |share: usize| ms[(ms.len() - 1) * share / 100];
            let how = match code {
                0 => "done".to_owned(),
                code => format!("refused {code:#06X}"),
            };
            let (count, half, most) = (ms.len(), at(50), at(99));
            println!("shops {step}: {how} {count} (ms p50 {half} p99 {most})");
        }
        for bill in &went.bills {
            println!("{bill}");
        }
        let (right, wrong) = (went.bills.len(), went.wrong);
        println!("shops: {right} of {bots} bots with a right bill, {wrong} steps went wrong");
        right == bots && wrong == 0
    }
}

/// The unique id and the place of the NPC of the model `ref_id` in the answer of the
/// admin socket to `npcs`.
fn standing(npcs: &Value, ref_id: u32) -> Option<(u32, Place)> {
    let mut all = npcs["npcs"].as_array()?.iter();
    let npc = all.find(|npc| npc["ref"].as_u64() == Some(ref_id.into()))?;
    whereabouts(npc)
}

/// The unique id and the place in one entry of the admin socket's lists.
fn whereabouts(entry: &Value) -> Option<(u32, Place)> {
    let at = Place {
        region: u16::try_from(entry["region"].as_u64()?).ok()?,
        x: entry["x"].as_f64()?,
        y: entry["y"].as_f64()?,
        z: entry["z"].as_f64()?,
    };
    Some((u32::try_from(entry["uid"].as_u64()?).ok()?, at))
}

/// The bag begins here; below it lies what a character wears.
const BAG_START: u8 = 13;
/// The slot of the weapon.
const WEAPON: u8 = 6;
/// What a merchant is talked to for, as [`TalkRequest`] says it.
const STORE: u8 = 1;
const WAREHOUSE: u8 = 3;
/// How far from a merchant one still trades.
const REACH: f64 = 300.0;
/// Too far to trade, but never so far that the merchant is not seen, which is refused with
/// another code.
const IN_SIGHT: f64 = 310.0;
/// So many sold items can be bought back.
const MOST_SOLD: usize = 5;
/// The most that the warehouse asks for one item.
const MOST_FEE: u64 = 10_000_000;

/// Why the server refuses a step.
const TOO_MANY_AT_ONCE: u16 = 2;
const NOTHING_TO_REPAIR: u16 = 3;
const NO_STORAGE: u16 = 3;
const TOO_FAR: u16 = 4;
const NOT_POSSIBLE: u16 = 5;
const NOT_OFFERED: u16 = 5;
const NO_SUCH_SLOT: u16 = 0x1806;
const NO_ROOM: u16 = 0x1807;
const NOTHING_THERE: u16 = 0x1809;
const NOT_ENOUGH_GOLD: u16 = 0x180F;
const TOO_MANY: u16 = 0x1814;
const MORE_THAN_A_STACK: u16 = 0x1815;
const NO_AMOUNT: u16 = 0x1829;
const NO_MENU: u16 = 0x1834;
const NOT_BOUGHT: u16 = 0x183B;
const WORN: u16 = 0x183F;
const NOT_STORED: u16 = 0x1843;
const NOT_SOLD: u16 = 0x18D3;
const NOT_WORN_DOWN: u16 = 0x1C09;
const NOT_TALKING: u16 = 0x1C0D;
const ALREADY_LOADED: u16 = 0x1C0E;
const NO_WAREHOUSE: u16 = 0x1C0F;
const NOT_REPAIRED: u16 = 0x1C11;

const GOLD: u16 = 0x304E;
const STORAGE_GOLD: u16 = 0x3047;
const STORAGE_ITEMS: u16 = 0x3049;
const STORAGE_END: u16 = 0x3048;
const CHARACTER_DATA_BEGIN: u16 = 0x34A5;
const CHARACTER_DATA: u16 = 0x3013;
const CHARACTER_DATA_END: u16 = 0x34A6;
const MOVED: u16 = 0xB021;
const SELECTED: u16 = 0xB045;
/// The other answers to a shopper: the durability of an item, an operation on the bag,
/// and the refusals and closings that have an opcode of their own.
const OTHER_ANSWERS: [u16; 6] = [0x3052, 0xB034, 0xB168, 0xB03E, 0xB046, 0xB04B];
const STORAGE_REFUSED: u16 = 0xB03C;

/// How long an answer may take.
const PATIENCE: Duration = Duration::from_secs(10);
/// A character that came into the world is left alone for so long, and so is the server
/// after a wrong answer.
const SETTLING: Duration = Duration::from_secs(1);

fn is_an_answer(opcode: u16) -> bool {
    let of_the_storage = [STORAGE_GOLD, STORAGE_ITEMS, STORAGE_END, STORAGE_REFUSED];
    let of_the_character = [CHARACTER_DATA_BEGIN, CHARACTER_DATA, CHARACTER_DATA_END];
    [GOLD, MOVED, SELECTED].contains(&opcode)
        || OTHER_ANSWERS.contains(&opcode)
        || of_the_storage.contains(&opcode)
        || of_the_character.contains(&opcode)
}

fn frame(packet: impl Into<Packet>) -> Frame {
    packet.into().into_serialize()
}

/// The way from `a` to `b`, to the east and to the north.
fn way(a: Place, b: Place) -> (f64, f64) {
    let size = f64::from(REGION_SIZE);
    let [ax, az] = a
        .region
        .to_le_bytes()
        .map(|sector| f64::from(sector) * size);
    let [bx, bz] = b
        .region
        .to_le_bytes()
        .map(|sector| f64::from(sector) * size);
    (bx + b.x - ax - a.x, bz + b.z - az - a.z)
}

/// How many `item` is.
fn pieces(item: &InventoryItem) -> u16 {
    match item.data {
        ItemTypeData::Expendable { stack_count, .. }
        | ItemTypeData::TradeGood { stack_count, .. } => stack_count,
        _ => 1,
    }
}

/// `count` of `item`, in `slot`.
fn part(item: &InventoryItem, slot: u8, count: u16) -> InventoryItem {
    let mut item = InventoryItem {
        slot,
        ..item.clone()
    };
    if let ItemTypeData::Expendable { stack_count, .. }
    | ItemTypeData::TradeGood { stack_count, .. } = &mut item.data
    {
        *stack_count = count;
    }
    item
}

/// Takes `count` out of `slot`, which holds at least so many.
fn take_out(items: &mut BTreeMap<u8, InventoryItem>, slot: u8, count: u16) {
    let left = pieces(&items[&slot]) - count;
    if left == 0 {
        items.remove(&slot);
    } else {
        items.insert(slot, part(&items[&slot], slot, left));
    }
}

/// What lies in a warehouse.
#[derive(Clone, Debug, Default)]
struct Storage {
    gold: u64,
    items: BTreeMap<u8, InventoryItem>,
    size: u8,
}

/// What a character has and where it stands, as its shopper reckons it.
#[derive(Clone, Debug, Default)]
struct Book {
    uid: u32,
    at: Option<Place>,
    speed: f32,
    selected: Option<Stop>,
    /// Whether a merchant's menu is open.
    talking: bool,
    /// Whether it selected a merchant and no close has ended that yet.
    greeted: bool,
    gold: u64,
    /// What it wears and the bag, by slot.
    items: BTreeMap<u8, InventoryItem>,
    size: u8,
    /// What can be bought back, the oldest first, and for how much.
    sold: Vec<(InventoryItem, u64)>,
    /// `None` until the warehouse has shown it.
    storage: Option<Storage>,
    /// What came in and went out, by what it was for.
    bill: BTreeMap<&'static str, i64>,
}

impl Book {
    fn free(&self) -> impl Iterator<Item = u8> + '_ {
        (BAG_START..self.size).filter(move |slot| !self.items.contains_key(slot))
    }

    fn pay(&mut self, what: &'static str, amount: u64) -> Result<(), u16> {
        self.gold = self.gold.checked_sub(amount).ok_or(NOT_ENOUGH_GOLD)?;
        *self.bill.entry(what).or_default() -= amount as i64;
        Ok(())
    }

    fn earn(&mut self, what: &'static str, amount: u64) {
        self.gold += amount;
        *self.bill.entry(what).or_default() += amount as i64;
    }

    fn near(&self, town: &Town, stop: Stop) -> Result<(), u16> {
        let from_here = |at| way(at, town.merchant(stop).at);
        let (dx, dz) = self.at.map_or((0.0, 0.0), from_here);
        (dx.hypot(dz) <= REACH).then_some(()).ok_or(TOO_FAR)
    }

    /// Whether it can deal with the merchant of `stop`.
    fn counter(&self, town: &Town, stop: Stop) -> Result<(), u16> {
        self.near(town, stop)?;
        let selected = self.selected == Some(stop);
        selected.then_some(()).ok_or(NOT_TALKING)
    }

    fn talk(&mut self, town: &Town, stop: Stop, option: u8) -> Result<(), u16> {
        self.near(town, stop)?;
        if option != STORE && stop != Stop::Warehouse {
            return Err(NOT_OFFERED);
        }
        self.talking = true;
        Ok(())
    }

    fn buy(
        &mut self,
        town: &Town,
        at: Stop,
        (tab, slot): (u8, u8),
        count: u16,
    ) -> Result<InventoryOperationResult, u16> {
        if count == 0 {
            return Err(NO_AMOUNT);
        }
        self.counter(town, at)?;
        let goods = town.merchant(at).goods.get(usize::from(tab));
        let ware = goods.ok_or(NO_SUCH_SLOT)?.get(&slot).ok_or(NOTHING_THERE)?;
        if count > ware.most {
            return Err(TOO_MANY_AT_ONCE);
        }
        let (slots, each) = if ware.in_pieces {
            (count, 1)
        } else {
            (1, count)
        };
        let free: Vec<u8> = self.free().take(usize::from(slots)).collect();
        if free.len() < usize::from(slots) {
            return Err(NO_ROOM);
        }
        self.pay("bought", ware.price * u64::from(count))?;
        for &slot in &free {
            self.items.insert(slot, town.fresh(ware.item, slot, each));
        }
        Ok(InventoryOperationResult::buy(tab, slot, &free, count))
    }

    fn sell(
        &mut self,
        town: &Town,
        at: Stop,
        slot: u8,
        count: u16,
    ) -> Result<InventoryOperationResult, u16> {
        if count == 0 {
            return Err(NO_AMOUNT);
        }
        if slot < BAG_START {
            return Err(WORN);
        }
        if slot >= self.size {
            return Err(NO_SUCH_SLOT);
        }
        self.counter(town, at)?;
        let item = self.items.get(&slot).ok_or(NOTHING_THERE)?;
        let kind = town.kind(item)?;
        let price = kind.sells_for.ok_or(NOT_BOUGHT)? * u64::from(count);
        if count > kind.stack {
            return Err(MORE_THAN_A_STACK);
        }
        if count > pieces(item) {
            return Err(TOO_MANY);
        }
        let sold = part(item, slot, count);
        take_out(&mut self.items, slot, count);
        self.earn("sold", price);
        let mut number = BUYBACK_SLOT_NONE;
        if kind.can_be_bought_back {
            self.sold.push((sold, price));
            if self.sold.len() > MOST_SOLD {
                self.sold.remove(0);
            }
            number = self.sold.len() as u8;
        }
        let merchant = town.merchant(at).uid;
        Ok(InventoryOperationResult::sell(
            slot, count, merchant, number,
        ))
    }

    fn buy_back(
        &mut self,
        town: &Town,
        at: Stop,
        index: u8,
    ) -> Result<InventoryOperationResult, u16> {
        self.counter(town, at)?;
        let (item, price) = self.sold.get(usize::from(index)).ok_or(NOT_SOLD)?.clone();
        if price > self.gold {
            return Err(NOT_ENOUGH_GOLD);
        }
        let slot = self.free().next().ok_or(NO_ROOM)?;
        self.pay("bought back", price)?;
        self.sold.remove(index.into());
        let quantity = pieces(&item);
        self.items.insert(slot, part(&item, slot, quantity));
        Ok(InventoryOperationResult::BuyBack {
            slot,
            slot_buyback: index,
            quantity,
        })
    }

    /// What the item in `slot` has when it is whole, and the most that its repair costs.
    fn repair_of(&self, town: &Town, slot: u8) -> Result<(u32, u64), u16> {
        let item = self.items.get(&slot).ok_or(NOTHING_TO_REPAIR)?;
        let kind = town.kind(item)?;
        let whole = kind.repair.ok_or(NOT_REPAIRED)?;
        let ItemTypeData::Equipment(gear) = &item.data else {
            return Err(NOT_REPAIRED);
        };
        match kind.durability.saturating_sub(gear.durability) {
            0 => Err(NOT_WORN_DOWN),
            wear => Ok((kind.durability, whole.max(wear.into()))),
        }
    }

    /// Repairs what lies in `slots`. The server works out the price from how far an item
    /// is worn down; here only its limits are known, so the book takes the least one and
    /// [`Book::learn`] the rest.
    fn mend(&mut self, town: &Town, slots: &[u8]) -> Result<Vec<Answer>, u16> {
        let mut answers = Vec::new();
        let mut least = self.gold;
        for &slot in slots {
            let (durability, dearest) = self.repair_of(town, slot)?;
            self.pay("repaired", 1)?;
            least = least.saturating_sub(dearest);
            let item = self.items.get_mut(&slot).expect("it is worn down");
            if let ItemTypeData::Equipment(gear) = &mut item.data {
                gear.durability = durability;
            }
            let whole = InventoryItemDurabilityUpdate { slot, durability };
            answers.extend([Answer::Is(frame(whole)), Answer::Gold(least..=self.gold)]);
        }
        Ok(answers)
    }

    fn open_storage(&mut self, town: &Town, stop: Stop) -> Result<(), u16> {
        self.near(town, stop)?;
        if stop != Stop::Warehouse {
            return Err(NO_WAREHOUSE);
        }
        if self.storage.is_some() {
            return Err(ALREADY_LOADED);
        }
        self.storage = Some(Storage::default());
        Ok(())
    }

    fn put(&mut self, town: &Town, from: u8, to: u8) -> Result<InventoryOperationResult, u16> {
        let storage = self.storage.as_ref().ok_or(NO_STORAGE)?;
        if from < BAG_START {
            return Err(NOT_POSSIBLE);
        }
        self.counter(town, Stop::Warehouse)?;
        let item = self.items.get(&from).ok_or(NOTHING_THERE)?.clone();
        let fee = town.kind(&item)?.fee.ok_or(NOT_STORED)? * u64::from(pieces(&item));
        let fee = fee.clamp(1, MOST_FEE);
        if fee > self.gold {
            return Err(NOT_ENOUGH_GOLD);
        }
        let to = landing(&storage.items, 0..storage.size, to)?;
        self.pay("kept", fee)?;
        self.items.remove(&from);
        let storage = self.storage.as_mut().expect("found above");
        storage.items.insert(to, InventoryItem { slot: to, ..item });
        Ok(InventoryOperationResult::InventoryToStorage {
            source: from,
            target: to,
        })
    }

    fn take(&mut self, town: &Town, from: u8, to: u8) -> Result<InventoryOperationResult, u16> {
        let storage = self.storage.as_ref().ok_or(NO_STORAGE)?;
        if to < BAG_START {
            return Err(NOT_POSSIBLE);
        }
        self.counter(town, Stop::Warehouse)?;
        let item = storage.items.get(&from).ok_or(NOTHING_THERE)?.clone();
        let to = landing(&self.items, BAG_START..self.size, to)?;
        let storage = self.storage.as_mut().expect("found above");
        storage.items.remove(&from);
        self.items.insert(to, InventoryItem { slot: to, ..item });
        Ok(InventoryOperationResult::StorageToInventory {
            source: from,
            target: to,
        })
    }

    /// Moves something within the warehouse, where a stack is never divided.
    fn shift(
        &mut self,
        town: &Town,
        (from, to): (u8, u8),
        count: u16,
    ) -> Result<InventoryOperationResult, u16> {
        self.storage.as_ref().ok_or(NO_STORAGE)?;
        self.counter(town, Stop::Warehouse)?;
        let storage = self.storage.as_mut().expect("found above");
        if from == to || from.max(to) >= storage.size {
            return Err(NO_SUCH_SLOT);
        }
        let item = storage.items.get(&from).ok_or(NOTHING_THERE)?.clone();
        let there = storage.items.get(&to).cloned();
        if there.is_none() && (1..pieces(&item)).contains(&count) {
            return Err(NOT_POSSIBLE);
        }
        if count == 0 {
            return Err(NO_AMOUNT);
        }
        let stack = town.kind(&item)?.stack;
        let mut amount = count;
        match there {
            None if stack > 1 && count > pieces(&item) => return Err(TOO_MANY),
            None => {
                storage.items.remove(&from);
                storage.items.insert(to, InventoryItem { slot: to, ..item });
            }
            Some(there) if there.ref_id == item.ref_id && pieces(&there) < stack => {
                amount = pieces(&item).min(stack - pieces(&there));
                let sum = pieces(&there) + amount;
                storage.items.insert(to, part(&there, to, sum));
                take_out(&mut storage.items, from, amount);
            }
            Some(there) => {
                storage.items.insert(
                    from,
                    InventoryItem {
                        slot: from,
                        ..there
                    },
                );
                storage.items.insert(to, InventoryItem { slot: to, ..item });
            }
        }
        Ok(InventoryOperationResult::StorageToStorage {
            source: from,
            target: to,
            amount,
        })
    }

    /// `amount` of the gold in the warehouse, or of that in the bag, as it is moved.
    fn gold_to_move(&self, amount: u64, into_the_storage: bool) -> Result<(), u16> {
        let storage = self.storage.as_ref().ok_or(NO_STORAGE)?;
        if !self.talking {
            return Err(NO_MENU);
        }
        let there = if into_the_storage {
            self.gold
        } else {
            storage.gold
        };
        match amount {
            0 => Err(NO_AMOUNT),
            amount if amount > there => Err(NOT_ENOUGH_GOLD),
            _ => Ok(()),
        }
    }

    fn put_gold(&mut self, amount: u64) -> Result<InventoryOperationResult, u16> {
        self.gold_to_move(amount, true)?;
        self.pay("put away", amount)?;
        self.storage.as_mut().expect("found above").gold += amount;
        Ok(InventoryOperationResult::InventoryGoldToStorage { amount })
    }

    fn take_gold(&mut self, amount: u64) -> Result<InventoryOperationResult, u16> {
        self.gold_to_move(amount, false)?;
        self.storage.as_mut().expect("found above").gold -= amount;
        self.earn("taken out", amount);
        Ok(InventoryOperationResult::StorageGoldToInventory { amount })
    }

    /// Takes from an answer what only the server knows: what a repair cost, what lies in
    /// the warehouse, and what the character has.
    fn learn(&mut self, town: &Town, opcode: u16, body: &Bytes) -> Result<(), String> {
        let unread = |why: &dyn std::fmt::Debug| format!("{opcode:#06X} cannot be read: {why:?}");
        match opcode {
            GOLD => {
                let told = CharacterPointsUpdate::try_from(body.clone());
                if let CharacterPointsUpdate::Gold { amount, .. } = told.map_err(|e| unread(&e))? {
                    let more = self.gold as i64 - amount as i64;
                    self.gold = amount;
                    if more != 0 {
                        *self.bill.entry("repaired").or_default() -= more;
                    }
                }
            }
            STORAGE_GOLD => {
                let begin = StorageDataBegin::try_from(body.clone()).map_err(|e| unread(&e))?;
                self.storage.get_or_insert_default().gold = begin.gold;
            }
            STORAGE_ITEMS => {
                let section = parse_storage_items(body, town).map_err(|e| unread(&e))?;
                if let Some(stop) = section.stopped_at {
                    return Err(unread(&stop));
                }
                let storage = self.storage.get_or_insert_default();
                storage.size = section.size;
                storage.items = by_slot(section.items);
            }
            CHARACTER_DATA => {
                // Whoever comes into the world anew has a new number.
                let info = parse_character_info(body, None, town);
                let stage = info.failed_stage;
                let (Some(stats), Some(size), Some(items), None, Some(spawn)) = (
                    info.stats,
                    info.inventory_size,
                    info.inventory,
                    info.item_stop,
                    info.spawn,
                ) else {
                    return Err(unread(&stage));
                };
                self.uid = spawn.unique_id;
                self.at = Some(Place {
                    region: spawn.region,
                    x: spawn.x.into(),
                    y: spawn.y.into(),
                    z: spawn.z.into(),
                });
                (self.gold, self.size) = (stats.gold, size);
                self.items = by_slot(items);
                self.speed = info.state.map_or(self.speed, |state| state.run_speed);
            }
            _ => {}
        }
        Ok(())
    }

    /// The first difference between this book and what the server says, `told`.
    fn differs_from(&self, told: &Book) -> Option<String> {
        if self.gold != told.gold {
            return Some(format!("{} gold, not {}", told.gold, self.gold));
        }
        let slots = self.items.keys().chain(told.items.keys());
        let mut slots = slots.filter(|slot| self.items.get(*slot) != told.items.get(*slot));
        let slot = slots.next()?;
        let (here, there) = (self.items.get(slot), told.items.get(slot));
        Some(format!("slot {slot} holds {there:?}, not {here:?}"))
    }
}

fn by_slot(items: Vec<InventoryItem>) -> BTreeMap<u8, InventoryItem> {
    items.into_iter().map(|item| (item.slot, item)).collect()
}

/// Where something lands that asks for the slot `to` out of `slots`: there or, when it is
/// taken, in the first free one.
fn landing(items: &BTreeMap<u8, InventoryItem>, mut slots: Range<u8>, to: u8) -> Result<u8, u16> {
    if !slots.contains(&to) {
        return Err(NO_STORAGE);
    }
    let is_free = |slot: &u8| !items.contains_key(slot);
    let first_free = slots.find(is_free);
    Some(to).filter(is_free).or(first_free).ok_or(NO_ROOM)
}

/// What has to come back.
#[derive(Clone, Debug)]
enum Answer {
    /// Exactly this.
    Is(Frame),
    /// Something that begins like this.
    Begins(u16, Vec<u8>),
    /// The gold after a repair, whose price has limits.
    Gold(RangeInclusive<u64>),
}

impl Answer {
    fn opcode(&self) -> u16 {
        match self {
            Answer::Is((opcode, _)) | Answer::Begins(opcode, _) => *opcode,
            Answer::Gold(_) => GOLD,
        }
    }

    fn fits(&self, opcode: u16, body: &Bytes) -> bool {
        if opcode != self.opcode() {
            return false;
        }
        match self {
            Answer::Is((_, exact)) => exact == body,
            Answer::Begins(_, beginning) => body.starts_with(beginning),
            Answer::Gold(limits) => matches!(
                CharacterPointsUpdate::try_from(body.clone()),
                Ok(CharacterPointsUpdate::Gold { amount, .. }) if limits.contains(&amount)
            ),
        }
    }
}

impl std::fmt::Display for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Answer::Is((opcode, body)) => write!(f, "{opcode:#06X} {}", hex(body)),
            Answer::Begins(opcode, body) => write!(f, "{opcode:#06X} {} ..", hex(body)),
            Answer::Gold(limits) => write!(f, "{GOLD:#06X} with {limits:?} gold"),
        }
    }
}

/// The first bytes of `body`.
fn hex(body: &[u8]) -> String {
    let bytes = body.iter().take(24).map(|byte| format!("{byte:02X}"));
    bytes.collect::<Vec<_>>().join(" ")
}

/// A request and all that has to come back.
struct Exchange {
    /// `None` for what is asked at the admin socket.
    request: Option<Frame>,
    answers: VecDeque<Answer>,
    /// The code of the refusal that is due, 0 for none.
    refused: u16,
    /// How long the next step waits after the last answer.
    rest: Duration,
}

impl Exchange {
    fn new(request: impl Into<Packet>, answers: impl IntoIterator<Item = Answer>) -> Exchange {
        Exchange {
            request: Some(frame(request)),
            answers: answers.into_iter().collect(),
            refused: 0,
            rest: Duration::ZERO,
        }
    }

    /// One whose only answer is `answer`, the refusal `code`.
    fn refused(request: impl Into<Packet>, answer: impl Into<Packet>, code: u16) -> Exchange {
        Exchange {
            refused: code,
            ..Exchange::new(request, [Answer::Is(frame(answer))])
        }
    }

    /// An operation on the bag. The gold comes before the answer when it `pays`.
    fn operation(
        request: impl Into<Packet>,
        done: Result<InventoryOperationResult, u16>,
        pays: Option<u64>,
    ) -> Exchange {
        let answer = InventoryOperationResponse {
            result: if done.is_ok() { 1 } else { 2 },
            error: done.as_ref().err().copied(),
            operation: done.as_ref().ok().cloned(),
        };
        match done {
            Err(code) => Exchange::refused(request, answer, code),
            Ok(_) => {
                let gold = pays.map(|amount| CharacterPointsUpdate::Gold { amount, display: 0 });
                let gold = gold.map(|gold| Answer::Is(frame(gold)));
                Exchange::new(request, gold.into_iter().chain([Answer::Is(frame(answer))]))
            }
        }
    }
}

/// One thing that a shopper does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// The server says what the character has.
    Read,
    Walk(Place),
    Select(Stop),
    Talk(Stop, u8),
    Close(Stop),
    Buy {
        at: Stop,
        ware: (u8, u8),
        count: u16,
    },
    Sell {
        at: Stop,
        slot: u8,
        count: u16,
    },
    BuyBack {
        at: Stop,
        index: u8,
    },
    Mend(u8),
    MendAll,
    OpenStorage(Stop),
    Put {
        from: u8,
        to: u8,
    },
    Take {
        from: u8,
        to: u8,
    },
    Shift {
        from: u8,
        to: u8,
        count: u16,
    },
    PutGold(u64),
    TakeGold(u64),
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Step::Read => "read",
            Step::Walk(_) => "walk",
            Step::Select(_) => "select",
            Step::Talk(..) => "talk",
            Step::Close(_) => "close",
            Step::Buy { .. } => "buy",
            Step::Sell { .. } => "sell",
            Step::BuyBack { .. } => "buy back",
            Step::Mend(_) => "repair",
            Step::MendAll => "repair all",
            Step::OpenStorage(_) => "open the warehouse",
            Step::Put { .. } => "put in",
            Step::Take { .. } => "take out",
            Step::Shift { .. } => "move in the warehouse",
            Step::PutGold(_) => "put gold in",
            Step::TakeGold(_) => "take gold out",
        }
    }

    /// What it asks and what has to come back; `book` is then as it is after that.
    fn play(self, book: &mut Book, town: &Town) -> Exchange {
        use InventoryOperationRequest as Operation;
        let uid = |stop| town.merchant(stop).uid;
        let warehouse = uid(Stop::Warehouse);
        match self {
            Step::Read => {
                let data = [CHARACTER_DATA_BEGIN, CHARACTER_DATA, CHARACTER_DATA_END];
                (book.selected, book.talking, book.greeted) = (None, false, false);
                Exchange {
                    request: None,
                    answers: data.map(|opcode| Answer::Begins(opcode, Vec::new())).into(),
                    refused: 0,
                    rest: SETTLING,
                }
            }
            Step::Walk(to) => {
                let (dx, dz) = book.at.map_or((0.0, 0.0), |at| way(at, to));
                let seconds = dx.hypot(dz) / f64::from(book.speed.max(1.0));
                book.at = Some(to);
                let request = MovementRequest::ToLocation {
                    region: to.region,
                    x: to.x.round() as i32,
                    y: to.y.round() as i32,
                    z: to.z.round() as i32,
                };
                let goes = [&book.uid.to_le_bytes()[..], &[1]].concat();
                Exchange {
                    rest: Duration::from_secs_f64(seconds + 0.5),
                    ..Exchange::new(request, [Answer::Begins(MOVED, goes)])
                }
            }
            Step::Select(stop) => {
                (book.selected, book.greeted) = (Some(stop), true);
                let unique_id = uid(stop);
                let selected = [&[1][..], &unique_id.to_le_bytes()].concat();
                let request = SelectEntityRequest { unique_id };
                Exchange::new(request, [Answer::Begins(SELECTED, selected)])
            }
            Step::Talk(stop, option) => {
                let request = TalkRequest {
                    unique_id: uid(stop),
                    talk_flag: option,
                };
                match book.talk(town, stop, option) {
                    Err(code) => Exchange::refused(request, TalkResponse::Failure(code), code),
                    Ok(()) => {
                        let (talk_id, extra) = (option, None);
                        let answer = TalkResponse::Success { talk_id, extra };
                        Exchange::new(request, [Answer::Is(frame(answer))])
                    }
                }
            }
            Step::Close(stop) => {
                let unique_id = uid(stop);
                let request = CloseTalkRequest { unique_id };
                // The first close ends the menu, the next the selection before it.
                if std::mem::take(&mut book.talking) || std::mem::take(&mut book.greeted) {
                    let answer = Answer::Is(frame(CloseTalkResponse::Success));
                    return Exchange::new(request, [answer]);
                }
                let answer = CloseTalkResponse::Failure(NOT_TALKING);
                Exchange::refused(request, answer, NOT_TALKING)
            }
            Step::Buy { at, ware, count } => {
                let request = StoreBuyRequest {
                    tab: ware.0,
                    slot: ware.1,
                    quantity: count,
                    npc_unique_id: uid(at),
                };
                let done = book.buy(town, at, ware, count);
                Exchange::operation(Operation::Buy(request), done, Some(book.gold))
            }
            Step::Sell { at, slot, count } => {
                let request = StoreSellRequest {
                    slot,
                    quantity: count,
                    npc_unique_id: uid(at),
                };
                let done = book.sell(town, at, slot, count);
                Exchange::operation(Operation::Sell(request), done, Some(book.gold))
            }
            Step::BuyBack { at, index } => {
                let request = StoreBuyBackRequest {
                    npc_unique_id: uid(at),
                    index,
                };
                match book.buy_back(town, at, index) {
                    Err(code) => {
                        let (result, error) = (2, Some(code));
                        let answer = StoreBuyBackResponse { result, error };
                        Exchange::refused(request, answer, code)
                    }
                    done => Exchange::operation(request, done, Some(book.gold)),
                }
            }
            Step::Mend(slot) => {
                let npc_unique_id = uid(Stop::Smith);
                let done = book.near(town, Stop::Smith);
                let done = done.and_then(|()| book.mend(town, &[slot]));
                mended(
                    ItemRepairRequest::One {
                        slot,
                        npc_unique_id,
                    },
                    done,
                )
            }
            Step::MendAll => {
                let npc_unique_id = uid(Stop::Smith);
                let slots = book.items.keys().copied();
                let slots = slots.filter(|slot| book.repair_of(town, *slot).is_ok());
                let slots: Vec<u8> = slots.collect();
                let done = book.near(town, Stop::Smith);
                let done = done.and_then(|()| book.mend(town, &slots));
                mended(ItemRepairRequest::All { npc_unique_id }, done)
            }
            Step::OpenStorage(stop) => {
                let request = StorageDataRequest::new(uid(stop));
                match book.open_storage(town, stop) {
                    Err(code) => {
                        let (result, error) = (2, Some(code));
                        let answer = StorageDataResponse { result, error };
                        Exchange::refused(request, answer, code)
                    }
                    Ok(()) => {
                        let parts = [STORAGE_GOLD, STORAGE_ITEMS, STORAGE_END];
                        Exchange::new(request, parts.map(|part| Answer::Begins(part, Vec::new())))
                    }
                }
            }
            Step::Put { from, to } => {
                let request = StoragePutRequest {
                    source: from,
                    target: to,
                    npc_unique_id: warehouse,
                };
                let done = book.put(town, from, to);
                Exchange::operation(
                    Operation::InventoryToStorage(request),
                    done,
                    Some(book.gold),
                )
            }
            Step::Take { from, to } => {
                let request = StorageTakeRequest {
                    source: from,
                    target: to,
                    npc_unique_id: warehouse,
                };
                let done = book.take(town, from, to);
                Exchange::operation(Operation::StorageToInventory(request), done, None)
            }
            Step::Shift { from, to, count } => {
                let request = StorageMoveRequest {
                    source: from,
                    target: to,
                    amount: count,
                    npc_unique_id: warehouse,
                };
                let done = book.shift(town, (from, to), count);
                Exchange::operation(Operation::StorageToStorage(request), done, None)
            }
            Step::PutGold(amount) => {
                let request = Operation::InventoryGoldToStorage(StorageGoldPutRequest { amount });
                let done = book.put_gold(amount);
                Exchange::operation(request, done, Some(book.gold))
            }
            Step::TakeGold(amount) => {
                let request = Operation::StorageGoldToInventory(StorageGoldTakeRequest { amount });
                let done = book.take_gold(amount);
                Exchange::operation(request, done, Some(book.gold))
            }
        }
    }
}

/// A repair: each piece with its gold, then the answer.
fn mended(request: ItemRepairRequest, done: Result<Vec<Answer>, u16>) -> Exchange {
    let answer = |result, error| ItemRepairResponse { result, error };
    match done {
        Err(code) => Exchange::refused(request, answer(2, Some(code)), code),
        Ok(mut answers) => {
            answers.push(Answer::Is(frame(answer(1, None))));
            Exchange::new(request, answers)
        }
    }
}

/// The steps of a part, planned on a copy of the book.
struct Errand<'a> {
    town: &'a Town,
    number: usize,
    /// Where the shopping began, with a free way to each merchant.
    home: Place,
    book: Book,
    steps: VecDeque<Step>,
}

impl Errand<'_> {
    fn then(&mut self, step: Step) {
        step.play(&mut self.book, self.town);
        self.steps.push_back(step);
    }

    /// Goes to a merchant by way of where the shopping began and stops before him, each
    /// bot at another distance.
    fn go_to(&mut self, stop: Stop) {
        if self.book.at != Some(self.home) {
            self.then(Step::Walk(self.home));
        }
        self.approach(stop, self.gap());
    }

    /// Where it stops before a merchant.
    fn gap(&self) -> f64 {
        40.0 + 12.0 * (self.number % 10) as f64
    }

    /// Goes straight towards a merchant until `gap` is left.
    fn approach(&mut self, stop: Stop, gap: f64) {
        let to = self.town.merchant(stop).at;
        let (dx, dz) = self.book.at.map_or((0.0, 0.0), |at| way(at, to));
        let left = (gap / dx.hypot(dz).max(1.0)).min(1.0);
        self.then(Step::Walk(Place {
            x: to.x - dx * left,
            z: to.z - dz * left,
            ..to
        }));
    }

    /// Buys `count` of `ware`; returns the slot in which it lies then.
    fn buy(&mut self, at: Stop, ware: (u8, u8), count: u16) -> u8 {
        let slot = self.book.free().next().unwrap_or(BAG_START);
        self.then(Step::Buy { at, ware, count });
        slot
    }

    fn sell(&mut self, at: Stop, slot: u8, count: u16) {
        self.then(Step::Sell { at, slot, count });
    }

    /// The tab, the slot and the ware for which `price` is least among those that are
    /// sold `in_pieces` or in stacks.
    fn ware(&self, at: Stop, in_pieces: bool, price: impl Fn(&Ware) -> u64) -> Option<Offer> {
        let tabs = (0..).zip(&self.town.merchant(at).goods);
        let all = tabs.flat_map(|(tab, goods)| goods.iter().map(move |good| (tab, good)));
        let all = all.map(|(tab, (slot, ware))| ((tab, *slot), *ware));
        all.filter(|(_, ware)| ware.in_pieces == in_pieces && ware.most > 1)
            .min_by_key(|(_, ware)| price(ware))
    }

    /// The slots of the bag for whose item `wanted` holds.
    fn slots(&self, wanted: impl Fn(&InventoryItem) -> bool) -> Vec<u8> {
        let bag = self.book.items.range(BAG_START..);
        let bag = bag.filter(|(_, item)| wanted(item));
        bag.map(|(slot, _)| *slot).collect()
    }
}

/// A ware and where it is offered: the tab and the slot.
type Offer = ((u8, u8), Ware);

/// What a shopper does, part by part. Each is planned on the book as it is when the one
/// before it is over.
const PARTS: [fn(&mut Errand); 6] = [read, store, smith, open_warehouse, warehouse, read];

fn read(errand: &mut Errand) {
    errand.then(Step::Read);
}

/// Buys one and a whole stack, sells of both, buys them back, and tries what is refused.
fn store(errand: &mut Errand) {
    let at = Stop::Store;
    let Some((ware, Ware { most, .. })) = errand.ware(at, false, |ware| ware.price) else {
        return;
    };
    errand.go_to(at);
    errand.then(Step::OpenStorage(at));
    errand.then(Step::Talk(at, WAREHOUSE));
    errand.buy(at, ware, 1);
    errand.then(Step::Select(at));
    errand.then(Step::Talk(at, STORE));

    let one = errand.buy(at, ware, 1);
    let stack = errand.buy(at, ware, most);
    errand.buy(at, ware, 0);
    errand.buy(at, ware, most + 1);
    errand.buy(at, (ware.0, u8::MAX), 1);
    errand.buy(at, (u8::MAX, ware.1), 1);
    let dearest = |ware: &Ware| u64::MAX - ware.price * u64::from(ware.most);
    if let Some((dear, Ware { most, .. })) = errand.ware(at, false, dearest) {
        errand.buy(at, dear, most);
    }

    errand.sell(at, stack, most / 2);
    errand.sell(at, one, 1);
    errand.sell(at, one, 1);
    errand.sell(at, stack, 0);
    errand.sell(at, stack, most);
    errand.sell(at, stack, most + 1);
    errand.sell(at, WEAPON, 1);
    errand.sell(at, errand.book.size, 1);
    let town = errand.town;
    let has_no_price = |held: &InventoryItem| town.kind(held).is_ok_and(|k| k.sells_for.is_none());
    for slot in errand.slots(has_no_price) {
        errand.sell(at, slot, 1);
    }
    for index in [1, 0, 0] {
        errand.then(Step::BuyBack { at, index });
    }
    for _ in 0..3 {
        errand.then(Step::Close(at));
    }
}

/// Has one piece repaired and then all, fills the bag with weapons, tries what a full bag
/// refuses, and sells them all but one.
fn smith(errand: &mut Errand) {
    let at = Stop::Smith;
    errand.go_to(at);
    errand.then(Step::Select(at));
    errand.then(Step::Talk(at, STORE));
    let mut slots = errand.book.items.keys().copied();
    let worn_down = slots.find(|slot| errand.book.repair_of(errand.town, *slot).is_ok());
    let stack = errand.slots(|held| pieces(held) > 1).first().copied();
    let empty = errand.book.free().next();
    for slot in [worn_down, worn_down, stack, empty].into_iter().flatten() {
        errand.then(Step::Mend(slot));
    }
    errand.then(Step::MendAll);
    errand.then(Step::MendAll);

    if let Some((ware, Ware { item, most, .. })) = errand.ware(at, true, |ware| ware.price) {
        let one = errand.buy(at, ware, 1);
        errand.buy(at, ware, most + 1);
        errand.sell(at, one, 1);
        let mut free = errand.book.free().count() as u16;
        while free > most {
            errand.buy(at, ware, most);
            free -= most;
        }
        errand.buy(at, ware, free.saturating_sub(1));
        errand.buy(at, ware, 2);
        errand.buy(at, ware, 1);
        errand.buy(at, ware, 1);
        errand.then(Step::BuyBack { at, index: 0 });
        for slot in errand.slots(|held| held.ref_id == item).into_iter().skip(1) {
            errand.sell(at, slot, 1);
        }
        for index in [MOST_SOLD as u8, MOST_SOLD as u8 - 1, 0] {
            errand.then(Step::BuyBack { at, index });
        }
        for slot in errand.slots(|held| held.ref_id == item).into_iter().skip(1) {
            errand.sell(at, slot, 1);
        }
    }
    errand.then(Step::Close(at));
}

/// Tries the warehouse from too far away and with its menu closed, and has it opened.
fn open_warehouse(errand: &mut Errand) {
    let at = Stop::Warehouse;
    errand.then(Step::Walk(errand.home));
    errand.approach(at, IN_SIGHT);
    errand.then(Step::OpenStorage(at));
    errand.approach(at, errand.gap());
    errand.then(Step::PutGold(1));
    errand.then(Step::OpenStorage(at));
    errand.then(Step::PutGold(1));
    errand.then(Step::OpenStorage(at));
    errand.then(Step::Select(at));
    errand.then(Step::Talk(at, WAREHOUSE));
}

/// Puts a stack and a single piece in, moves them there, takes them out again, and does
/// the same with gold.
fn warehouse(errand: &mut Errand) {
    let stored = errand.book.storage.as_ref();
    let size = stored.map_or(0, |storage| storage.size);
    let is_free = |slot: &u8| stored.is_some_and(|s| !s.items.contains_key(slot));
    let free: Vec<u8> = (0..size).filter(is_free).collect();
    let town = errand.town;
    let is_kept = |held: &InventoryItem| town.kind(held).is_ok_and(|kind| kind.fee.is_some());
    let stack = errand.slots(|held| is_kept(held) && pieces(held) > 1);
    let piece = errand.slots(|held| is_kept(held) && pieces(held) == 1);
    let (stack, piece) = (stack.first().copied(), piece.first().copied());
    let not_kept = errand.slots(|held| !is_kept(held));
    let empty = errand.book.free().next();
    let (Some(stack), Some(piece), Some(empty), &[a, b, c, ..]) = (stack, piece, empty, &free[..])
    else {
        return;
    };
    let count = pieces(&errand.book.items[&stack]);

    let refused = [empty, WEAPON].into_iter().chain(not_kept);
    for from in [stack, piece].into_iter().chain(refused) {
        errand.then(Step::Put { from, to: a });
    }
    for (from, to, count) in [
        (a, c, 1),
        (a, c, 0),
        (a, c, count + 1),
        (a, a, count),
        (c, a, 1),
        (a, b, count),
        (b, c, count),
    ] {
        errand.then(Step::Shift { from, to, count });
    }
    for (from, to) in [(b, stack), (a, WEAPON), (a, stack), (c, stack)] {
        errand.then(Step::Take { from, to });
    }

    let gold = errand.book.gold;
    errand.then(Step::PutGold(0));
    errand.then(Step::PutGold(gold + 1));
    errand.then(Step::PutGold(gold));
    errand.then(Step::Put { from: stack, to: a });
    let stored = errand
        .book
        .storage
        .as_ref()
        .map_or(0, |storage| storage.gold);
    errand.then(Step::TakeGold(0));
    errand.then(Step::TakeGold(stored + 1));
    errand.then(Step::TakeGold(gold));
    errand.then(Step::Close(Stop::Warehouse));
}

/// The step that waits for its answers.
struct Running {
    step: Step,
    since: Instant,
    exchange: Exchange,
    /// The book when all of them came.
    after: Book,
}

/// A bot that goes shopping.
pub struct Shopper {
    town: Arc<Town>,
    number: usize,
    name: String,
    /// Where it sets out.
    home: Place,
    book: Book,
    /// What the server said at the start.
    first: Option<Book>,
    /// The next of [`PARTS`].
    part: usize,
    steps: VecDeque<Step>,
    running: Option<Running>,
    /// Nothing is asked before this.
    next: Option<Instant>,
    /// What went wrong and was not reported yet.
    wrong: Option<String>,
    /// Whether the book is not what the server has: until it is read, what comes in
    /// says nothing.
    lost: bool,
    failed: bool,
}

impl Shopper {
    /// A shopper who sets out from a spot of its own within the radius of the scene's
    /// centre.
    pub fn new(town: &Arc<Town>, scene: &Scene, number: usize, name: &str) -> Shopper {
        let mut rng = Rng::new(number as u64);
        let (region, x, y, z) = walk_target(&mut rng, None, scene);
        let (x, y, z) = (x.into(), y.into(), z.into());
        Shopper {
            town: Arc::clone(town),
            number,
            name: name.to_owned(),
            home: Place { region, x, y, z },
            book: Book::default(),
            first: None,
            part: 0,
            steps: VecDeque::new(),
            running: None,
            next: None,
            wrong: None,
            lost: true,
            failed: false,
        }
    }

    pub fn hear(&mut self, now: Instant, opcode: u16, body: &Bytes) {
        let of_another = opcode == MOVED && !body.starts_with(&self.book.uid.to_le_bytes());
        if !is_an_answer(opcode) || of_another || (self.lost && self.running.is_none()) {
            return;
        }
        if let Err(why) = self.take(now, opcode, body) {
            self.fail(now, why);
        }
    }

    /// Takes a packet as the answer that is due, or says what is wrong with it.
    fn take(&mut self, now: Instant, opcode: u16, body: &Bytes) -> Result<(), String> {
        let came = format!("{opcode:#06X} {}", hex(body));
        let Some(running) = &mut self.running else {
            return Err(format!("{came} came, and nothing was asked"));
        };
        let name = running.step.name();
        let due = running.exchange.answers.pop_front();
        let due = due.expect("a step without answers is over");
        if !due.fits(opcode, body) {
            return Err(format!("{name}: {came} came, not {due}"));
        }
        let learnt = running.after.learn(&self.town, opcode, body);
        learnt.map_err(|why| format!("{name}: {why}"))?;
        if !running.exchange.answers.is_empty() {
            return Ok(());
        }
        let Running {
            step,
            since,
            exchange,
            after,
        } = self.running.take().expect("found above");
        let mut went = self.town.went.lock().expect("went");
        let took = went.took.entry((name, exchange.refused)).or_default();
        took.push(now.duration_since(since));
        drop(went);
        self.next = Some(now + exchange.rest);
        let before = std::mem::replace(&mut self.book, after);
        if step == Step::Read {
            let known = !std::mem::take(&mut self.lost);
            if self.first.is_none() {
                self.home = self.book.at.unwrap_or(self.home);
                self.first = Some(self.book.clone());
            }
            if let Some(why) = known.then(|| before.differs_from(&self.book)).flatten() {
                return Err(format!("the bill: the server says {why}"));
            }
        }
        if self.part == PARTS.len() && self.steps.is_empty() && !self.failed {
            let bill = self.bill();
            self.town.went.lock().expect("went").bills.push(bill);
        }
        Ok(())
    }

    /// Something went wrong: what is left of this part is dropped and the book read anew.
    /// If it cannot even be read, the shopping is over.
    fn fail(&mut self, now: Instant, why: String) {
        self.town.went.lock().expect("went").wrong += 1;
        self.wrong = Some(format!("shops, {why}"));
        let running = self.running.take();
        if running.is_some_and(|running| running.step == Step::Read) {
            self.part = PARTS.len();
        }
        (self.lost, self.failed) = (true, true);
        self.next = Some(now + SETTLING);
        self.steps.clear();
        if self.part < PARTS.len() {
            self.steps.push_back(Step::Read);
        }
    }

    /// What came in and went out: it is what the server says, too.
    fn bill(&self) -> String {
        let has = |book: &Book| (book.gold, book.items.len());
        let (gold, things) = self.first.as_ref().map_or((0, 0), has);
        let (gold_now, things_now) = has(&self.book);
        let parts = self.book.bill.iter();
        let parts = parts.map(|(what, amount)| format!(" {amount:+} {what}"));
        let (name, parts) = (&self.name, parts.collect::<String>());
        format!(
            "bill of {name}: {gold} gold{parts} = {gold_now}; {things} things, now {things_now}"
        )
    }

    /// What the bot sends now. The shopping begins at `start`.
    pub fn act(&mut self, now: Instant, start: Option<Instant>) -> Result<Option<Frame>, String> {
        if let Some(running) = &self.running {
            let due = running.exchange.answers.front();
            if let Some(due) = due.filter(|_| now > running.since + PATIENCE) {
                let why = format!("{}: no {due} came", running.step.name());
                self.fail(now, why);
            }
        }
        if let Some(why) = self.wrong.take() {
            return Err(why);
        }
        let begun = start.is_some_and(|start| now >= start);
        if !begun || self.running.is_some() || self.next.is_some_and(|next| now < next) {
            return Ok(None);
        }
        let Some(step) = self.next_step() else {
            return Ok(None);
        };
        if step == Step::Read {
            if let Err(why) = self.come_anew() {
                self.part = PARTS.len();
                self.fail(now, why);
                return Ok(None);
            }
        }
        let mut after = self.book.clone();
        let mut exchange = step.play(&mut after, &self.town);
        let request = exchange.request.take();
        self.running = Some(Running {
            step,
            since: now,
            exchange,
            after,
        });
        Ok(request)
    }

    fn next_step(&mut self) -> Option<Step> {
        while self.steps.is_empty() {
            let part = PARTS.get(self.part)?;
            self.part += 1;
            let mut errand = Errand {
                town: &self.town,
                number: self.number,
                home: self.home,
                book: self.book.clone(),
                steps: VecDeque::new(),
            };
            part(&mut errand);
            self.steps = errand.steps;
        }
        self.steps.pop_front()
    }

    /// Has the server put the character where it sets out, and later where it stands,
    /// which sends all that it has.
    fn come_anew(&mut self) -> Result<(), String> {
        let admin = &self.town.admin;
        let players = ask(admin, "players")?;
        let mut players = players["players"].as_array().into_iter().flatten();
        let me = players.find(|player| player["name"].as_str() == Some(self.name.as_str()));
        let (uid, at) = me
            .and_then(whereabouts)
            .ok_or("the admin socket does not know the bot")?;
        let at = self.first.as_ref().map_or(self.home, |_| at);
        (self.book.uid, self.book.at) = (uid, Some(at));
        let Place { region, x, y, z } = at;
        let done = ask(admin, &format!("teleport {uid} {region} {x} {y} {z}"))?;
        let ok = done["ok"].as_bool() == Some(true);
        ok.then_some(()).ok_or(format!("teleport: {done}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POTION: u32 = 1;
    const SHIELD: u32 = 2;
    /// Neither a store nor the warehouse takes it.
    const TOKEN: u32 = 3;

    fn at(x: f64) -> Place {
        let (region, y, z) = (25000, 0.0, 900.0);
        Place { region, x, y, z }
    }

    /// A town in which a potion costs 10, 20 of them fit into a slot, and a shield 100.
    fn town() -> Arc<Town> {
        let potion = Kind {
            class: ItemClass::Expendable { tid3: 1, tid4: 1 },
            stack: 20,
            sells_for: Some(2),
            can_be_bought_back: true,
            fee: Some(1),
            durability: 0,
            repair: None,
        };
        let shield = Kind {
            class: ItemClass::Equipment,
            stack: 1,
            sells_for: Some(30),
            durability: 40,
            repair: Some(80),
            ..potion
        };
        let token = Kind {
            sells_for: None,
            fee: None,
            ..potion
        };
        let ware = |item, price, most, in_pieces| Ware {
            item,
            price,
            most,
            in_pieces,
        };
        let potions = BTreeMap::from([(0, ware(POTION, 10, 20, false))]);
        let shields = BTreeMap::from([(0, ware(SHIELD, 100, 5, true))]);
        let merchant = |uid, x, goods| Merchant {
            uid,
            at: at(x),
            goods,
        };
        Arc::new(Town {
            admin: String::new(),
            merchants: [
                merchant(1, 500.0, vec![potions]),
                merchant(2, 1000.0, vec![shields]),
                merchant(3, 1500.0, vec![]),
            ],
            kinds: HashMap::from([(POTION, potion), (SHIELD, shield), (TOKEN, token)]),
            went: Mutex::default(),
        })
    }

    /// A character with a worn down weapon, a token and room for six things more.
    fn book(town: &Town, gold: u64) -> Book {
        let mut weapon = town.fresh(SHIELD, WEAPON, 1);
        if let ItemTypeData::Equipment(gear) = &mut weapon.data {
            gear.durability = 30;
        }
        Book {
            uid: 9,
            at: Some(at(0.0)),
            speed: 50.0,
            gold,
            items: by_slot(vec![weapon, town.fresh(TOKEN, 13, 1)]),
            size: 20,
            ..Book::default()
        }
    }

    /// Stands at a merchant and talks to him.
    fn at_the(stop: Stop, town: &Town, gold: u64) -> Book {
        Book {
            at: Some(town.merchant(stop).at),
            selected: Some(stop),
            talking: true,
            ..book(town, gold)
        }
    }

    #[test]
    fn a_way_crosses_the_border_of_a_region() {
        let east = Place {
            region: 25001,
            ..at(20.0)
        };
        assert_eq!(way(at(1900.0), east), (40.0, 0.0));
    }

    #[test]
    fn weapons_fill_a_slot_each_and_potions_one() {
        let town = town();
        let mut smith = at_the(Stop::Smith, &town, 350);
        assert!(smith.buy(&town, Stop::Smith, (0, 0), 3).is_ok());
        assert_eq!((smith.gold, smith.free().next()), (50, Some(17)));
        let refused = smith.buy(&town, Stop::Smith, (0, 0), 1);
        assert_eq!(refused, Err(NOT_ENOUGH_GOLD));

        let mut store = at_the(Stop::Store, &town, 350);
        assert!(store.buy(&town, Stop::Store, (0, 0), 20).is_ok());
        assert_eq!((store.gold, store.free().next()), (150, Some(15)));
        assert_eq!(store.bill, BTreeMap::from([("bought", -200)]));
    }

    #[test]
    fn five_sold_things_can_be_bought_back() {
        let town = town();
        let mut book = at_the(Stop::Store, &town, 60);
        book.items.insert(14, town.fresh(POTION, 14, 20));
        for count in 1..=6 {
            assert!(book.sell(&town, Stop::Store, 14, count).is_err() == (count == 6));
        }
        assert_eq!(book.sold.iter().map(|sold| sold.1).sum::<u64>(), 30);
        book.items.insert(15, town.fresh(SHIELD, 15, 1));
        assert!(book.sell(&town, Stop::Store, 15, 1).is_ok());
        let refused = book.buy_back(&town, Stop::Store, 5);
        assert_eq!(refused, Err(NOT_SOLD));
        assert!(book.buy_back(&town, Stop::Store, 4).is_ok());
        assert_eq!(book.items[&15].ref_id, SHIELD);
    }

    #[test]
    fn a_stack_moves_whole_within_the_warehouse_and_fills_another() {
        let town = town();
        let mut book = at_the(Stop::Warehouse, &town, 0);
        let stacks = [(0, 15), (1, 12)].map(|(slot, count)| town.fresh(POTION, slot, count));
        book.storage = Some(Storage {
            gold: 0,
            items: by_slot(stacks.into()),
            size: 150,
        });
        assert_eq!(book.shift(&town, (0, 2), 5), Err(NOT_POSSIBLE));
        assert!(book.shift(&town, (0, 1), 15).is_ok());
        let counts = book
            .storage
            .map(|s| s.items.values().map(pieces).collect::<Vec<_>>());
        assert_eq!(counts, Some(vec![7, 20]));
    }

    /// Whatever the server can refuse for one of these reasons is tried in the parts.
    #[test]
    fn a_shopper_tries_each_refusal() {
        let town = town();
        let mut book = book(&town, 1000);
        let mut refused = Vec::new();
        for part in PARTS {
            let mut errand = Errand {
                town: &town,
                number: 0,
                home: at(0.0),
                book: book.clone(),
                steps: VecDeque::new(),
            };
            part(&mut errand);
            for step in errand.steps {
                refused.push(step.play(&mut book, &town).refused);
                if let Some(storage) = &mut book.storage {
                    storage.size = 150;
                }
            }
        }
        refused.sort_unstable();
        refused.dedup();
        let all = [
            0,
            TOO_MANY_AT_ONCE,
            NOTHING_TO_REPAIR,
            TOO_FAR,
            NOT_POSSIBLE,
            NO_SUCH_SLOT,
            NO_ROOM,
            NOTHING_THERE,
            NOT_ENOUGH_GOLD,
            TOO_MANY,
            MORE_THAN_A_STACK,
            NO_AMOUNT,
            NO_MENU,
            NOT_BOUGHT,
            WORN,
            NOT_STORED,
            NOT_SOLD,
            NOT_WORN_DOWN,
            NOT_TALKING,
            ALREADY_LOADED,
            NO_WAREHOUSE,
            NOT_REPAIRED,
        ];
        assert_eq!(refused, all);
        assert_eq!(book.storage.map(|s| (s.gold, s.items.len())), Some((0, 0)));
    }

    #[test]
    fn a_step_is_over_when_its_answers_came_and_a_wrong_one_is_named() {
        let (town, now) = (town(), Instant::now());
        let scene = Scene::parse(include_str!("../szenen/laden.toml")).expect("the scene");
        let mut shopper = Shopper::new(&town, &scene, 0, "schwarm001");
        let mut buys = |gold| {
            shopper.lost = false;
            shopper.book = at_the(Stop::Store, &town, 100);
            let (at, ware, count) = (Stop::Store, (0, 0), 1);
            shopper.steps = VecDeque::from([Step::Buy { at, ware, count }]);
            assert!(shopper.act(now, Some(now)).is_ok_and(|sent| sent.is_some()));
            let gold = CharacterPointsUpdate::Gold {
                amount: gold,
                display: 0,
            };
            let done = InventoryOperationResponse {
                result: 1,
                error: None,
                operation: Some(InventoryOperationResult::buy(0, 0, &[14], 1)),
            };
            for (opcode, body) in [frame(gold), frame(done)] {
                shopper.hear(now, opcode, &body);
            }
            (shopper.book.gold, shopper.act(now, None))
        };
        assert_eq!(buys(90), (90, Ok(None)));
        let (gold, wrong) = buys(95);
        assert_eq!(gold, 100);
        assert!(wrong.is_err_and(|why| why.starts_with("shops, buy: 0x304E")));
    }
}
