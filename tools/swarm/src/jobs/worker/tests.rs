use packets::agent::ingame::MovementResponse;
use packets::agent::inventory::InventoryOperationResponse;
use serde_json::{json, Value};

use super::super::tests::{rules, world};
use super::super::way::Point;
use super::*;
use crate::accounts::from_fixture;

/// The unique ids of a trader, a thief and a hunter, and of the animals.
const TRADER: u32 = 7;
const THIEF: u32 = 8;
const HUNTER: u32 = 9;
const CAMEL: u32 = 70;
const HORSE: u32 = 80;

fn jobs() -> Arc<Jobs> {
    let npc = |uid: u32, model: u32, region: u16, x: i32, z: i32| json!({"uid": uid, "ref": model, "region": region, "x": x, "y": 0, "z": z});
    let npcs = json!({"npcs": [
        npc(64, 2010, 25000, 100, 200),
        npc(50, 2059, 25005, 100, 200),
        npc(20, 2119, 25000, 900, 200),
        npc(21, 2120, 25005, 100, 990),
        npc(30, 2177, 25010, 500, 500),
    ]});
    let jobs = Jobs::new(&rules());
    jobs.finds(|_| Ok(npcs.clone())).unwrap();
    Arc::new(jobs)
}

/// Where the players are now, and the goods on the ground with the animals they fell from.
fn looks(jobs: &Jobs, players: &[(u32, Point)], goods: &[(u32, u32, Point)]) {
    let row = |uid: u32, from: u32, (region, x, y, z): Point| json!({"uid": uid, "from": from, "region": region, "x": x, "y": y, "z": z});
    let players = players.iter().map(|(uid, at)| row(*uid, 0, *at));
    let drops = goods.iter().map(|(uid, from, at)| row(*uid, *from, *at));
    let players: Vec<Value> = players.collect();
    let drops: Vec<Value> = drops.collect();
    let answer = json!({"players": players, "drops": drops});
    jobs.looks(|_| Ok(answer.clone())).unwrap();
}

/// The bot with the account `user`, which came into the world a while ago.
fn worker(jobs: &Arc<Jobs>, user: &str, uid: u32, now: Instant) -> Worker {
    let accounts = from_fixture(&world(), user).unwrap();
    let mut bot = Worker::new(jobs, 0, &accounts[0]).unwrap();
    bot.lane = [0.0; 3];
    comes(&mut bot, now - SETTLES, uid);
    bot
}

/// The first trader at the first market, on its animal.
fn trader(jobs: &Arc<Jobs>, now: Instant) -> Worker {
    looks(jobs, &[(TRADER, (25000, 100, 0, 100))], &[]);
    let mut bot = worker(jobs, "zug001", TRADER, now);
    assert_eq!(sends(&mut bot, now), ["704C:0DEC11"]);
    gets_on(&mut bot, now, CAMEL);
    bot
}

fn hears(bot: &mut Worker, now: Instant, opcode: u16, body: &[&[u8]]) {
    bot.hear(now, opcode, &Bytes::from(body.concat()));
}

/// The frames `bot` sends at `now`, as the bench writes them.
fn sends(bot: &mut Worker, now: Instant) -> Vec<String> {
    let fights = !bot.foes(now).is_empty();
    let frames = bot.act(now, Some(now), fights).into_iter();
    let frames = frames.map(|packet| packet.into_serialize());
    frames
        .map(|(opcode, body)| format!("{opcode:04X}:{body:X}"))
        .collect()
}

fn comes(bot: &mut Worker, now: Instant, uid: u32) {
    hears(bot, now, 0x3020, &[&uid.to_le_bytes(), &[0; 4]]);
}

/// Its animal comes, and it sits on it.
fn gets_on(bot: &mut Worker, now: Instant, animal: u32) {
    hears(bot, now, 0x30C8, &[&animal.to_le_bytes(), &[0; 8]]);
    sits(bot, now, true);
}

fn sits(bot: &mut Worker, now: Instant, rides: bool) {
    let [own, animal] = [bot.uid, bot.animal].map(|uid| uid.unwrap().to_le_bytes());
    hears(bot, now, 0xB0CB, &[&[1], &own, &[u8::from(rides)], &animal]);
}

fn loses(bot: &mut Worker, now: Instant, animal: u32) {
    hears(bot, now, 0x30C9, &[&animal.to_le_bytes(), &[GONE]]);
}

fn chooses(bot: &mut Worker, now: Instant, npc: u32) {
    hears(bot, now, 0xB045, &[&[1], &npc.to_le_bytes()]);
}

/// It or its animal sets out.
fn goes(bot: &mut Worker, now: Instant, unique_id: u32) {
    let answer = MovementResponse {
        unique_id,
        has_destination: true,
        ..Default::default()
    };
    bot.hear(now, 0xB021, &answer.into());
}

fn trades(bot: &mut Worker, now: Instant, operation: InventoryOperationResult) {
    let answer = InventoryOperationResponse {
        result: 1,
        operation: Some(operation),
        error: None,
    };
    bot.hear(now, 0xB034, &answer.into());
}

fn bought(slot: u8, quantity: u16) -> InventoryOperationResult {
    InventoryOperationResult::BuyIntoPet {
        cos_unique_id: CAMEL,
        tab: 0,
        slot: 0,
        destinations: vec![slot],
        quantity,
    }
}

fn sold(slot: u8, quantity: u16) -> InventoryOperationResult {
    InventoryOperationResult::SellFromPet {
        cos_unique_id: CAMEL,
        slot,
        quantity,
        npc_unique_id: 50,
        number: 0,
    }
}

/// How the steps came out, as the lines at the end say it.
fn counted(bot: &Worker, step: Step) -> String {
    let counts = bot.jobs.counts.lock().unwrap();
    let count = counts.get(&(bot.job, step));
    count.map(ToString::to_string).unwrap_or_default()
}

#[test]
fn a_trader_buys_rides_to_the_other_market_and_sells_there() {
    let now = Instant::now() + SETTLES;
    let jobs = jobs();
    let stands = |at: Point| looks(&jobs, &[(TRADER, at)], &[]);
    let mut bot = trader(&jobs, now);
    assert_eq!(sends(&mut bot, now), ["7045:40000000"]);
    assert!(sends(&mut bot, now).is_empty(), "it waits for the answer");
    chooses(&mut bot, now, 64);
    assert_eq!(sends(&mut bot, now), ["7034:13460000000000280040000000"]);
    trades(&mut bot, now, bought(0, 40));
    assert_eq!(sends(&mut bot, now), ["7034:13460000000000140040000000"]);
    trades(&mut bot, now, bought(1, 20));
    assert!(sends(&mut bot, now).is_empty(), "it has its load");
    assert_eq!(sends(&mut bot, now), ["70C5:460000000101A861840300006400"]);
    goes(&mut bot, now, CAMEL);
    assert!(sends(&mut bot, now).is_empty(), "it is on its way");
    stands((25000, 880, 0, 100));
    assert_eq!(sends(&mut bot, now), ["705A:140000000206000000"]);
    hears(&mut bot, now, 0xB05A, &[&[2, 1, 0]]);
    hears(&mut bot, now, 0xB05A, &[&[1]]);
    loses(&mut bot, now, CAMEL);
    hears(&mut bot, now, 0x34B5, &[&[0xAD, 0x61]]);
    assert!(sends(&mut bot, now).is_empty(), "it goes over");
    comes(&mut bot, now, TRADER);
    gets_on(&mut bot, now, CAMEL);
    let now = now + SETTLES;
    stands((25005, 120, 0, 900));
    assert_eq!(sends(&mut bot, now), ["70C5:460000000101AD61640000006400"]);
    goes(&mut bot, now, CAMEL);
    stands((25005, 100, 0, 100));
    assert_eq!(sends(&mut bot, now), ["7045:32000000"]);
    chooses(&mut bot, now, 50);
    assert_eq!(sends(&mut bot, now), ["7034:144600000000280032000000"]);
    trades(&mut bot, now, sold(0, 40));
    assert_eq!(sends(&mut bot, now), ["7034:144600000001140032000000"]);
    trades(&mut bot, now, sold(1, 20));
    assert!(counted(&bot, Step::Deliver).starts_with("done 1 "));
    assert_eq!(sends(&mut bot, now), ["7034:13460000000000280032000000"]);
}

#[test]
fn who_does_not_get_on_goes_aside_and_then_on() {
    let now = Instant::now() + SETTLES;
    let jobs = jobs();
    let mut bot = trader(&jobs, now);
    bot.goods.insert(0, 40);
    bot.leaves(now);
    looks(&jobs, &[(TRADER, (25000, 600, 0, 100))], &[]);
    let goal = "70C5:460000000101A861840300006400";
    assert_eq!(sends(&mut bot, now), [goal]);
    goes(&mut bot, now, CAMEL);
    let later = |held: u32| now + HELD * held;
    let aside = sends(&mut bot, later(1));
    assert!(aside.len() == 1 && aside[0] != goal, "{aside:?}");
    goes(&mut bot, later(1), CAMEL);
    assert!(sends(&mut bot, later(1)).is_empty());
    assert_eq!(sends(&mut bot, later(2)), [goal]);
}

#[test]
fn a_refusal_and_no_answer_are_counted_and_it_leaves_with_what_it_has() {
    let now = Instant::now() + SETTLES;
    let jobs = jobs();
    let mut bot = trader(&jobs, now);
    sends(&mut bot, now);
    let now = now + WITHIN;
    assert_eq!(sends(&mut bot, now), ["7045:40000000"], "it asks again");
    assert!(counted(&bot, Step::Choose).ends_with(r#"{"no answer": 1}"#));
    chooses(&mut bot, now, 64);
    sends(&mut bot, now);
    trades(&mut bot, now, bought(0, 40));
    sends(&mut bot, now);
    hears(&mut bot, now, 0xB034, &[&[2, 0x07, 0x48]]);
    assert!(counted(&bot, Step::Buy).ends_with(r#"{"0x4807": 1}"#));
    assert!(sends(&mut bot, now).is_empty(), "it rests");
    assert_eq!(bot.market, 1);
    loses(&mut bot, now, CAMEL);
    assert_eq!(sends(&mut bot, now + SETTLES), ["704C:0DEC11"]);
    assert!(counted(&bot, Step::Deliver).ends_with(r#"{"its animal is gone": 1}"#));
}

#[test]
fn a_thief_lies_in_wait_takes_what_falls_and_sells_it_in_the_den() {
    let now = Instant::now() + SETTLES;
    let jobs = jobs();
    let mut victim = trader(&jobs, now);
    let mut bot = worker(&jobs, "dieb001", THIEF, now);
    let mut other = worker(&jobs, "dieb002", 10, now);
    let [lair, by] = [(25000, 600, 0, 300), (25000, 600, 0, 100)];
    let players = [(TRADER, by), (THIEF, lair), (10, lair)];
    looks(&jobs, &players, &[]);
    assert_eq!(sends(&mut bot, now), ["704C:0DEC11"]);
    gets_on(&mut bot, now, HORSE);
    assert_eq!(sends(&mut bot, now), ["70CB:0050000000"]);
    sits(&mut bot, now, false);
    assert!(sends(&mut bot, now).is_empty(), "nobody has goods");
    victim.goods.insert(0, 40);
    sends(&mut victim, now);
    assert_eq!(bot.foes(now), [(TRADER, 200.0)]);
    // The second did not fall from the animal of a bot.
    let goods = [(900, CAMEL, by), (901, 5, lair)];
    looks(&jobs, &players, &goods);
    assert_eq!(sends(&mut bot, now), ["7074:01020184030000"]);
    assert!(bot.foes(now).is_empty(), "a blow would end it");
    other.tells();
    assert_eq!(jobs.known().loot(other.number), None);
    let stack = [0, 0, 0, 0, 1, 0, 0, 0, 40, 0, 0, 0];
    let animal = HORSE.to_le_bytes();
    hears(&mut bot, now, 0xB034, &[&[1, 17], &animal, &[3], &stack]);
    assert_eq!(sends(&mut bot, now), ["704C:0EEC09"]);
    hears(&mut bot, now, 0x30BF, &[&THIEF.to_le_bytes(), &[SCROLL, 2]]);
    hears(&mut bot, now, 0xB04C, &[&[1, 14, 0, 0, 0xEC, 0x09]]);
    assert!(sends(&mut bot, now).is_empty(), "the scroll works");
    assert_eq!(bot.foes(now), [(TRADER, 200.0)], "and it strikes on");
    loses(&mut bot, now, HORSE);
    hears(&mut bot, now, 0x34B5, &[&[0xB2, 0x61]]);
    comes(&mut bot, now, THIEF);
    hears(&mut bot, now, 0x30C8, &[&HORSE.to_le_bytes(), &[0; 8]]);
    let now = now + SETTLES;
    looks(&jobs, &[(THIEF, (25010, 500, 0, 900))], &[]);
    assert_eq!(sends(&mut bot, now), ["7021:01B261F4010000F401"]);
    goes(&mut bot, now, THIEF);
    looks(&jobs, &[(THIEF, (25010, 500, 0, 700))], &[]);
    assert_eq!(sends(&mut bot, now), ["7045:1E000000"]);
    chooses(&mut bot, now, 30);
    assert_eq!(sends(&mut bot, now), ["7034:14500000000328001E000000"]);
    trades(&mut bot, now, sold(3, 40));
    assert!(counted(&bot, Step::Deliver).starts_with("done 1 "));
    assert_eq!(sends(&mut bot, now), ["70C6:50000000"]);
    loses(&mut bot, now, HORSE);
    hears(&mut bot, now, 0xB0C6, &[&[1]]);
    let now = now + SETTLES;
    assert_eq!(sends(&mut bot, now), ["704C:0FEC1902000000"]);
}

#[test]
fn a_thief_that_falls_gets_up_in_town_and_goes_back_to_its_lair() {
    let now = Instant::now() + SETTLES;
    let jobs = jobs();
    let mut bot = worker(&jobs, "dieb001", THIEF, now);
    hears(&mut bot, now, 0x3011, &[&[4]]);
    assert_eq!(sends(&mut bot, now), ["3053:01"]);
    comes(&mut bot, now, THIEF);
    looks(&jobs, &[(THIEF, (25000, 100, 0, 100))], &[]);
    assert_eq!(sends(&mut bot, now + SETTLES), ["7021:01A861580200002C01"]);
}

#[test]
fn a_hunter_stays_with_its_trader_and_strikes_who_strikes_it() {
    let now = Instant::now() + SETTLES;
    let jobs = jobs();
    let mut ward = trader(&jobs, now);
    let mut bot = worker(&jobs, "jagd001", HUNTER, now);
    let stands = |at: Point| {
        let ward = (TRADER, (25000, 500, 0, 100));
        looks(
            &jobs,
            &[ward, (HUNTER, at), (THIEF, (25000, 200, 0, 200))],
            &[],
        );
    };
    stands((25000, 510, 0, 130));
    assert!(sends(&mut bot, now).is_empty(), "it is beside it");
    stands((25000, 200, 0, 100));
    assert_eq!(sends(&mut bot, now), ["7021:01A861F40100006400"]);
    goes(&mut bot, now, HUNTER);
    let blow = [2, 99, 0, CAMEL].map(u32::to_le_bytes).concat();
    hears(&mut ward, now, 0xB070, &[&[1, 2, 0x30], &blow, &[0]]);
    assert_eq!(bot.foes(now), [(99, 300.0)]);
    hears(&mut ward, now, 0x30BF, &[&99u32.to_le_bytes(), &[0, 2]]);
    assert!(bot.foes(now).is_empty(), "that one is dead");
    worker(&jobs, "dieb001", THIEF, now).tells();
    assert_eq!(bot.foes(now), [(THIEF, 100.0)]);
}
