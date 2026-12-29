//! The trade between the towns. Hero and Kiro stand by two traders, of whom the
//! first sells silk for 100 and the second pays 200 for it. A third wants a quest done.

use std::collections::BTreeSet;

use bytes::Bytes;
use packets::agent::ingame::NoticeUpdate;
use packets::agent::inventory::{
    CargoBuyRequest, CargoSellRequest, InventoryOperationRequest, InventoryOperationResult,
    StoreBuyBackRequest, StoreBuyBackResponse, StoreBuyRequest, StoreSellRequest,
    BUYBACK_SLOT_NONE,
};
use packets::agent::job::{
    safe_trade, Job, JobProgress, JobProgressUpdate, SafeTradeUpdate, TradeStageUpdate,
};
use packets::agent::market::{
    GoodsPrice, GoodsPricesUpdate, GoodsRate, GoodsRatesRequest, GoodsRatesResponse,
};
use packets::agent::prelude::{
    CharacterPointsUpdate, CloseTalkRequest, CloseTalkResponse, SelectEntityRequest, TalkRequest,
};
use packets::agent::wait::WaitUpdate;
use packets::Packet;

use super::{npc, npc_row};
use crate::features::inventory::api::answer;
use crate::features::jobs::{earned, has_job, pot};
use crate::features::npc::special::{self, Period, Phase, Sale};
use crate::features::testing::transport::{add_transport, load, transport_is_out, SUITS};
use crate::features::testing::{
    character, enter, found_party, frames, on_store, row, send, shard, steps, unnumbered, wire,
};
use crate::outfit::SUIT_SLOT;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::{Character, Item};
use crate::talk::occupation;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{Player, SessionId, World};

type Frame = (u16, Vec<u8>);

const SELLER: u32 = 2010;
const BUYER: u32 = 2059;
const SMITH: u32 = 2003;
const FENCE: u32 = 2177;
/// Whoever sells to this trader or buys from it has done its quest.
const SPECIAL2: u32 = 2060;
const QUEST: &str = "QNO_TRADE_CH_SPECIAL2_1";

const SILK: u32 = 100;
const PEARL: u32 = 101;
const HERB: u32 = 102;

/// Where the traders sell the silk, the pearl and the herb.
const SILKS: u8 = 0;
const PEARLS: u8 = 1;
const HERBS: u8 = 2;

/// The second trader pays 200 % of the price of silk with 1000 pieces in stock, one
/// less for every two more, and from 190 to 210 %. It once paid for pearls.
const QUOTATIONS: &str = "\
    1\t1\t2059\t100\t2.0\t1.9\t2.1\t1000\t2\t1000\n\
    2\t0\t2059\t101\t2.0\t1.9\t2.1\t1000\t2\t1000";

/// `line` for each of `names`, which stands there for every `*`.
fn lines<const N: usize>(line: &str, names: [&str; N]) -> String {
    names.map(|name| line.replace('*', name)).join("\n")
}

fn refdata() -> RefData {
    let mut refdata = RefData::default();
    let npcs = [
        "CH_SPECIAL",
        "WC_SPECIAL",
        "CH_SMITH",
        "TD_THIEF_BUY",
        "CH_SPECIAL2",
    ];
    for (id, name) in [SELLER, BUYER, SMITH, FENCE, SPECIAL2]
        .into_iter()
        .zip(npcs)
    {
        let row = npc_row(id, &format!("NPC_{name}"), "xxx");
        refdata.add_characters(&row).unwrap();
        let place = format!("{id}\t25000\t980.0\t0.0\t1419.0\r\n");
        refdata.add_npcs(&place).unwrap();
    }
    for (id, name, tid) in [
        ("100", "SILK", ["3", "8", "1"]),
        ("101", "PEARL", ["3", "8", "2"]),
        ("102", "HERB", ["3", "1", "1"]),
    ] {
        let is = [(1, id), (2, name), (9, "3"), (10, tid[0]), (11, tid[1])];
        let has = [(12, tid[2]), (17, "1"), (26, "100"), (31, "50"), (57, "50")];
        refdata.add_items(&row(161, &[is, has].concat())).unwrap();
    }
    let goods = ["SILK", "PEARL", "HERB"];
    let stores = [
        &lines("1\t15\t1\tGROUP_*\tNPC_*", npcs),
        &lines("1\t15\tGROUP_*\tSTORE", npcs),
        "1\t15\tSTORE\tPAGE",
        "1\t15\t1\tTAB\tPAGE\tSN_TAB",
        "1\t15\tTAB\tOF_SILK\t0\n1\t15\tTAB\tOF_PEARL\t1\n1\t15\tTAB\tOF_HERB\t2",
        &lines("1\t15\tOF_*\t*\t0\t0\t0", goods),
        &lines("1\t15\tOF_*\t1\t0\t100", goods),
    ];
    refdata.add_shops(stores).unwrap();
    refdata.add_quotations(QUOTATIONS).unwrap();
    add_transport(&mut refdata, "2");
    refdata
}

struct Town {
    world: World,
    hero: (SessionId, u32),
    kiro: (SessionId, u32),
    rin: (SessionId, u32),
    /// Hero's transport.
    transport: u32,
}

impl Town {
    /// Hero at level 20 and with 1000 gold has a transport with two slots, and Kiro one
    /// with silk. Both are traders. Rin has nothing. The server gives no quest and no sale goes
    /// on, as whoever tests them says so.
    fn new() -> Town {
        Town::with(refdata())
    }

    /// [`Town::new`] with the data `refdata`.
    fn with(refdata: RefData) -> Town {
        let hero = Character {
            level: 20,
            gold: 1000,
            equipment: vec![Item::one(SUIT_SLOT, SUITS[0])],
            ..character("Hero", 969.0, 1419.0)
        };
        let kiro = Character {
            equipment: hero.equipment.clone(),
            ..character("Kiro", 969.0, 1419.0)
        };
        let rin = character("Rin", 969.0, 1419.0);
        let (mut world, cast) = shard(refdata, stand_in, vec![hero, kiro, rin]);
        world.state_mut::<Sale>().periods.clear();
        let (hero, kiro, rin) = (cast[0], cast[1], cast[2]);
        transport_is_out(&mut world, kiro, vec![silk(0, 1)]);
        let transport = transport_is_out(&mut world, hero, vec![]);
        frames(&mut world, kiro.0);
        Town {
            world,
            hero,
            kiro,
            rin,
            transport,
        }
    }

    fn ask(&mut self, request: impl Into<Packet>) -> Vec<Frame> {
        send(&mut self.world, self.hero.0, request);
        frames(&mut self.world, self.hero.0)
    }

    /// Hero opens the trade with the NPC of the model `trader`.
    fn open(&mut self, trader: u32) -> Vec<Frame> {
        let unique_id = npc(&self.world, trader);
        self.ask(SelectEntityRequest { unique_id });
        self.ask(TalkRequest {
            unique_id,
            talk_flag: 12,
        })
    }

    /// Hero ends his talk with the trader of the model `trader`, and what he is told before its
    /// answer.
    fn close(&mut self, trader: u32) -> Vec<Frame> {
        let unique_id = npc(&self.world, trader);
        let mut told = self.ask(CloseTalkRequest { unique_id });
        assert_eq!(told.pop(), Some(wire(CloseTalkResponse::Success)));
        told
    }

    fn quests(&mut self) -> &mut Quests {
        self.world.state_mut::<Quests>()
    }

    /// This server gives the quest `quest`.
    fn give(&mut self, quest: &str) {
        self.quests().given.insert(quest.to_owned());
    }

    /// This server gives the quest `quest`, and Hero did it.
    fn finish(&mut self, quest: &str) {
        self.give(quest);
        self.quests().done.insert(quest.to_owned());
    }

    /// Hero deals with the trader of the model `trader`, and what he is told as he leaves it.
    fn leave(&mut self, trader: u32) -> Vec<Frame> {
        self.open(trader);
        let unique_id = npc(&self.world, trader);
        let mut told = self.ask(CloseTalkRequest { unique_id });
        assert_eq!(told.pop(), Some(wire(CloseTalkResponse::Success)));
        told
    }

    /// Hero is a trader by his job too, and has not learnt anything in it.
    fn has_job(&mut self, job: Job) {
        let uid = self.hero.1;
        self.world.act(|world| has_job(world, uid, job, NEW));
        frames(&mut self.world, self.hero.0);
    }

    /// What Hero is told in the next step.
    fn step(&mut self) -> Vec<Frame> {
        self.world.step();
        frames(&mut self.world, self.hero.0)
    }

    fn buy(&mut self, trader: u32, slot: u8, quantity: u16) -> Vec<Frame> {
        let request = CargoBuyRequest {
            cos_unique_id: self.transport,
            tab: 0,
            slot,
            quantity,
            npc_unique_id: npc(&self.world, trader),
        };
        self.ask(InventoryOperationRequest::BuyIntoPet(request))
    }

    fn sell(&mut self, trader: u32, slot: u8, quantity: u16) -> Vec<Frame> {
        let request = CargoSellRequest {
            cos_unique_id: self.transport,
            slot,
            quantity,
            npc_unique_id: npc(&self.world, trader),
        };
        self.ask(InventoryOperationRequest::SellFromPet(request))
    }

    /// What Hero is told when he sold `quantity` of slot 0, and has `gold` then.
    fn sold(&self, quantity: u16, gold: u64) -> [Frame; 2] {
        let sold = InventoryOperationResult::SellFromPet {
            cos_unique_id: self.transport,
            slot: 0,
            quantity,
            npc_unique_id: npc(&self.world, BUYER),
            number: BUYBACK_SLOT_NONE,
        };
        [has(gold), wire(answer(Ok(sold)))]
    }

    fn hero(&mut self) -> &mut Character {
        &mut self.world.player_mut(self.hero.1).unwrap().character
    }

    fn cargo(&mut self) -> &mut Vec<Item> {
        self.world.cargo_mut(self.hero.1).unwrap()
    }

    fn load(&mut self, goods: &[Item]) {
        load(&mut self.world, self.hero.1, goods);
    }

    /// Hero's transport stands so far from him.
    fn stands(&mut self, away: f32) {
        let x = self.hero().position.x + away;
        let transport = self.world.companion_mut(self.transport).unwrap();
        transport.position.x = x;
    }

    fn wear(&mut self, suit: u32) {
        self.hero().equipment = vec![Item::one(SUIT_SLOT, suit)];
    }
}

/// What the quests say in place of the module that has them: which of them this server gives,
/// and which of those Hero did. A test makes the server give them and Hero do them.
#[derive(Default)]
struct Quests {
    given: BTreeSet<String>,
    done: BTreeSet<String>,
}

fn to_do(world: &World, _: u32, quest: &str) -> bool {
    let quests = world.state::<Quests>();
    quests.given.contains(quest) && !quests.done.contains(quest)
}

fn stand_in(r: &mut Registrar) {
    r.state::<Quests>();
    r.quest_to_do(to_do);
}

/// Silk that Hero bought, whose id in the store is 1.
fn silk(slot: u8, count: u16) -> Item {
    let bought_by = 1;
    Item {
        bought_by,
        ..Item::new(slot, SILK, count)
    }
}

/// Pearls that Hero bought, which are goods of the special sale.
fn pearl(slot: u8, count: u16) -> Item {
    let bought_by = 1;
    Item {
        bought_by,
        ..Item::new(slot, PEARL, count)
    }
}

fn has(amount: u64) -> Frame {
    wire(CharacterPointsUpdate::Gold { amount, display: 0 })
}

/// What a trader pays for silk now.
fn pays(price: u32) -> Frame {
    let prices = vec![GoodsPrice { item: SILK, price }];
    wire(GoodsPricesUpdate { prices })
}

/// So many stars have the goods now.
fn weigh(stage: u8) -> Frame {
    wire(TradeStageUpdate { stage })
}

/// The safe trade is over, or there is none.
fn unsafe_now(why: u8) -> Frame {
    wire(SafeTradeUpdate::Off { why })
}

const NEW: JobProgress = JobProgress {
    level: 1,
    experience: 0,
};

/// Who was [`NEW`] at `job` has so much experience now.
fn learnt(job: Job, experience: u32) -> Frame {
    wire(JobProgressUpdate {
        job: job as u8,
        progress: JobProgress { experience, ..NEW },
    })
}

fn refused(code: u16) -> [Frame; 1] {
    [wire(answer(Err(code)))]
}

/// Silk is bought in one town and sold in the other. What is sold there lowers what
/// the next piece brings, and whoever has goods and sees the trader hears of it. Who
/// comes with an empty transport does not hear the prices.
#[test]
fn silk_goes_from_one_town_to_the_other() {
    let mut town = Town::new();
    let agreed = [(0xB046, vec![1, 12, 0])];
    assert_eq!(town.open(SELLER), agreed);
    steps(&mut town.world, 1);
    let bought = InventoryOperationResult::BuyIntoPet {
        cos_unique_id: town.transport,
        tab: 0,
        slot: SILKS,
        destinations: vec![0],
        quantity: 10,
    };
    let bought = [has(0), wire(answer(Ok(bought)))];
    assert_eq!(town.buy(SELLER, SILKS, 10), bought);
    assert_eq!(unnumbered(town.cargo()), [silk(0, 10)]);

    assert_eq!(town.open(BUYER), agreed);
    steps(&mut town.world, 1);
    assert_eq!(frames(&mut town.world, town.hero.0), [weigh(1), pays(200)]);
    let [gold, sold] = town.sold(4, 800);
    assert_eq!(town.sell(BUYER, 0, 4), [pays(198), gold, sold]);
    let [gold, sold] = town.sold(6, 800 + 6 * 198);
    assert_eq!(town.sell(BUYER, 0, 6), [pays(195), gold, sold]);
    let kiro = frames(&mut town.world, town.kiro.0);
    assert_eq!(kiro, [weigh(1), pays(198), pays(195)]);
    assert!(town.cargo().is_empty());

    // Nothing of it can be bought back.
    let npc_unique_id = npc(&town.world, BUYER);
    let back = StoreBuyBackRequest {
        npc_unique_id,
        index: 0,
    };
    let not_in_the_list = StoreBuyBackResponse {
        result: 2,
        error: Some(0x18D3),
    };
    assert_eq!(town.ask(back), [wire(not_in_the_list)]);

    town.hero().bag = vec![silk(13, 4)];
    town.ask(InventoryOperationRequest::Sell(StoreSellRequest {
        slot: 13,
        quantity: 4,
        npc_unique_id,
    }));
    assert_eq!(town.hero().gold, 800 + 6 * 198 + 4 * 195);
}

/// 4 silks bring 400 more than they cost. Of that a trader learns 8 tenths while its pet
/// carries little and 5 when it carries more, and a thief 4. A trader earns a tenth of what it
/// is paid, and a thief what it learns. A tenth of the pay is in the pot of a guild then. Pearls
/// bring less there than they cost.
#[test]
fn a_sale_teaches_by_what_it_earns() {
    for (job, suit, more, experience, earnings) in [
        (Job::Trader, SUITS[0], 1, 320, 80),
        (Job::Trader, SUITS[0], 200, 200, 80),
        (Job::Thief, SUITS[1], 1, 160, 160),
    ] {
        let mut town = Town::new();
        let hero = town.hero.0;
        town.has_job(job);
        town.wear(suit);
        town.open(BUYER);
        steps(&mut town.world, 1);
        town.load(&[silk(0, 4), silk(1, more)]);
        frames(&mut town.world, hero);
        let learnt = learnt(job, experience);
        let hears = |told: Vec<Frame>| {
            let of_safety = unsafe_now(safe_trade::NONE);
            let told = told.into_iter().filter(|frame| *frame != of_safety);
            told.collect::<Vec<_>>()
        };
        let [gold, sold] = town.sold(4, 1000 + 800);
        assert_eq!(
            hears(town.sell(BUYER, 0, 4)),
            [pays(198), gold, learnt, sold]
        );

        let pearls = Item::new(0, PEARL, 4);
        let bought_by = 1;
        town.load(&[Item {
            bought_by,
            ..pearls
        }]);
        assert_eq!(hears(town.sell(BUYER, 0, 4)), town.sold(4, 1800 + 200));
        assert_eq!(earned(&town.world, town.hero.1), earnings);
        let guild = if job == Job::Trader { Job::Hunter } else { job };
        assert_eq!(pot(&town.world, guild), 80);
    }
}

/// Hero sells silk for 800, which is 400 more than it cost, and he and his party get so much of
/// it each and learn so much by it. Whoever is dead or too far away gets nothing.
#[test]
fn a_party_shares_what_a_sale_brings() {
    use Job::{Hunter, Thief, Trader};

    let two_thieves = [(420, 84), (420, 84), (0, 0)];
    let cases: [([Job; 3], fn(&mut Player), [(u64, u32); 3]); 5] = [
        (
            [Trader, Trader, Hunter],
            |_| {},
            [(736, 336), (0, 0), (88, 84)],
        ),
        (
            [Trader, Hunter, Hunter],
            |_| {},
            [(666, 320), (70, 70), (70, 70)],
        ),
        ([Thief, Thief, Thief], |_| {}, [(293, 58); 3]),
        ([Thief, Thief, Thief], |rin| rin.dead = true, two_thieves),
        (
            [Thief, Thief, Thief],
            |rin| rin.character.position.z -= 1001.0,
            two_thieves,
        ),
    ];
    for (jobs, but, shares) in cases {
        let mut town = Town::new();
        let party = [town.hero, town.kiro, town.rin];
        for ((_, uid), job) in party.into_iter().zip(jobs) {
            town.world.act(|world| has_job(world, uid, job, NEW));
            let character = &mut town.world.player_mut(uid).unwrap().character;
            character.gold = 0;
            character.equipment = vec![Item::one(SUIT_SLOT, SUITS[job as usize - 1])];
        }
        found_party(&mut town.world, &party, 0);
        but(town.world.player_mut(town.rin.1).unwrap());
        town.load(&[silk(0, 4)]);
        town.open(BUYER);
        steps(&mut town.world, 1);
        for (session, _) in party {
            frames(&mut town.world, session);
        }

        let hero = town.sell(BUYER, 0, 4);
        let [kiro, rin] = [town.kiro, town.rin].map(|(who, _)| frames(&mut town.world, who));
        for ((told, job), (gold, experience)) in [hero, kiro, rin].iter().zip(jobs).zip(shares) {
            let of_shares = |frame: &&Frame| [0x304E, 0x30E6].contains(&frame.0);
            let told: Vec<Frame> = told.iter().filter(of_shares).cloned().collect();
            match gold {
                0 => assert!(told.is_empty()),
                _ => assert_eq!(told, [has(gold), learnt(job, experience)]),
            }
        }
    }
}

/// A trader with goods of one star has a safe trade from the end of its talk with a trader of
/// the towns on, and until it sells some of them. The eighth of a day is the last.
#[test]
fn a_trader_has_a_few_safe_trades_a_day() {
    let mut town = Town::new();
    town.has_job(Job::Trader);
    let none = unsafe_now(safe_trade::NONE);
    assert_eq!(town.leave(BUYER), [none.clone()]);
    assert!(town.step().is_empty());

    town.load(&[silk(0, 9)]);
    assert_eq!(town.step(), [weigh(1)]);
    let safe = |why, count| {
        let most = 8;
        wire(SafeTradeUpdate::On { why, count, most })
    };
    for count in 1..=8 {
        assert_eq!(town.leave(BUYER), [safe(safe_trade::BEGINS, count)]);
        if count == 1 {
            assert_eq!(town.leave(BUYER), [safe(safe_trade::BEGINS, 1)]);
        }
        town.open(BUYER);
        assert!(town.sell(BUYER, 0, 1).contains(&none));
        town.step();
    }
    assert_eq!(town.leave(BUYER), [unsafe_now(safe_trade::NO_MORE_TODAY)]);
    assert!(town.leave(SMITH).is_empty());

    // The answer to the selection counts them too: 8 a day, and 8 today.
    let unique_id = npc(&town.world, BUYER);
    let told = town.ask(SelectEntityRequest { unique_id });
    let [(0xB045, answer)] = &told[..] else {
        panic!("one answer");
    };
    assert!(answer.ends_with(&[0, 8, 8]));
}

/// Special goods are no safe trade: with some on its transport a trader has none from the end of
/// its talk on, and one that it has ends when it picks some up [F OpenVSRO, e404152d5].
#[test]
fn special_goods_are_no_safe_trade() {
    let mut town = Town::new();
    town.has_job(Job::Trader);
    let none = unsafe_now(safe_trade::NONE);
    town.load(&[silk(0, 1), pearl(1, 1)]);
    assert_eq!(town.step(), [weigh(1)]);
    assert_eq!(town.leave(BUYER), [none.clone()]);
    town.load(&[silk(0, 1)]);
    town.step();
    let begins = wire(SafeTradeUpdate::On {
        why: safe_trade::BEGINS,
        count: 1,
        most: 8,
    });
    assert_eq!(town.leave(BUYER), [begins]);
    town.load(&[silk(0, 1), pearl(1, 1)]);
    let mut told = town.step();
    told.retain(|(opcode, _)| *opcode == 0x34D5);
    assert_eq!(told, [none]);
}

/// More goods than one star allows end a safe trade, and so does none at all.
#[test]
fn a_safe_trade_is_one_with_little_on_the_pet() {
    let mut town = Town::new();
    town.has_job(Job::Trader);
    let none = unsafe_now(safe_trade::NONE);
    for (goods, stage) in [(vec![silk(0, 1), silk(1, 200)], 2), (vec![], 0)] {
        town.load(&[silk(0, 1)]);
        assert_eq!(town.step(), [weigh(1)]);
        assert_ne!(town.leave(BUYER), [none.clone()]);
        town.step();
        town.load(&goods);
        assert_eq!(town.step(), [weigh(stage), none.clone()]);
        town.load(&[]);
        town.step();
    }
}

/// The menu of a trader keeps a character in its place only if the trader has rates.
#[test]
fn a_trader_without_rates_opens_no_menu() {
    let mut town = Town::new();
    town.open(SELLER);
    assert_eq!(occupation(&town.world, town.hero.1), 0);
    town.open(BUYER);
    assert_eq!(occupation(&town.world, town.hero.1), 6);
}

/// The first of the reasons counts [F OpenVSRO, e404152d5].
#[test]
fn a_buy_of_goods_is_refused_for_the_first_of_its_reasons() {
    let mut town = Town::new();
    town.open(SELLER);
    town.hero().equipment.clear();
    town.hero().level = 19;
    town.hero().gold = 99;
    town.stands(1001.0);
    town.load(&[silk(0, 1), silk(1, 1)]);
    assert_eq!(town.buy(SELLER, PEARLS, 0), refused(0x1829));
    assert_eq!(town.buy(SELLER, HERBS, 51), refused(0x180B));
    assert_eq!(town.buy(SELLER, PEARLS, 51), refused(0x1860));
    town.wear(SUITS[1]);
    assert_eq!(town.buy(SELLER, PEARLS, 51), refused(0x1860));
    town.wear(SUITS[0]);
    assert_eq!(town.buy(SELLER, PEARLS, 51), refused(0x184E));
    town.hero().level = 20;
    assert_eq!(town.buy(SELLER, PEARLS, 51), refused(0x18AF));
    assert_eq!(town.buy(SELLER, SILKS, 51), refused(0x1865));
    town.stands(1000.0);
    assert_eq!(town.buy(SELLER, SILKS, 51), refused(0x1815));
    assert_eq!(town.buy(SELLER, SILKS, 1), refused(0x1807));
    town.cargo().pop();
    assert_eq!(town.buy(SELLER, SILKS, 1), refused(0x180F));
}

/// The first of the reasons counts [F OpenVSRO, e404152d5].
#[test]
fn a_sale_of_goods_is_refused_for_the_first_of_its_reasons() {
    let mut town = Town::new();
    town.open(SMITH);
    town.hero().equipment.clear();
    town.stands(1001.0);
    assert_eq!(town.sell(SMITH, 0, 0), refused(0x1829));
    assert_eq!(town.sell(SMITH, 0, 51), refused(0x1809));
    town.load(&[Item::new(0, SILK, 10)]);
    assert_eq!(town.sell(SMITH, 0, 51), refused(5));
    town.wear(SUITS[2]);
    assert_eq!(town.sell(SMITH, 0, 51), refused(5));
    town.wear(SUITS[1]);
    assert_eq!(town.sell(SMITH, 0, 51), refused(0x1845));
    town.open(BUYER);
    for suit in [SUITS[1], SUITS[0]] {
        town.wear(suit);
        assert_eq!(town.sell(BUYER, 0, 51), refused(0x1868));
    }
    town.load(&[silk(0, 10)]);
    assert_eq!(town.sell(BUYER, 0, 51), refused(0x1865));
    town.stands(1000.0);
    assert_eq!(town.sell(BUYER, 0, 51), refused(0x1815));
    assert_eq!(town.sell(BUYER, 0, 11), refused(0x1814));
}

/// Who buys robbed goods pays 75 % of the price of each, whoever bought it, but takes none
/// from a hunter [F OpenVSRO, e404152d5].
#[test]
fn a_fence_takes_goods_whoever_bought_them() {
    let mut town = Town::new();
    town.open(FENCE);
    let robbed = (SUITS[1], Item::new(0, SILK, 4), 1225);
    let own = (SUITS[0], silk(0, 4), 1450);
    for (suit, good, gold) in [robbed, own] {
        town.wear(suit);
        town.load(&[good]);
        assert_eq!(town.sell(FENCE, 0, 3)[0], has(gold));
    }
    town.wear(SUITS[2]);
    assert_eq!(town.sell(FENCE, 0, 1), refused(5));
}

/// Goods go into no bag of a character, and a trader takes nothing else.
#[test]
fn goods_and_other_things_keep_apart() {
    let mut town = Town::new();
    town.open(SELLER);
    let npc_unique_id = npc(&town.world, SELLER);
    let silk = town.ask(InventoryOperationRequest::Buy(StoreBuyRequest {
        tab: 0,
        slot: SILKS,
        quantity: 1,
        npc_unique_id,
    }));
    assert_eq!(silk, refused(0x180B));
    town.hero().bag = vec![Item::one(13, HERB)];
    let herb = town.ask(InventoryOperationRequest::Sell(StoreSellRequest {
        slot: 13,
        quantity: 1,
        npc_unique_id,
    }));
    assert_eq!(herb, refused(0x1845));
}

/// Every ten minutes the stock shrinks by a step, so the rate rises, and who has
/// goods and sees the trader hears of it. The stock outlasts the server. Anybody may
/// ask for the rates, wherever it is.
#[test]
fn a_stock_shrinks_with_time_and_outlasts_the_server() {
    let mut town = Town::new();
    town.load(&[silk(0, 10)]);
    town.open(BUYER);
    town.sell(BUYER, 0, 10);
    frames(&mut town.world, town.kiro.0);
    let rates = |world: &mut World, session, trader| {
        send(world, session, GoodsRatesRequest { trader });
        frames(world, session)
    };
    let rate = |percent| {
        let item = SILK;
        let rates = vec![GoodsRate { item, percent }];
        [wire(GoodsRatesResponse { rates })]
    };
    let (hero, _) = town.hero;
    assert_eq!(rates(&mut town.world, hero, BUYER), rate(195));
    let none = wire(GoodsRatesResponse { rates: vec![] });
    assert_eq!(rates(&mut town.world, hero, SELLER), [none]);

    steps(&mut town.world, 10 * 60 * STEPS_PER_SECOND);
    let mut heard = frames(&mut town.world, town.kiro.0);
    heard.retain(|(opcode, _)| *opcode == 0x30E0);
    assert_eq!(heard, [pays(196)]);
    let mut world = on_store(town.world.take_store(), refdata(), |_| {});
    let (hero, _) = enter(&mut world, "Hero");
    frames(&mut world, hero);
    assert_eq!(rates(&mut world, hero, BUYER), rate(196));
}

/// The trader of the sale asks for its quest before anything else of the goods, and for all
/// goods. Of the goods of the sale the sale comes next, and then the distance of the transport
/// [F OpenVSRO, e404152d5].
#[test]
fn a_buy_of_special_goods_is_refused_for_the_first_of_its_reasons() {
    let mut town = Town::new();
    town.give(QUEST);
    town.open(SPECIAL2);
    town.stands(1001.0);
    assert_eq!(town.buy(SPECIAL2, SILKS, 1), refused(0x18B0));
    assert_eq!(town.buy(SPECIAL2, PEARLS, 1), refused(0x18B0));
    town.finish(QUEST);
    assert_eq!(town.buy(SPECIAL2, SILKS, 1), refused(0x1865));
    assert_eq!(town.buy(SPECIAL2, PEARLS, 1), refused(0x18AF));
    special::began(&mut town.world, 10);
    assert_eq!(town.buy(SPECIAL2, PEARLS, 1), refused(0x18AF));
    special::began(&mut town.world, 40);
    assert_eq!(town.buy(SPECIAL2, PEARLS, 1), refused(0x1865));
}

/// A quest that this server does not give holds nobody up, so a trader that asks for one deals
/// with everybody until it is given.
#[test]
fn a_quest_that_the_server_does_not_give_holds_nobody_up() {
    let mut town = Town::new();
    town.open(SPECIAL2);
    town.stands(1001.0);
    assert_eq!(town.buy(SPECIAL2, SILKS, 1), refused(0x1865));
    town.give(QUEST);
    assert_eq!(town.buy(SPECIAL2, SILKS, 1), refused(0x18B0));
}

/// A trader of the sale takes goods from none who did not do its quest [F OpenVSRO, e404152d5].
#[test]
fn goods_are_sold_to_a_trader_of_the_sale_once_its_quest_is_done() {
    let mut town = Town::new();
    town.give(QUEST);
    town.open(SPECIAL2);
    town.load(&[silk(0, 4)]);
    assert_eq!(town.sell(SPECIAL2, 0, 4), refused(0x18B0));
    town.finish(QUEST);
    town.sell(SPECIAL2, 0, 4);
    assert!(town.cargo().is_empty());
}

/// Who bought goods of the sale may buy more in the same talk, and waits ten minutes from its
/// end for the next. The sale is asked before the lock, and the distance after it
/// [F OpenVSRO, e404152d5].
#[test]
fn who_bought_in_the_sale_waits_ten_minutes_from_the_end_of_its_talk() {
    let quotations = format!("{QUOTATIONS}\n3\t1\t{SPECIAL2}\t100\t2.0\t1.9\t2.1\t1000\t2\t1000");
    let mut refdata = refdata();
    refdata.add_quotations(&quotations).unwrap();
    let mut town = Town::with(refdata);
    town.finish(QUEST);
    special::began(&mut town.world, 40);
    town.open(SPECIAL2);
    town.buy(SPECIAL2, PEARLS, 1);
    town.buy(SPECIAL2, PEARLS, 1);
    assert_eq!((town.hero().gold, town.cargo().len()), (800, 2));
    let lock = wire(WaitUpdate::SpecialTrade { seconds: 600 });
    assert_eq!(town.close(SPECIAL2), [lock]);
    town.open(SPECIAL2);
    assert_eq!(town.buy(SPECIAL2, PEARLS, 1), refused(0x18D1));
    special::began(&mut town.world, 90);
    assert_eq!(town.buy(SPECIAL2, PEARLS, 1), refused(0x18AF));
    special::began(&mut town.world, 40);
    steps(&mut town.world, 10 * 60 * STEPS_PER_SECOND - 1);
    frames(&mut town.world, town.hero.0);
    town.stands(1001.0);
    assert_eq!(town.buy(SPECIAL2, PEARLS, 1), refused(0x18D1));
    steps(&mut town.world, 1);
    frames(&mut town.world, town.hero.0);
    town.stands(1001.0);
    assert_eq!(town.buy(SPECIAL2, PEARLS, 1), refused(0x1865));
}

/// A trader that has no rates opens no menu, so its talk ends without a word to the modules.
/// The lock then begins with the next trade [F OpenVSRO, e404152d5]. And the talk that opens
/// it says whether the sale is on.
#[test]
fn the_lock_begins_with_the_next_trade_if_the_talk_did_not_end_it() {
    let mut town = Town::new();
    town.finish(QUEST);
    assert_eq!(town.open(SPECIAL2), [(0xB046, vec![1, 12, 0])]);
    special::began(&mut town.world, 40);
    assert_eq!(town.open(SPECIAL2), [(0xB046, vec![1, 12, 1])]);
    town.buy(SPECIAL2, PEARLS, 1);
    town.close(SPECIAL2);
    town.buy(SPECIAL2, PEARLS, 1);
    assert_eq!(town.hero().gold, 800);
    let lock = wire(WaitUpdate::SpecialTrade { seconds: 600 });
    assert!(town.open(SPECIAL2).contains(&lock));
    assert_eq!(town.buy(SPECIAL2, PEARLS, 1), refused(0x18D1));
}

/// A character that comes into the game while its lock goes on hears for how long still.
#[test]
fn who_comes_into_the_game_in_its_lock_hears_for_how_long_it_lasts() {
    let mut town = Town::new();
    town.finish(QUEST);
    special::began(&mut town.world, 40);
    town.open(SPECIAL2);
    town.buy(SPECIAL2, PEARLS, 1);
    town.open(SPECIAL2);
    steps(&mut town.world, 2 * STEPS_PER_SECOND);
    let uid = town.hero.1;
    town.world.act(|world| world.entered(uid));
    let mut heard = frames(&mut town.world, town.hero.0);
    heard.retain(|(opcode, _)| *opcode == 0x320C);
    assert_eq!(heard, [wire(WaitUpdate::SpecialTrade { seconds: 598 })]);
}

/// A period of the sale is only announced for half an hour, and then goods are sold until it is
/// over. One that begins before midnight goes on after it.
#[test]
fn the_sale_goes_through_its_periods_every_day() {
    let period = |start: u32| Period {
        start,
        length: 3600,
    };
    let sale = Sale {
        periods: vec![period(12 * 3600), period(23 * 3600 + 30 * 60)],
    };
    let at = |day: u64, hour: u64, minute: u64| (day * 24 + hour) * 3600 + minute * 60;
    for (when, phase) in [
        (at(5, 11, 59), Phase::Closed),
        (at(5, 12, 0), Phase::Ready),
        (at(5, 12, 29), Phase::Ready),
        (at(5, 12, 30), Phase::Selling),
        (at(5, 12, 59), Phase::Selling),
        (at(5, 13, 0), Phase::Closed),
        (at(5, 23, 59), Phase::Ready),
        (at(6, 0, 0), Phase::Selling),
        (at(6, 0, 29), Phase::Selling),
        (at(6, 0, 30), Phase::Closed),
    ] {
        assert_eq!(sale.phase(when), phase, "at {when}");
    }
}

/// Everybody in the game hears that a period of the sale begins, that the goods are on sale 30
/// minutes later, and that the sale is over [F OpenVSRO, e404152d5].
#[test]
fn everybody_hears_of_the_sale_when_it_begins_opens_and_ends() {
    let mut town = Town::new();
    steps(&mut town.world, STEPS_PER_SECOND);
    for (minutes, code) in [(10, 0x0C08), (40, 0x0C09), (90, 0x0C0A)] {
        special::began(&mut town.world, minutes);
        steps(&mut town.world, STEPS_PER_SECOND);
        let told = wire(NoticeUpdate::Raw {
            code,
            tail: Bytes::new(),
        });
        for session in [town.hero.0, town.kiro.0, town.rin.0] {
            let mut heard = frames(&mut town.world, session);
            heard.retain(|(opcode, _)| *opcode == 0x300C);
            assert_eq!(heard, [told.clone()]);
        }
    }
}
