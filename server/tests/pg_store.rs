//! What a store has to do, checked on both: the one in memory, and Postgres
//! against a real database. That one runs only with DATABASE_URL (`make gate
//! db`), each check in a schema of its own that is dropped afterwards.

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use bytes::Bytes;
use postgres::{Client, Config, NoTls};
use server::blue::{BlueValue, BlueValues};
use server::grant_exp;
use server::persist::rows::{Change, Rows, Table, Value};
use server::persist::tables::{self, Counters, Passed, CHANGE_SET, ITEM_LOG};
use server::persist::{Migrations, Order};
use server::pg_store::PgStore;
use server::runtime::{self, Running};
use server::store::{
    login, seed_account, AccountId, Character, Item, MemoryStore, Position, Storage, Store,
    BAG_START,
};
use server::tick::STEPS_PER_SECOND;
use server::world::{SessionId, World};

mod common;
use common::world_with;

const NEEDS: &str = "DATABASE_URL names the database to test against";

fn database() -> Config {
    let url = std::env::var("DATABASE_URL").expect(NEEDS);
    url.parse().expect("DATABASE_URL is a connection string")
}

/// The database, with connections that use `schema`.
fn config(schema: &str) -> Config {
    let mut config = database();
    config.options(&format!("-c search_path={schema}"));
    config
}

/// A schema of its own for one test.
struct Scratch {
    admin: Client,
    schema: String,
}

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let admin = database().connect(NoTls);
        let mut admin = admin.expect("the database accepts the connection");
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let schema = format!("store_test_{}_{n}", std::process::id());
        admin
            .batch_execute(&format!("CREATE SCHEMA {schema}"))
            .unwrap();
        Scratch { admin, schema }
    }

    /// Waits until the database has the change set `number`.
    fn wait_for_change_set(&mut self, number: u64) {
        let last = format!(
            "SELECT last FROM {}.counters WHERE name = 'change_set'",
            self.schema
        );
        let started = Instant::now();
        let number = i64::try_from(number).unwrap();
        while self.admin.query_one(&last, &[]).unwrap().get::<_, i64>(0) < number {
            assert!(started.elapsed() < Duration::from_secs(30), "it writes");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn open(&self) -> PgStore {
        PgStore::open(&config(&self.schema), &server::migrations()).expect("the store opens")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let drop = format!("DROP SCHEMA {} CASCADE", self.schema);
        let _ = self.admin.batch_execute(&drop);
    }
}

fn hero() -> Character {
    Character {
        id: 1,
        name: "Hero".to_owned(),
        ref_id: 1907,
        scale: 34,
        level: 10,
        // Above the level, as after a level lost at death.
        max_level: 12,
        exp: 120,
        skill_exp: 7,
        gold: 9_876_543_210,
        skill_points: 3,
        strength: 29,
        intellect: 31,
        stat_points: 3,
        hp: 489,
        mp: 512,
        inventory_size: 45,
        masteries: vec![(257, 1), (258, 0), (273, 4)],
        skills: vec![3, 291],
        position: Position::at(25000, 969.25, -0.5, 1419.75).facing(0x4000),
        outside: None,
        return_point: 2095,
        returned_from: Some(Position::at(25000, 1100.0, 0.0, 1500.0)),
        died_at: None,
        equipment: vec![item(1, 1, 3637, 1), item(2, 6, 3632, 1)],
        avatar: vec![item(3, 0, 5893, 1)],
        bag: vec![item(4, 13, 4, 50)],
    }
}

fn item(serial: u64, slot: u8, ref_id: u32, count: u16) -> Item {
    let blue = BlueValue {
        option: 11,
        amount: slot.into(),
    };
    Item {
        serial,
        slot,
        ref_id,
        count,
        wear: u32::from(slot),
        plus: slot,
        max_durability_cut: slot % 100,
        variance: u64::from(slot) << 30,
        blue: BlueValues::of(&vec![blue; usize::from(slot % 13)]).unwrap(),
        bought_by: slot.into(),
        awake_until: u64::from(slot) << 32,
        mask: u32::from(slot) << 8,
    }
}

fn named(name: &str) -> Character {
    Character {
        name: name.to_owned(),
        ..hero()
    }
}

/// The same with nothing on and nothing in the bag.
fn empty_handed(name: &str) -> Character {
    Character {
        equipment: Vec::new(),
        avatar: Vec::new(),
        bag: Vec::new(),
        ..named(name)
    }
}

const TWINS: [&str; 2] = ["Ada", "Bela"];

type AnyStore = Arc<dyn Store + Send + Sync>;

/// An account with the password `secret` and an empty storage; `None` if there
/// is one of that name.
fn seed(store: &dyn Store, name: &str, characters: &[Character]) -> Option<AccountId> {
    seed_account(store, name, "secret", characters, Storage::default()).unwrap()
}

/// What every store has to do. Each check gets an empty one.
const CONTRACT: [fn(AnyStore); 9] = [
    it_reads_back_what_the_seed_put_in,
    it_writes_a_change_set_whole_or_not_at_all,
    it_has_an_item_once_and_one_in_a_slot,
    it_keeps_what_a_pet_carries,
    it_keeps_what_lies_with_a_merchant,
    it_keeps_what_a_transport_carries,
    it_adds_to_the_item_log,
    it_has_a_character_as_it_left,
    it_refuses_a_second_world,
];

#[test]
fn the_store_in_memory_keeps_the_contract() {
    for check in CONTRACT {
        check(Arc::new(MemoryStore::default()));
    }
}

#[test]
#[ignore = "needs a database: make gate db"]
fn the_store_in_postgres_keeps_the_contract() {
    for check in CONTRACT {
        let scratch = Scratch::new();
        check(Arc::new(scratch.open()));
    }
}

/// Field for field, and the hash checks the password. Seeding an account that
/// is there changes nothing.
fn it_reads_back_what_the_seed_put_in(store: AnyStore) {
    let mut kiro = empty_handed("Kiro");
    kiro.id = 2;
    kiro.masteries.clear();
    kiro.bag = vec![item(5, 14, 11, 1)];
    let both = [hero(), kiro];
    let stored = Storage {
        gold: 1000,
        items: vec![item(6, 0, 4, 20), item(7, 149, 3637, 1)],
    };
    let admin = seed_account(&*store, "admin", "secret", &both, stored.clone()).unwrap();
    let admin = admin.expect("a new account");
    let again = seed(&*store, "admin", &[]);
    assert_eq!(again, None);
    assert_eq!(store.characters(admin).unwrap(), both);
    assert_eq!(store.storage(admin).unwrap(), stored);
    assert_eq!(login(&*store, "admin", "secret"), Some(admin));
    assert_eq!(login(&*store, "admin", "other"), None);
    assert_eq!(store.account("nobody").unwrap(), None);
}

fn changes(account: AccountId, before: &[Character], after: &[Character]) -> Vec<Change> {
    let rows = |characters: &[Character]| {
        let mut rows = Rows::default();
        for character in characters {
            tables::add_character(&mut rows, account, character);
        }
        rows
    };
    rows(before).changes_to(rows(after))
}

/// One row that is not as the change set expects it undoes the rest.
fn it_writes_a_change_set_whole_or_not_at_all(store: AnyStore) {
    let admin = seed(&*store, "admin", &[hero()]).unwrap();
    let mut moved = hero();
    moved.position.x = 1119.0;
    moved.returned_from = None;
    moved.died_at = Some(Position::at(24993, 500.0, 72.0, 1700.0));
    moved.gold = u32::MAX as u64 + 1;
    moved.masteries = vec![(257, 2), (259, 2)];
    moved.equipment.clear();
    moved.bag[0].count = 49;
    moved.bag.push(item(5, 14, 11, 1));
    let mut stranger = empty_handed("Stranger");
    stranger.id = 99;
    let mut richer = stranger.clone();
    richer.gold += 1;
    let (before, after) = ([hero(), stranger], [moved.clone(), richer]);
    assert!(store.write(&changes(admin, &before, &after)).is_err());
    assert_eq!(store.characters(admin).unwrap(), [hero()]);

    let good = changes(admin, &[hero()], &[moved.clone()]);
    store.write(&good).unwrap();
    assert_eq!(store.characters(admin).unwrap(), [moved.clone()]);
    assert!(store.write(&good).is_err(), "it was written already");
    assert_eq!(store.characters(admin).unwrap(), [moved]);
}

/// An item that is doubled is refused, and so is a second one in a slot. Items
/// that change hands or places in one change set are neither.
fn it_has_an_item_once_and_one_in_a_slot(store: AnyStore) {
    let both = [hero(), named("Kiro")];
    let account = seed(&*store, "both", &both).unwrap();
    let stored = store.characters(account).unwrap();
    let [hero, kiro] = [stored[0].clone(), stored[1].clone()];
    let becomes = |before: &[&Character], after: &[&Character]| {
        let owned = |characters: &[&Character]| -> Vec<Character> {
            characters.iter().map(|c| (*c).clone()).collect()
        };
        store.write(&changes(account, &owned(before), &owned(after)))
    };
    let potions = hero.bag[0];

    let mut doubled = kiro.clone();
    doubled.bag.push(Item {
        slot: 14,
        ..potions
    });
    assert!(becomes(&[&kiro], &[&doubled]).is_err());
    let mut crowded = kiro.clone();
    crowded.bag.push(item(99, kiro.bag[0].slot, 11, 1));
    assert!(becomes(&[&kiro], &[&crowded]).is_err());
    assert_eq!(store.characters(account).unwrap(), stored);

    let mut without = hero.clone();
    without.bag.clear();
    becomes(&[&hero, &kiro], &[&without, &doubled]).unwrap();
    let mut swapped = doubled.clone();
    (swapped.bag[0].slot, swapped.bag[1].slot) = (14, 13);
    swapped.bag.reverse();
    becomes(&[&doubled], &[&swapped]).unwrap();
    assert_eq!(store.characters(account).unwrap(), [without, swapped]);
}

/// The potions of a character go to `place` and back, where they are what `owner`
/// has, a row of the table of a module.
fn it_takes_an_item_away_and_back(
    store: AnyStore,
    place: (u8, u32),
    owner: impl Fn(AccountId) -> (&'static Table, Vec<Value>),
) {
    let account = seed(&*store, "Hero", &[hero()]).unwrap();
    let (table, row) = owner(account);
    let mut owners = Rows::default();
    owners.add(table, row.clone());
    store.write(&Rows::default().changes_to(owners)).unwrap();
    assert_eq!(store.read(table, &[]).unwrap(), [row]);
    let had = store.characters(account).unwrap();
    let mut gave = had.clone();
    let potions = Item {
        slot: 0,
        ..gave[0].bag.remove(0)
    };
    let rows = |character: &Character, given: &[Item]| {
        let mut rows = Rows::default();
        tables::add_character(&mut rows, account, character);
        tables::add_items(&mut rows, place, given);
        rows
    };
    let home = || rows(&had[0], &[]);
    let away = || rows(&gave[0], &[potions]);
    store.write(&home().changes_to(away())).unwrap();
    assert_eq!(store.characters(account).unwrap(), gave);
    assert_eq!(tables::read_items(&*store, place).unwrap(), [potions]);
    store.write(&away().changes_to(home())).unwrap();
    assert_eq!(store.characters(account).unwrap(), had);
    assert_eq!(tables::read_items(&*store, place).unwrap(), []);
}

fn it_keeps_what_a_pet_carries(store: AnyStore) {
    static PETS: Table = Table {
        name: "pets",
        key: 1,
        columns: &[
            "serial",
            "number",
            "ref_id",
            "name",
            "is_out",
            "ends",
            "settings",
            "hp",
            "exp",
            "hgp",
            "potion",
            "potion_ends",
        ],
        unique: &["number"],
    };
    it_takes_an_item_away_and_back(store, (tables::PET_BAG, 7), |_| {
        let pet = vec![
            1_u64.into(),
            7_u64.into(),
            7493_u64.into(),
            "".into(),
            true.into(),
            0_u64.into(),
            7_u64.into(),
            360_u64.into(),
            0_u64.into(),
            10_000_u64.into(),
            0_u64.into(),
            0_u64.into(),
        ];
        (&PETS, pet)
    });
}

fn it_keeps_what_lies_with_a_merchant(store: AnyStore) {
    static GOODS: Table = Table {
        name: "consignment_goods",
        key: 1,
        columns: &[
            "number",
            "account_id",
            "seller",
            "ref_id",
            "pieces",
            "price",
            "deposit",
            "selling_fee",
            "state",
            "ends",
        ],
        unique: &[],
    };
    it_takes_an_item_away_and_back(store, (tables::CONSIGNMENT, 7), |account| {
        let good = vec![
            7_u64.into(),
            account.0.into(),
            "Hero".into(),
            4_u64.into(),
            9_u64.into(),
            9_999_999_999_u64.into(),
            99_999_999_u64.into(),
            299_999_999_u64.into(),
            0_u64.into(),
            u32::MAX.into(),
        ];
        (&GOODS, good)
    });
}

fn it_keeps_what_a_transport_carries(store: AnyStore) {
    static TRANSPORTS: Table = Table {
        name: "transports",
        key: 1,
        columns: &["character_id", "ref_id", "hp"],
        unique: &[],
    };
    let owner = hero().id;
    it_takes_an_item_away_and_back(store, (tables::TRANSPORT_BAG, owner), |_| {
        let ox = vec![owner.into(), 3915_u64.into(), 71_000_u64.into()];
        (&TRANSPORTS, ox)
    });
}

/// The lines of a change set stand behind those of the one before.
fn it_adds_to_the_item_log(store: AnyStore) {
    let gold = |operation, amount| Passed {
        operation,
        character: 1,
        other: 2,
        serial: 0,
        ref_id: 0,
        amount,
        guild: 3,
    };
    for (set, amount) in [(1, 100), (2, 200)] {
        let mut lines = Rows::default();
        tables::add_passed(&mut lines, set, &[gold(59, amount), gold(60, amount)]);
        store.write(&Rows::default().changes_to(lines)).unwrap();
    }
    let log = store.read(&ITEM_LOG, &[]).unwrap();
    let written = [100_u64, 100, 200, 200].map(|amount| [amount, 3].map(Value::from));
    let read: Vec<&[Value]> = log.iter().map(|line| &line[7..]).collect();
    assert_eq!(read, written);
}

/// What a session did is in the store when it has ended.
fn it_has_a_character_as_it_left(store: AnyStore) {
    let account = seed(&*store, "Hero", &[hero()]).unwrap();
    let (mut world, entered) = world_with(store.clone(), &["Hero"]);
    let (session, uid) = entered[0];
    grant_exp(&mut world, uid, 5).unwrap();
    let left = world.player(uid).unwrap().character.clone();
    assert_ne!(left, hero());
    world.disconnect(session);
    assert_eq!(store.characters(account).unwrap(), [left]);
}

/// Two servers on one store would undo each other's work. The one that writes
/// second ends at its first change set.
fn it_refuses_a_second_world(store: AnyStore) {
    for name in TWINS {
        seed(&*store, name, &[named(name)]);
    }
    let [one, other] = TWINS.map(|name| {
        let (mut world, entered) = world_with(store.clone(), &[name]);
        world.take_store();
        grant_exp(&mut world, entered[0].1, 1).unwrap();
        world.step();
        world.take_orders()
    });
    let run = |orders: Vec<Order>| {
        let done = orders.into_iter().map(|order| order.run(&*store).map(drop));
        done.collect::<Result<Vec<()>, String>>()
    };
    assert_eq!(run(one), Ok(vec![()]));
    assert!(run(other).is_err());
}

/// Opening an up-to-date schema applies nothing. A migration that is not what
/// was applied once stops the start.
#[test]
#[ignore = "needs a database: make gate db"]
fn a_migration_is_applied_once_and_never_edited() {
    let mut scratch = Scratch::new();
    let admin = seed(&scratch.open(), "admin", &[hero()]).unwrap();
    let count = format!("SELECT count(*) FROM {}.schema_migrations", scratch.schema);
    let applied: i64 = scratch.admin.query_one(&count, &[]).unwrap().get(0);
    let again = scratch.open();
    assert_eq!(again.characters(admin).unwrap(), [hero()]);
    let now: i64 = scratch.admin.query_one(&count, &[]).unwrap().get(0);
    assert_eq!(now, applied);
    drop(again);

    let edit = format!(
        "UPDATE {}.schema_migrations SET sha256 = ''",
        scratch.schema
    );
    scratch.admin.batch_execute(&edit).unwrap();
    let why = PgStore::open(&config(&scratch.schema), &[]).err();
    let why = why.expect("the migration is another one");
    assert!(why.contains("migration core 1 was edited"), "{why}");
}

/// A module's tables are made with the module, behind the core's, which they
/// may name. Without it none are made, and what it had stays.
#[test]
#[ignore = "needs a database: make gate db"]
fn a_module_brings_its_own_tables() {
    let clubs = Migrations {
        owner: "clubs",
        steps: &[
            "CREATE TABLE clubs (id INTEGER PRIMARY KEY)",
            "ALTER TABLE clubs ADD COLUMN founder INTEGER REFERENCES characters",
        ],
    };
    let mut scratch = Scratch::new();
    let table = format!("SELECT to_regclass('{}.clubs') IS NOT NULL", scratch.schema);
    let config = config(&scratch.schema);
    for (modules, there) in [(&[][..], false), (&[clubs][..], true), (&[][..], true)] {
        drop(PgStore::open(&config, modules).expect("the store opens"));
        let found: bool = scratch.admin.query_one(&table, &[]).unwrap().get(0);
        assert_eq!(found, there, "{modules:?}");
    }
    PgStore::open(&config, &[clubs]).expect("nothing is applied twice");
}

/// The schema a child process is to work on.
const SCHEMA: &str = "OPENROAD_TEST_SCHEMA";

/// Lets `child`, a test of this file that never ends, work on the schema that
/// `store` filled, in a process of its own, and kills it in the middle, five
/// times. The next server, here the one that looks, comes at once: `check` gets
/// its store and how many change sets that has had since it was filled.
fn kill_at_work(scratch: &mut Scratch, store: PgStore, child: &str, check: impl Fn(&PgStore, u64)) {
    // What a server writes by the clock when it starts, such as a shrine that is open now, is
    // written before the count.
    let store = Arc::new(store);
    let (mut world, _) = world_with(store.clone(), &[]);
    for _ in 0..STEPS_PER_SECOND {
        world.step();
    }
    drop(world);
    let filled = change_sets(&store);
    drop(store);
    let mut before = filled;
    for round in 1..=5 {
        let mut server = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", child, "--ignored"])
            .env(SCHEMA, &scratch.schema)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        scratch.wait_for_change_set(before + 1);
        let started = Instant::now();
        scratch.wait_for_change_set(before + 300 * round);
        let took = started.elapsed();
        server.kill().unwrap();
        server.wait().unwrap();

        let store = scratch.open();
        let written = change_sets(&store);
        check(&store, written - filled);
        let rate = 300.0 * round as f64 / took.as_secs_f64();
        eprintln!(
            "round {round}: killed after {} change sets, {rate:.0} a second",
            written - before
        );
        before = written;
    }
}

fn change_sets(store: &PgStore) -> u64 {
    Counters::read(store).unwrap().last(CHANGE_SET)
}

/// The twins in the game on the schema a child process is told, and its server.
/// `None` when this is no child process.
fn child_server() -> Option<(Running, [(SessionId, u32); 2])> {
    let schema = std::env::var(SCHEMA).ok()?;
    let store = PgStore::open(&config(&schema), &[]).expect("the store opens");
    let (world, entered) = world_with(Arc::new(store), &TWINS);
    let server = runtime::start(common::loopback(), world, |_, _| {}, |_| {}).unwrap();
    Some((server, entered.try_into().expect("both came in")))
}

/// A server is killed in the middle of its work, again and again. Each of its
/// actions gives the twins the same, so half an action would show, and so
/// would one that is missing: each is one change set and one EXP.
#[test]
#[ignore = "needs a database: make gate db"]
fn a_killed_server_leaves_whole_actions() {
    let mut scratch = Scratch::new();
    let store = scratch.open();
    let twins = TWINS.map(|name| {
        let twin = Character {
            exp: 0,
            ..empty_handed(name)
        };
        seed(&store, name, &[twin]).unwrap()
    });
    let whole = |store: &PgStore, actions: u64| {
        let [ada, bela] = twins.map(|twin| store.characters(twin).unwrap().remove(0));
        assert_eq!(ada.exp, actions);
        let alike = Character {
            id: ada.id,
            name: ada.name.clone(),
            ..bela
        };
        assert_eq!(ada, alike);
    };
    kill_at_work(&mut scratch, store, "the_server_that_is_killed", whole);
}

/// One server works on a database. A second one is told so and does not start,
/// before it could give out an id twice.
#[test]
#[ignore = "needs a database: make gate db"]
fn a_second_server_does_not_start() {
    let scratch = Scratch::new();
    let first = scratch.open();
    let second = PgStore::open(&config(&scratch.schema), &[]);
    let why = second.err().expect("the first one works on it");
    assert!(why.starts_with("another server works on"), "{why}");
    drop(first);
    scratch.open();
}

/// What [`a_killed_server_leaves_whole_actions`] kills: a server that gives
/// the twins one EXP each, one action after the other.
#[test]
#[ignore = "a child process of a_killed_server_leaves_whole_actions"]
fn the_server_that_is_killed() {
    let Some((server, [ada, bela])) = child_server() else {
        return;
    };
    loop {
        let give = move |world: &mut World| {
            for (_, uid) in [ada, bela] {
                grant_exp(world, uid, 1).unwrap();
            }
        };
        server.act(give).expect("the server runs");
    }
}

/// The first item of the store, whoever has it.
const POTIONS: Item = Item {
    serial: 1,
    slot: BAG_START,
    ref_id: 4,
    count: 50,
    wear: 0,
    plus: 0,
    max_durability_cut: 0,
    variance: 0,
    blue: BlueValues::NONE,
    bought_by: 0,
    awake_until: 0,
    mask: 0,
};

/// The same with trades: the twins trade a stack of potions and 100 gold back
/// and forth. Ada starts with both, so she has the potions again after an even
/// number of change sets, one for each trade, and with them all her gold. The
/// item log has both the potions and the gold given and got in each.
#[test]
#[ignore = "needs a database: make gate db"]
fn a_killed_server_leaves_whole_trades() {
    let mut scratch = Scratch::new();
    let store = scratch.open();
    let twins = [("Ada", vec![POTIONS]), ("Bela", Vec::new())].map(|(name, bag)| {
        let twin = Character {
            gold: 1000,
            bag,
            ..empty_handed(name)
        };
        seed(&store, name, &[twin]).unwrap()
    });
    let whole = |store: &PgStore, trades: u64| {
        let held = twins.map(|twin| {
            let twin = store.characters(twin).unwrap().remove(0);
            (twin.bag, twin.gold)
        });
        let expected = match trades % 2 {
            0 => [(vec![POTIONS], 1000), (Vec::new(), 1000)],
            _ => [(Vec::new(), 900), (vec![POTIONS], 1100)],
        };
        assert_eq!(held, expected);
        let lines = store.read(&ITEM_LOG, &[]).unwrap().len();
        assert_eq!(lines as u64, 4 * trades);
    };
    kill_at_work(&mut scratch, store, "the_traders_that_are_killed", whole);
}

/// What [`a_killed_server_leaves_whole_trades`] kills: a server on which the
/// twins trade, whoever has the potions giving them.
#[test]
#[ignore = "a child process of a_killed_server_leaves_whole_trades"]
fn the_traders_that_are_killed() {
    let Some((server, twins)) = child_server() else {
        return;
    };
    loop {
        server
            .act(move |world: &mut World| trade(world, twins))
            .expect("the server runs");
    }
}

fn trade(world: &mut World, [ada, bela]: [(SessionId, u32); 2]) {
    let has_potions = |(_, uid)| world.player(uid).unwrap().character.bag == [POTIONS];
    let (giver, taker) = match has_potions(ada) {
        true => (ada, bela),
        false => (bela, ada),
    };
    let gold = [&[13][..], &100u64.to_le_bytes()].concat();
    for ((session, _), opcode, body) in [
        (giver, 0x7081, taker.1.to_le_bytes().to_vec()),
        (taker, 0x3080, vec![1, 1]),
        (giver, 0x7034, vec![4, POTIONS.slot]),
        (giver, 0x7034, gold),
        (giver, 0x7082, Vec::new()),
        (taker, 0x7082, Vec::new()),
        (giver, 0x7083, Vec::new()),
        (taker, 0x7083, Vec::new()),
    ] {
        world.receive(session, opcode, Bytes::from(body));
    }
    // Nobody else takes what the two are sent.
    for (session, _) in [ada, bela] {
        world.take_frames(session);
    }
}
