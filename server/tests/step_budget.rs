//! The time `World::step` takes with a busy world. The step is the real one, on
//! the original's 1/30 s grid: movement, sight, AI, the timers (C-BESCHLUSS
//! 1.3, P4).
//!
//! The gate counts, it does not time: on a machine shared with other work the
//! 99th percentile of the step varied 10 to 22 % between runs of one build
//! (P4 sheet, outside the repository), too much for a limit of the measure plus 20 %.
//! What a step costs in work does not vary: the allocations it makes and the
//! frames it queues. The wall clock is printed, with a warning above
//! [`Budget::p99_us`], and never fails the test.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest, MovementRequest};
use packets::region::is_dungeon;
use packets::Packet;
use server::ground::Ground;
use server::refdata::RefData;
use server::store::{login, Character, MemoryStore, Position};
use server::world::{Phase, SessionId, World};

mod common;
use common::level_10;

const REGION: u16 = 25000;
/// A character starts a walk to a new place every 3 s, each at its own phase.
const WALK_EVERY: usize = 90;

/// `columns` by `rows` regions, from `first` on to the east and the north.
fn regions(first: u16, columns: u16, rows: u16) -> Vec<u16> {
    let row = |row| (0..columns).map(move |column| first + column + row * 256);
    (0..rows).flat_map(row).collect()
}

/// A world to step through, with characters in the game who walk about.
struct Load {
    world: World,
    sessions: Vec<SessionId>,
    /// The allocations that the arrival of each took, when it is shown to all who
    /// stand there and they to it.
    arrivals: Vec<u64>,
    /// Where characters and monsters stand at first, dealt out in turn.
    regions: Vec<u16>,
    /// How many regions to the east of its own a character walks to.
    east: u16,
    chance: fastrand::Rng,
}

/// What a step may cost, the 99th percentile and the most of each count: the
/// measured value plus 20 % (C-BESCHLUSS 1.3). Seed 1 gives the same counts to
/// the unit in every run (the sheet is outside the repository).
struct Budget {
    allocations: (u64, u64),
    frames: (u64, u64),
    /// The step's wall clock above which the test warns.
    p99_us: u64,
}

/// The system allocator, counting the allocations made.
struct Counting;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The count is the process's, so one test steps at a time.
static ALONE: Mutex<()> = Mutex::new(());

/// With so many HP that no monster kills it while the test runs.
fn character(name: &str, region: u16) -> Character {
    let new = level_10(name);
    let position = Position {
        region,
        z: 969.0,
        ..new.position
    };
    let hp = 1_000_000_000;
    Character {
        position,
        hp,
        ..new
    }
}

/// A player's model (type ids 1/1) and a monster's (1/2/1) with their walk and
/// run speeds, the monster with its HP.
fn refdata() -> RefData {
    let row = |id: &str, tid: [&str; 3], (walk, run): (&str, &str), hp: &str| {
        let mut row = vec![String::from("0"); 105];
        (row[1], row[9], row[10], row[11]) =
            (id.into(), tid[0].into(), tid[1].into(), tid[2].into());
        (row[46], row[47], row[59]) = (walk.into(), run.into(), hp.into());
        row.join("\t")
    };
    let rows = [
        row("1907", ["1", "1", "0"], ("16", "50"), "0"),
        row("1933", ["1", "2", "1"], ("8", "22"), "54"),
    ];
    let mut refdata = RefData::default();
    refdata.add_characters(&rows.join("\n")).unwrap();
    refdata
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

/// Account `n`'s character in the game, as its client gets it there, and what
/// [`Load::arrivals`] holds of it.
fn enter(world: &mut World, store: &MemoryStore, n: usize) -> (SessionId, u64) {
    let user = format!("u{n}");
    let account = login(store, &user, &user).unwrap();
    let token = world.admit(account, &user).unwrap();
    let s = world.connect();
    let login = AgentLoginRequest {
        token,
        username: user,
        password: String::new(),
        content_id: 22,
        mac_address: [0; 6],
    };
    send(world, s, Packet::AgentLoginRequest(login));
    world.receive(s, 0x7007, Bytes::from_static(&[0x02]));
    let join = CharacterJoinRequest {
        character_name: format!("P{n}"),
    };
    send(world, s, Packet::CharacterJoinRequest(join));
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    world.receive(s, 0x3012, Bytes::new());
    let arrival = ALLOCATIONS.load(Ordering::Relaxed) - before;
    assert!(matches!(world.phase(s), Some(Phase::Game { .. })));
    (s, arrival)
}

impl Load {
    /// A world with `characters` in the game and no monsters yet. A login takes
    /// tens of milliseconds, so a test logs them in once. They came all in the same step,
    /// and here the one is over in which nobody is untouchable any more.
    fn new(characters: usize, regions: Vec<u16>, east: u16) -> Self {
        let mut load = Self::later(0, refdata(), characters, regions, east);
        (0..200).for_each(|_| load.world.step());
        load
    }

    /// Characters who have just come, in a world with the nests of `refdata`, which had
    /// `age` steps to fill up.
    fn later(
        age: usize,
        refdata: RefData,
        characters: usize,
        regions: Vec<u16>,
        east: u16,
    ) -> Self {
        let mut store = MemoryStore::default();
        for n in 0..characters {
            let user = format!("u{n}");
            let home = regions[n % regions.len()];
            store.add_account(&user, &user, vec![character(&format!("P{n}"), home)]);
        }
        let store = Arc::new(store);
        let mut world = World::seeded(store.clone(), refdata, 1);
        (0..age).for_each(|_| world.step());
        let enter = |n| enter(&mut world, &store, n);
        let (sessions, arrivals) = (0..characters).map(enter).unzip();
        // As on a server: the step gives its orders and does not do them.
        world.take_store();
        Load {
            world,
            sessions,
            arrivals,
            regions,
            east,
            chance: fastrand::Rng::with_seed(2),
        }
    }

    /// Adds `monsters`.
    fn place(&mut self, monsters: usize) {
        for n in 0..monsters {
            let at = Position::at(
                self.regions[n % self.regions.len()],
                100.0 + self.chance.f32() * 1700.0,
                0.0,
                100.0 + self.chance.f32() * 1700.0,
            );
            let placed = self.world.place_monster(1933, at);
            placed.expect("1933 is a monster model");
        }
    }

    /// Takes `steps` steps and holds what each cost against `budget`.
    fn check(&mut self, steps: usize, budget: &Budget) {
        let mut times = Vec::with_capacity(steps);
        let mut allocations = Vec::with_capacity(steps);
        let mut frames = Vec::with_capacity(steps);
        for step in 0..steps {
            for n in 0..self.sessions.len() {
                if step % WALK_EVERY == n % WALK_EVERY {
                    self.walk_on(self.sessions[n]);
                }
                self.world.take_frames(self.sessions[n]);
            }
            let before = ALLOCATIONS.load(Ordering::Relaxed);
            let started = Instant::now();
            self.world.step();
            times.push(started.elapsed().as_micros() as u64);
            allocations.push(ALLOCATIONS.load(Ordering::Relaxed) - before);
            let sent = self.sessions.iter();
            let sent = sent.map(|&s| self.world.take_frames(s).len() as u64);
            frames.push(sent.sum());
            self.world.take_events();
            self.world.take_orders();
        }
        eprintln!(
            "step_budget: {steps} steps, {} characters, {} monsters",
            self.sessions.len(),
            self.world.monsters().count()
        );
        let (p99_us, _) = spread("wall clock us", times);
        if p99_us > budget.p99_us {
            eprintln!("  WARNING the 99th percentile is over {} us", budget.p99_us);
        }
        let within = |cost: (u64, u64), most: (u64, u64)| cost.0 <= most.0 && cost.1 <= most.1;
        let allocations = spread("allocations", allocations);
        let frames = spread("frames", frames);
        assert!(within(allocations, budget.allocations), "allocations");
        assert!(within(frames, budget.frames), "frames");
    }

    /// The character of `session` sets out for a place [`Load::east`] of its
    /// region.
    fn walk_on(&mut self, session: SessionId) {
        let Some(Phase::Game { uid, .. }) = self.world.phase(session) else {
            panic!("the session is in the game");
        };
        let at = self.world.player(uid).unwrap().character.position.region;
        let walk = MovementRequest::ToLocation {
            region: at + self.east,
            x: self.chance.i32(100..1800),
            y: 0,
            z: self.chance.i32(100..1800),
        };
        send(&mut self.world, session, Packet::MovementRequest(walk));
    }
}

/// Prints the spread of `cost` over the steps; its 99th percentile and the most.
fn spread(name: &str, mut cost: Vec<u64>) -> (u64, u64) {
    cost.sort_unstable();
    let percentile = |p: usize| cost[(cost.len() * p / 100).min(cost.len() - 1)];
    let (p50, p99, max) = (percentile(50), percentile(99), percentile(100));
    eprintln!("  {name}: p50 {p50} p99 {p99} max {max}");
    (p99, max)
}

/// 200 characters and 1,000 monsters in one region, of which a character sees
/// at most a quarter, for five minutes.
#[test]
fn the_step_of_a_busy_world_stays_within_its_budget() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut load = Load::new(200, vec![REGION], 0);
    // They all arrive at one place: the last is shown 199 others, and they it.
    let (_, most) = spread("allocations of an arrival", load.arrivals.clone());
    assert!(most <= 3_084, "an arrival"); // measured 2,570
    load.place(1_000);
    let budget = Budget {
        allocations: (5_915, 11_756), // measured 4,929 and 9,796
        frames: (1_648, 2_391),       // measured 1,373 and 1,992
        // The highest of fifteen runs on a shared machine (1,249), plus 20 %.
        p99_us: 1_499,
    };
    load.check(9_000, &budget);
}

/// 1,000 characters who walk over all of a world as large as the user's data,
/// which has monsters in 1,387 regions, so that nearly every monster is awake.
/// First with one for each of the 12,110 monster rows of its `npcpos.txt`, then
/// with as many as the nests of the original's server hold together.
#[test]
fn the_step_of_the_whole_world_stays_within_its_budget() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut load = Load::new(1_000, regions(REGION - 20 * 256, 40, 35), 1);
    load.place(12_110);
    let one_a_row = Budget {
        allocations: (948, 1_040), // measured 790 and 866
        frames: (99, 128),         // measured 82 and 106
        p99_us: 3_300,
    };
    load.check(900, &one_a_row);
    load.place(53_895 - 12_110);
    let every_nest_full = Budget {
        allocations: (2_672, 3_126), // measured 2,226 and 2,605
        frames: (174, 184),          // measured 145 and 153
        p99_us: 3_300,
    };
    load.check(900, &every_nest_full);
}

/// The same characters among the monsters of the user's data
/// (OPENROAD_TEXTDATA_DIR), five minutes after the start, when its nests are
/// full. Up to six monsters are after each of them. With the user's archive as
/// well (SRO_PK2_PATH and its key) they walk on its ground.
#[test]
#[ignore = "needs the user's data: OPENROAD_TEXTDATA_DIR=<textdata> cargo test -p server --test step_budget -- --ignored"]
fn the_step_among_the_users_monsters_stays_within_its_budget() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let textdata = std::env::var("OPENROAD_TEXTDATA_DIR").expect("OPENROAD_TEXTDATA_DIR");
    let mut refdata = RefData::load(Path::new(&textdata)).expect("the textdata loads");
    if let Ok(folder) = std::env::var("SRO_PK2_PATH") {
        let ground = Ground::read(Path::new(&folder), &refdata.regions);
        refdata.ground = ground.expect("the ground loads");
    }
    let regions = refdata.nests.iter().map(|nest| nest.position.region);
    let regions: BTreeSet<u16> = regions.filter(|region| !is_dungeon(*region)).collect();
    let regions = regions.into_iter().collect();
    let mut load = Load::later(9_000, refdata, 1_000, regions, 1);
    // They come all at once and wake the whole world.
    let arriving = Budget {
        allocations: (11_621, 12_894), // measured 9,684 and 10,745
        frames: (786, 892),            // measured 655 and 743
        p99_us: 3_300,
    };
    load.check(900, &arriving);
    let settled = Budget {
        allocations: (1_572, 1_808), // measured 1,310 and 1,506
        frames: (102, 137),          // measured 85 and 114
        p99_us: 3_300,
    };
    load.check(900, &settled);
}

/// Monsters with no character near cost nothing: with 200,000 of them the
/// step takes as long as without. One that looked at each would take
/// milliseconds, so the limit leaves room for any machine.
#[test]
fn a_sleeping_monster_costs_nothing() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut world = Load::new(1, vec![REGION], 0).world;
    for n in 0..200_000_u32 {
        let at = Position::at(REGION + 10 + (n % 30) as u16, 960.0, 0.0, 960.0);
        world.place_monster(1933, at).unwrap();
    }
    let step = |_| {
        let started = Instant::now();
        world.step();
        started.elapsed()
    };
    let mut times: Vec<Duration> = (0..100).map(step).collect();
    times.sort_unstable();
    assert!(times[50] < Duration::from_micros(200), "{:?}", times[50]);
}
