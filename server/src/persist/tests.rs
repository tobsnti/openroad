//! What is written when, and in which order. The storage thread's part is done
//! by hand here, so that a test sees the world between an action and its
//! writing.

use bytes::Bytes;
use packets::agent::ingame::MovementRequest;
use packets::Packet;

use super::*;
use crate::features::testing::{
    arrive, character, choosing, empty_shard, enter, frames, log_in, on_store, send, shard, steps,
    teleport,
};
use crate::features::travel::api::start_teleport;
use crate::layer::Layer;
use crate::outbox;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::{Item, Position, BAG_START};
use crate::world::{Event, NotAdmitted, Phase, Reason};

const ADA: AccountId = AccountId(1);

/// The world's store in the hands of the test.
struct Disk(Arc<dyn Store + Send + Sync>);

impl Disk {
    /// Does the orders the world has given; how many change sets there were.
    fn work_off(&self, world: &mut World) -> usize {
        let mut written = 0;
        for order in world.take_orders() {
            written += usize::from(matches!(order, Order::Write(..)));
            if let Some(answer) = order.run(&*self.0).unwrap() {
                world.act(answer);
            }
        }
        written
    }

    fn ada(&self) -> Character {
        self.0.characters(ADA).unwrap().remove(0)
    }
}

/// Ada and Bela in the game, their store with the test.
fn two() -> (World, Disk, [(SessionId, u32); 2]) {
    let cast = ["Ada", "Bela"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, entered) = shard(RefData::default(), |_| {}, cast.to_vec());
    let disk = Disk(world.take_store());
    (world, disk, entered.try_into().expect("two came in"))
}

fn change(world: &mut World, uid: u32, change: impl FnOnce(&mut Character)) {
    change(&mut world.player_mut(uid).unwrap().character);
}

/// Has the character of `session` walk to `x`, which takes it 5 s at most.
fn walk(world: &mut World, session: SessionId, x: i32) {
    let there = MovementRequest::ToLocation {
        region: 25000,
        x,
        y: 0,
        z: 1500,
    };
    send(world, session, there);
    steps(world, 150);
}

/// What an action does to two characters is one change set with the changed
/// rows alone, so the store never has the one without the other.
#[test]
fn an_action_is_one_change_set() {
    let (mut world, disk, [(_, ada), (_, bela)]) = two();
    world.act(|world| {
        change(world, ada, |c| c.gold += 300);
        change(world, bela, |c| c.bag = vec![potions(BAG_START, 5)]);
        change(world, ada, |c| c.gold -= 100);
    });
    let orders = world.take_orders();
    let [Order::Write(_, changes)] = &orders[..] else {
        panic!("one change set");
    };
    let mut rows: Vec<&str> = changes.iter().map(|c| c.table.name).collect();
    rows.sort();
    assert_eq!(rows, ["characters", "counters", "counters", "items"]);
    for order in orders {
        order.run(&*disk.0).unwrap();
    }
    assert_eq!(disk.ada().gold, 200);
    // And with nothing changed there is nothing to write.
    world.act(|world| change(world, ada, |c| c.gold += 0));
    assert_eq!(disk.work_off(&mut world), 0);
}

fn potions(slot: u8, count: u16) -> Item {
    Item::new(slot, 4, count)
}

/// A new item gets its serial number when the action ends, and keeps it in
/// another's hands. What is split off a stack is a new item.
#[test]
fn an_item_keeps_its_serial_number() {
    let (mut world, disk, [(_, ada), (_, bela)]) = two();
    let bag = |world: &World, uid| {
        let bag = world.player(uid).unwrap().character.bag.iter();
        bag.map(|item| (item.serial, item.slot, item.count))
            .collect::<Vec<_>>()
    };
    world.act(|world| {
        change(world, ada, |c| {
            c.bag = vec![potions(13, 50), potions(14, 9)]
        })
    });
    assert_eq!(bag(&world, ada), [(1, 13, 50), (2, 14, 9)]);

    world.act(|world| {
        let mut hands_over = Vec::new();
        change(world, ada, |c| {
            hands_over.extend(c.bag.pop().map(|item| Item { slot: 20, ..item }));
            hands_over.push(c.bag[0].split(21, 30));
        });
        change(world, bela, |c| c.bag = hands_over);
    });
    assert_eq!(bag(&world, ada), [(1, 13, 20)]);
    assert_eq!(bag(&world, bela), [(2, 20, 9), (3, 21, 30)]);
    disk.work_off(&mut world);
    let stored = disk.0.characters(AccountId(2)).unwrap().remove(0);
    assert_eq!(stored.bag, world.player(bela).unwrap().character.bag);
    assert_eq!(Counters::read(&*disk.0).unwrap().last("item"), 3);
}

/// What goes from the bag into the storage is in one of the two at any time,
/// under its number. The storage is the account's, whatever uid its character
/// has.
#[test]
fn a_move_into_the_storage_is_one_change_set() {
    let (mut world, disk, [(ada, uid), _]) = two();
    world.act(|world| {
        change(world, uid, |c| {
            (c.gold, c.bag) = (500, vec![potions(13, 50)])
        })
    });
    disk.work_off(&mut world);
    world.act(|world| {
        let mut items = Vec::new();
        change(world, uid, |c| {
            c.gold -= 200;
            items.append(&mut c.bag);
        });
        let storage = world.storage_mut(uid).unwrap();
        storage.gold += 200;
        let items = items.into_iter();
        storage
            .items
            .extend(items.map(|item| Item { slot: 0, ..item }));
    });
    assert_eq!(disk.work_off(&mut world), 1);
    let stored = Storage {
        gold: 200,
        items: vec![Item {
            serial: 1,
            ..potions(0, 50)
        }],
    };
    assert_eq!(disk.0.storage(ADA).unwrap(), stored);
    assert_eq!((disk.ada().gold, disk.ada().bag), (300, Vec::new()));

    let uid = teleport(&mut world, ada, 979.0, 1419.0);
    assert_eq!(world.storage(uid), Some(&stored));
}

/// What passes from hand to hand is in the item log with the change set that
/// moved it: an item under its number, here one that was split off a stack in
/// the same action, and gold. The other hand can be a guild's.
#[test]
fn what_changes_hands_is_in_the_item_log() {
    let (mut world, disk, [(_, ada), (_, bela)]) = two();
    world.act(|world| {
        change(world, ada, |c| {
            (c.gold, c.bag) = (100, vec![potions(13, 50)])
        })
    });
    world.act(|world| {
        let mut part = potions(0, 0);
        change(world, ada, |c| {
            c.gold -= 100;
            part = c.bag[0].split(20, 30);
        });
        world.log_item(57, (ada, Some(bela)), &mut part);
        world.log_item(58, (bela, Some(ada)), &mut part);
        world.log_gold(59, (ada, Some(bela)), 100);
        world.log_gold(60, (bela, Some(ada)), 100);
        world.log_item_of_guild(254, (bela, 7), &mut part);
        world.log_gold_of_guild(39, (ada, 7), 50);
        change(world, bela, |c| {
            c.gold += 100;
            c.bag.push(part);
        });
    });
    disk.work_off(&mut world);
    let stored = disk.0.characters(AccountId(2)).unwrap().remove(0);
    let part = Item {
        serial: 2,
        ..potions(20, 30)
    };
    assert_eq!((stored.gold, stored.bag), (100, vec![part]));
    let set = Counters::read(&*disk.0).unwrap().last(CHANGE_SET);
    let lines = [
        [set, 1, 57, 1, 2, 2, 4, 30, 0],
        [set, 2, 58, 2, 1, 2, 4, 30, 0],
        [set, 3, 59, 1, 2, 0, 0, 100, 0],
        [set, 4, 60, 2, 1, 0, 0, 100, 0],
        [set, 5, 254, 2, 0, 2, 4, 30, 7],
        [set, 6, 39, 1, 0, 0, 0, 50, 7],
    ];
    let lines = lines.map(|line| line.map(rows::Value::from).to_vec());
    assert_eq!(disk.0.read(&tables::ITEM_LOG, &[]).unwrap(), lines);
}

/// A character that is added is in the lobby and in the store, with an id and
/// serial numbers of its own, and is found by its name like the others.
#[test]
fn a_character_is_added_to_an_account() {
    let ada = character("Ada", 969.0, 1419.0);
    let mut world = empty_shard(RefData::default(), |_| {}, vec![ada]);
    let session = choosing(&mut world, "Ada");
    let cleo = Character {
        bag: vec![potions(BAG_START, 5)],
        ..character("Cleo", 969.0, 1419.0)
    };
    world.act(|world| world.add_character(session, cleo));
    let listed: Vec<Character> = world.characters(session).cloned().collect();
    assert_eq!((listed[1].id, listed[1].bag[0].serial), (2, 1));
    let named = ["ada", "CLEO", "Bela"].map(|name| world.character_named(name));
    assert_eq!(named, [Some(1), Some(2), None]);
    assert_eq!(world.take_store().characters(ADA).unwrap(), listed);
}

/// Whom a module of the test was told of.
#[derive(Default)]
struct Erased(Vec<u32>);

/// Nothing is left of an erased character, and the modules were told.
#[test]
fn a_character_is_erased() {
    let noted = |r: &mut Registrar| {
        r.state::<Erased>();
        r.on_erase(|world, character| world.state_mut::<Erased>().0.push(character.id));
    };
    let ada = Character {
        bag: vec![potions(BAG_START, 5)],
        masteries: vec![(257, 3)],
        ..character("Ada", 969.0, 1419.0)
    };
    let mut world = empty_shard(RefData::default(), noted, vec![ada]);
    let disk = Disk(world.take_store());
    let ada = disk.ada();
    world.act(|world| world.erase_character(ADA, &ada));
    assert_eq!(world.state::<Erased>().0, [1]);
    assert_eq!(world.character_named("Ada"), None);
    assert_eq!(disk.work_off(&mut world), 1);
    for table in [&tables::CHARACTERS, &tables::ITEMS, &tables::MASTERIES] {
        let left = disk.0.read(table, &[]).unwrap();
        assert_eq!(left.len(), 0, "{}", table.name);
    }
}

static CLUBS: rows::Table = rows::Table {
    name: "clubs",
    key: 1,
    columns: &["id", "gold"],
    unique: &[],
};

/// A module of the test whose state outlives the process.
#[derive(Clone, Debug, PartialEq)]
struct Club {
    gold: u32,
}

struct Clubs(Kept<Club>);

impl Record for Club {
    fn add_rows(&self, id: u32, rows: &mut Rows) {
        rows.add(&CLUBS, vec![id.into(), self.gold.into()]);
    }
}

impl Persist for Clubs {
    fn load(store: &dyn Store) -> Result<Clubs, String> {
        let rows = store.read(&CLUBS, &[])?;
        let club = |row: &rows::Row| -> Result<(u32, Club), String> {
            let mut row = rows::Reader::new(&CLUBS, row);
            Ok((row.take()?, Club { gold: row.take()? }))
        };
        let clubs = rows.iter().map(club).collect::<Result<_, _>>();
        Ok(Clubs(clubs?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

/// What a module keeps is written in the change set of the action: a club is
/// there exactly if its founder paid for it. A later server finds it, and gives
/// the next club another number, also when the last one is gone.
#[test]
fn a_modules_state_goes_with_the_action() {
    let with_clubs = || |r: &mut Registrar| r.persist::<Clubs>("clubs", &[]);
    let rich = Character {
        gold: 500,
        ..character("Ada", 969.0, 1419.0)
    };
    let (mut world, entered) = shard(RefData::default(), with_clubs(), vec![rich]);
    let (disk, ada) = (Disk(world.take_store()), entered[0].1);
    world.act(|world| {
        change(world, ada, |c| c.gold -= 300);
        for gold in [100, 200] {
            let id = world.next_number("club");
            world.state_mut::<Clubs>().0.insert(id, Club { gold });
        }
    });
    assert_eq!(disk.work_off(&mut world), 1);
    assert_eq!(disk.ada().gold, 200);

    world.act(|world| {
        let clubs = &mut world.state_mut::<Clubs>().0;
        clubs.get_mut(1).unwrap().gold += 5;
        clubs.remove(2);
    });
    assert_eq!(disk.work_off(&mut world), 1);
    // Touched and as it was: nothing to write.
    world.act(|world| {
        world.state_mut::<Clubs>().0.get_mut(1);
    });
    assert_eq!(disk.work_off(&mut world), 0);

    let mut registrar = Registrar::default();
    with_clubs()(&mut registrar);
    let mut later = World::with(registrar, disk.0.clone(), RefData::default(), 1);
    let clubs: Vec<(u32, &Club)> = later.state::<Clubs>().0.iter().collect();
    assert_eq!(clubs, [(1, &Club { gold: 105 })]);
    assert_eq!(later.next_number("club"), 3);
}

/// A walk writes nothing by itself. The place goes with the next change of the
/// character, and without one its snapshot has it within a minute.
#[test]
fn a_place_waits_for_another_change_or_the_snapshot() {
    let (mut world, disk, [(ada, uid), _]) = two();
    let start = disk.ada().position;
    walk(&mut world, ada, 1100);
    let there = world.player(uid).unwrap().character.position;
    assert_ne!(there, start);
    assert_eq!(disk.work_off(&mut world), 0);

    world.act(|world| change(world, uid, |c| c.gold = 1));
    assert_eq!(disk.work_off(&mut world), 1);
    assert_eq!(disk.ada().position, there);

    walk(&mut world, ada, 900);
    let there = world.player(uid).unwrap().character.position;
    assert_eq!(disk.work_off(&mut world), 0);
    steps(&mut world, SNAPSHOT_STEPS);
    // Bela has not moved, so her snapshot has nothing new.
    assert_eq!(disk.work_off(&mut world), 1);
    assert_eq!(disk.ada().position, there);
}

/// Ada is in a copy of the place where she was when the server dies. The next one
/// has her where she went in: of a copy nothing is written, by a change of hers or
/// by her snapshot.
#[test]
fn who_was_in_a_copy_comes_back_where_it_went_in() {
    let (mut world, disk, [(ada, uid), _]) = two();
    walk(&mut world, ada, 1100);
    let entrance = world.player(uid).unwrap().character.position;
    let copy = Position {
        x: 500.0,
        ..entrance.in_layer(Layer::copy(63, 1))
    };
    start_teleport(&mut world, uid, copy);
    let uid = arrive(&mut world, ada);
    disk.work_off(&mut world);
    assert_eq!(disk.ada().position, entrance);

    walk(&mut world, ada, 600);
    world.act(|world| change(world, uid, |c| c.gold = 7));
    steps(&mut world, SNAPSHOT_STEPS);
    disk.work_off(&mut world);
    let inside = world.player(uid).unwrap().character.position;
    assert_eq!((inside.x, inside.layer), (600.0, copy.layer));

    let mut later = on_store(disk.0.clone(), RefData::default(), |_| {});
    let (_, uid) = enter(&mut later, "Ada");
    let c = &later.player(uid).unwrap().character;
    assert_eq!((c.position, c.gold), (entrance, 7));
}

/// The next login finds what the session before it did, even if none of it was
/// written yet when it came: it waits for its account behind the writing.
#[test]
fn a_login_reads_what_the_last_session_did() {
    let (mut world, disk, [(ada, uid), _]) = two();
    world.act(|world| change(world, uid, |c| c.gold = 77));
    walk(&mut world, ada, 1100);
    let there = world.player(uid).unwrap().character.position;
    world.disconnect(ada);

    let token = world.admit(ADA, "Ada").expect("nobody has the account");
    let session = log_in(&mut world, token, "Ada");
    assert_eq!(world.phase(session), Some(Phase::Loading(ADA)));
    world.receive(session, 0x7007, Bytes::from_static(&[0x02]));
    let early = Event::Rejected {
        session,
        opcode: 0x7007,
        len: 1,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [early]);
    assert_eq!(frames(&mut world, session), []);

    assert_eq!(disk.work_off(&mut world), 2);
    assert_eq!(world.phase(session), Some(Phase::Lobby(ADA)));
    assert_eq!(frames(&mut world, session), [(0xA103, vec![1])]);
    let loaded = world.characters(session).next().unwrap();
    assert_eq!((loaded.gold, loaded.position), (77, there));
}

/// From the moment an account is asked for until its session has ended, no
/// other session gets it, whatever tickets the gateway has given out.
#[test]
fn an_account_is_in_the_world_once() {
    let (mut world, disk, [(ada, _), _]) = two();
    world.disconnect(ada);
    let tickets = [(); 4].map(|()| world.admit(ADA, "Ada").unwrap());
    let refused = |world: &mut World, ticket: u32| {
        let session = log_in(world, ticket, "Ada");
        assert_eq!(frames(world, session), [(0xA103, vec![2, 3])]);
        assert_eq!(world.phase(session), Some(Phase::Closed));
        assert_eq!(world.admit(ADA, "Ada"), Err(NotAdmitted::Connected));
    };

    let first = log_in(&mut world, tickets[0], "Ada");
    refused(&mut world, tickets[1]);
    disk.work_off(&mut world);
    assert_eq!(world.phase(first), Some(Phase::Lobby(ADA)));
    refused(&mut world, tickets[2]);

    // The client stops reading and is cut off. Its session is still here.
    for _ in 0..=outbox::CAPACITY {
        world.send(first, Packet::LogoutSuccess(Default::default()));
    }
    assert!(world.take_events().contains(&Event::Overflowed(first)));
    refused(&mut world, tickets[3]);

    world.disconnect(first);
    assert!(world.admit(ADA, "Ada").is_ok());
}

/// A client that leaves while its account is read has nothing: the answer
/// comes for nobody, and the next login asks again.
#[test]
fn a_client_may_leave_while_its_account_is_read() {
    let (mut world, disk, [(ada, _), _]) = two();
    world.disconnect(ada);
    let token = world.admit(ADA, "Ada").unwrap();
    let gone = log_in(&mut world, token, "Ada");
    world.disconnect(gone);
    let token = world.admit(ADA, "Ada").expect("nobody has the account");
    let next = log_in(&mut world, token, "Ada");
    disk.work_off(&mut world);
    assert_eq!(world.phase(gone), None);
    assert_eq!(world.phase(next), Some(Phase::Lobby(ADA)));
}

/// What two lists share is left out of the comparison, which must not change
/// what comes of it: five hundred random steps of a character, each compared
/// with all of its rows as well.
#[test]
fn a_change_set_is_what_all_the_rows_say() {
    let mut chance = fastrand::Rng::with_seed(7);
    let mut counters = Counters::default();
    let mut was = character("Ada", 969.0, 1419.0);
    for _ in 0..500 {
        let mut now = was.clone();
        for _ in 0..chance.u8(0..4) {
            let slot = BAG_START + chance.u8(0..8);
            let skill = chance.u32(1..8);
            match chance.u8(0..6) {
                0 => now.gold += 1,
                1 => {
                    now.bag.retain(|item| item.slot != slot);
                    let at = chance.usize(0..=now.bag.len());
                    now.bag.insert(at, potions(slot, chance.u16(1..50)));
                }
                2 => now.bag.retain(|item| item.slot != slot),
                3 => chance.shuffle(&mut now.bag),
                4 if now.skills.contains(&skill) => now.skills.retain(|s| *s != skill),
                4 => now.skills.push(skill),
                _ => now.masteries = vec![(257, chance.u8(1..9)), (258, chance.u8(1..3))],
            }
            counters.number(now.items_mut());
        }
        let (mut before, mut after) = (Rows::default(), Rows::default());
        tables::add_change((&mut before, &mut after), ADA, &was, &now);
        let short = before.changes_to(after);
        let (mut before, mut after) = (Rows::default(), Rows::default());
        tables::add_character(&mut before, ADA, &was);
        tables::add_character(&mut after, ADA, &now);
        assert_eq!(short, before.changes_to(after));
        was = now;
    }
}

/// A store that cannot write any more.
struct Full;

impl Store for Full {
    fn read(
        &self,
        _: &'static rows::Table,
        _: &[(&'static str, rows::Value)],
    ) -> Result<Vec<rows::Row>, String> {
        Ok(Vec::new())
    }

    fn write(&self, _: &[Change]) -> Result<(), String> {
        Err("no space left".to_owned())
    }
}

/// Nothing is done after a change set that failed, or the store would have
/// what came later without what came before.
#[test]
fn the_storage_thread_ends_with_the_first_failure() {
    let (queue, orders) = mpsc::channel();
    let (asked, answered) = mpsc::channel();
    queue.send(Order::Write(7, Vec::new())).unwrap();
    let question = move |_: &dyn Store| {
        asked.send(()).unwrap();
        Ok(None)
    };
    queue.send(Order::Ask(Box::new(question))).unwrap();
    let ended = serve(&Full, orders, |_| {});
    let why = "change set 7 was not written: no space left";
    assert_eq!(ended, Err(why.to_owned()));
    assert!(answered.recv().is_err());
}

/// The world waits for a full queue as long as its patience lasts, and hears
/// of a storage thread that is gone.
#[test]
fn a_full_queue_is_waited_for() {
    let order = || Order::Write(1, Vec::new());
    let short = Duration::from_millis(20);
    let (queue, orders) = mpsc::sync_channel(1);
    assert_eq!(enqueue(&queue, order(), short), Ok(()));
    let started = Instant::now();
    assert!(enqueue(&queue, order(), short).is_err());
    assert!(started.elapsed() >= short);

    let slow = thread::spawn(move || {
        thread::sleep(short);
        orders.recv().unwrap();
        orders
    });
    assert_eq!(enqueue(&queue, order(), PATIENCE), Ok(()));
    drop(slow.join().unwrap());
    assert!(enqueue(&queue, order(), PATIENCE).is_err());
}
