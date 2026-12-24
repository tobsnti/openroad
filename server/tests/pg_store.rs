//! The Postgres store against a real database. Runs only with DATABASE_URL
//! (`cargo test -p server --test pg_store -- --ignored`), each test in a
//! schema of its own that is dropped afterwards.

use std::sync::atomic::{AtomicU32, Ordering};

use postgres::{Client, Config, NoTls};
use server::pg_store::PgStore;
use server::store::{login, Changes, Character, Item, Position, Storage, Store};

const NEEDS: &str = "DATABASE_URL names the database to test against";

/// A schema of its own for one test, and a config whose connections use it.
struct Scratch {
    admin: Client,
    schema: String,
    config: Config,
}

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let url = std::env::var("DATABASE_URL").expect(NEEDS);
        let base: Config = url.parse().expect("DATABASE_URL is a connection string");
        let mut admin = base
            .connect(NoTls)
            .expect("the database accepts the connection");
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let schema = format!("store_test_{}_{n}", std::process::id());
        admin
            .batch_execute(&format!("CREATE SCHEMA {schema}"))
            .unwrap();
        let mut config = base;
        config.options(&format!("-c search_path={schema}"));
        Scratch {
            admin,
            schema,
            config,
        }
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
        position: Position {
            region: 25000,
            x: 969.25,
            y: -0.5,
            z: 1419.75,
            heading: 0x4000,
        },
        return_point: 2095,
        returned_from: Some(Position {
            region: 25000,
            x: 1100.0,
            y: 0.0,
            z: 1500.0,
            heading: 0,
        }),
        died_at: None,
        equipment: vec![Item::one(1, 3637), Item::one(6, 3632)],
        avatar: vec![(0, 5893)],
        bag: vec![Item {
            slot: 13,
            ref_id: 4,
            count: 50,
        }],
    }
}

/// What the seed puts in is what the seam reads back, field for field, and
/// the hash it stored checks the password.
#[test]
#[ignore = "needs a database: DATABASE_URL=<url> cargo test -p server --test pg_store -- --ignored"]
fn the_store_reads_back_what_the_seed_put_in() {
    let scratch = Scratch::new();
    let store = PgStore::open(&scratch.config).expect("the store opens");
    let mut kiro = hero();
    kiro.id = 2;
    kiro.name = "Kiro".to_owned();
    kiro.masteries.clear();
    let admin = store
        .seed_account("admin", "secret", &[hero(), kiro.clone()])
        .unwrap();
    assert_eq!(store.characters(admin), [hero(), kiro]);
    assert_eq!(login(&store, "admin", "secret"), Some(admin));
    assert_eq!(login(&store, "admin", "Secret"), None);
    assert_eq!(store.account("nobody"), None);
}

/// Opening an up-to-date schema applies nothing, and seeding an account that
/// exists changes nothing.
#[test]
#[ignore = "needs a database: DATABASE_URL=<url> cargo test -p server --test pg_store -- --ignored"]
fn opening_twice_and_seeding_twice_change_nothing() {
    let mut scratch = Scratch::new();
    let first = PgStore::open(&scratch.config).expect("the store opens");
    let admin = first.seed_account("admin", "secret", &[hero()]).unwrap();
    let second = PgStore::open(&scratch.config).expect("the store opens again");
    let again = second.seed_account("admin", "other", &[]).unwrap();
    assert_eq!(again, admin);
    assert_eq!(second.characters(admin), [hero()]);
    assert_eq!(login(&second, "admin", "secret"), Some(admin));
    let sql = format!("SELECT count(*) FROM {}.schema_migrations", scratch.schema);
    let applied: i64 = scratch.admin.query_one(&sql, &[]).unwrap().get(0);
    assert_eq!(applied, 5);
}

/// A commit writes the character, masteries and items included, in one transaction:
/// one character the store does not know undoes the other's change too.
#[test]
#[ignore = "needs a database: DATABASE_URL=<url> cargo test -p server --test pg_store -- --ignored"]
fn a_commit_writes_all_of_it_or_nothing() {
    let scratch = Scratch::new();
    let store = PgStore::open(&scratch.config).expect("the store opens");
    let admin = store.seed_account("admin", "secret", &[hero()]).unwrap();
    let mut moved = hero();
    moved.position.x = 1119.0;
    moved.return_point = 2094;
    moved.returned_from = None;
    moved.died_at = Some(Position {
        region: 24993,
        x: 500.0,
        y: 72.0,
        z: 1700.0,
        heading: 0,
    });
    moved.gold = 1;
    moved.masteries = vec![(259, 2)];
    moved.bag[0].count = 49;
    moved.bag.push(Item {
        slot: 14,
        ref_id: 11,
        count: 1,
    });
    let mut nobody = hero();
    nobody.name = "Nobody".to_owned();
    let both = Changes {
        characters: vec![moved.clone(), nobody],
    };
    assert_eq!(store.commit(&both), Err("no character Nobody".to_owned()));
    assert_eq!(store.characters(admin), [hero()]);
    let one = Changes {
        characters: vec![moved.clone()],
    };
    assert_eq!(store.commit(&one), Ok(()));
    assert_eq!(store.characters(admin), [moved]);
}

/// An account's storage is read from its rows; an account without rows has an
/// empty one.
#[test]
#[ignore = "needs a database: DATABASE_URL=<url> cargo test -p server --test pg_store -- --ignored"]
fn an_accounts_storage_is_read_from_its_rows() {
    let mut scratch = Scratch::new();
    let store = PgStore::open(&scratch.config).expect("the store opens");
    let admin = store.seed_account("admin", "secret", &[hero()]).unwrap();
    assert_eq!(store.storage(admin), Storage::default());
    let schema = &scratch.schema;
    scratch
        .admin
        .batch_execute(&format!(
            "INSERT INTO {schema}.storages VALUES ({id}, 1234);
             INSERT INTO {schema}.storage_items VALUES ({id}, 0, 5914, 1), ({id}, 1, 71, 1);",
            id = admin.0
        ))
        .unwrap();
    let item = |slot, ref_id| Item {
        slot,
        ref_id,
        count: 1,
    };
    let stored = Storage {
        gold: 1234,
        items: vec![item(0, 5914), item(1, 71)],
    };
    assert_eq!(store.storage(admin), stored);
}
