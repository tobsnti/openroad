//! The time `World::step` takes with a busy world: 200 characters in the game
//! and 1,000 monsters, all in one block of nine regions so that every
//! character sees most of them, run for 9,000 steps (five minutes of the
//! original's 1/30 s grid). The step is the real one: movement, sight, AI,
//! the timers (C-BESCHLUSS 1.3, P4).
//!
//! The gate counts, it does not time: on a machine shared with other work the
//! 99th percentile of the step varied 10 to 22 % between runs of one build
//! (P4 sheet, outside the repository), too much for a limit of the measure plus 20 %.
//! What a step costs in work does not vary: the allocations it makes and the
//! frames it queues. The wall clock is printed, with a warning above
//! [`P99_WARN_US`], and never fails the test.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest, MovementRequest};
use packets::Packet;
use server::refdata::RefData;
use server::store::{login, Character, MemoryStore, Position, Storage, Store};
use server::world::{Phase, SessionId, World};

const REGION: u16 = 25000;
const PLAYERS: usize = 200;
const MONSTERS: usize = 1_000;
const STEPS: usize = 9_000;
/// A character starts a walk to a new place every 3 s, each at its own phase.
const WALK_EVERY: usize = 90;
/// The nine regions of the block, a 3 by 3 around [`REGION`].
fn block() -> impl Iterator<Item = u16> {
    (0..3).flat_map(|row| (0..3).map(move |col| REGION + col + row * 256))
}

/// What the step may cost, each the measured value plus 20 % (C-BESCHLUSS 1.3).
/// Measured with this test as it stands, seed 1, in five runs that gave the
/// same counts to the unit (the sheet is outside the repository).
const ALLOCATIONS_P99: u64 = 2_588; // measured 2,156
const ALLOCATIONS_MAX: u64 = 4_181; // measured 3,484
const FRAMES_P99: u64 = 596; // measured 496
const FRAMES_MAX: u64 = 1_013; // measured 844
/// Above this 99th percentile of the step's wall clock the test warns: the
/// highest of fifteen runs on a shared machine (1,249 us), plus 20 %.
const P99_WARN_US: u64 = 1_499;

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

fn character(name: &str, region: u16) -> Character {
    Character {
        id: 0,
        name: name.to_owned(),
        ref_id: 1907,
        scale: 0x22,
        level: 10,
        max_level: 10,
        exp: 0,
        skill_exp: 0,
        gold: 0,
        skill_points: 0,
        strength: 20,
        intellect: 20,
        stat_points: 0,
        hp: 1000,
        mp: 1000,
        inventory_size: 109,
        masteries: Vec::new(),
        skills: Vec::new(),
        position: Position {
            region,
            x: 969.0,
            y: 0.0,
            z: 969.0,
            heading: 0,
        },
        return_point: 2094,
        returned_from: None,
        died_at: None,
        equipment: Vec::new(),
        avatar: Vec::new(),
        bag: Vec::new(),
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

/// Account `n`'s character in the game, as its client gets it there.
fn enter(world: &mut World, store: &MemoryStore, n: usize) -> SessionId {
    let user = format!("u{n}");
    let account = login(store, &user, &user).unwrap();
    let token = world
        .admit(
            account,
            &user,
            store.characters(account),
            Storage::default(),
        )
        .unwrap();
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
    world.receive(s, 0x3012, Bytes::new());
    assert!(matches!(world.phase(s), Some(Phase::Game { .. })));
    s
}

/// The `p`th percentile (0 to 100) of the sorted `values`.
fn percentile<T: Copy>(values: &[T], p: usize) -> T {
    values[(values.len() * p / 100).min(values.len() - 1)]
}

#[test]
fn the_step_of_a_busy_world_stays_within_its_budget() {
    let regions: Vec<u16> = block().collect();
    let mut store = MemoryStore::default();
    for n in 0..PLAYERS {
        let region = regions[n % regions.len()];
        store.add_account(
            &format!("u{n}"),
            &format!("u{n}"),
            vec![character(&format!("P{n}"), region)],
        );
    }
    let store = Arc::new(store);
    let mut world = World::seeded(store.clone(), refdata(), 1);
    let sessions: Vec<SessionId> = (0..PLAYERS).map(|n| enter(&mut world, &store, n)).collect();
    let mut chance = fastrand::Rng::with_seed(2);
    for n in 0..MONSTERS {
        let at = Position {
            region: regions[n % regions.len()],
            x: 100.0 + chance.f32() * 1700.0,
            y: 0.0,
            z: 100.0 + chance.f32() * 1700.0,
            heading: 0,
        };
        world
            .place_monster(1933, at)
            .expect("1933 is a monster model");
    }
    for &s in &sessions {
        world.take_frames(s);
    }

    let mut times = Vec::with_capacity(STEPS);
    let mut allocations = Vec::with_capacity(STEPS);
    let mut frames = Vec::with_capacity(STEPS);
    for step in 0..STEPS {
        for (n, &s) in sessions.iter().enumerate() {
            if step % WALK_EVERY == n % WALK_EVERY {
                let walk = MovementRequest::ToLocation {
                    region: regions[n % regions.len()],
                    x: chance.i32(100..1800),
                    y: 0,
                    z: chance.i32(100..1800),
                };
                send(&mut world, s, Packet::MovementRequest(walk));
            }
            world.take_frames(s);
        }
        let before = ALLOCATIONS.load(Ordering::Relaxed);
        let started = Instant::now();
        world.step();
        times.push(started.elapsed());
        allocations.push(ALLOCATIONS.load(Ordering::Relaxed) - before);
        frames.push(
            sessions
                .iter()
                .map(|&s| world.take_frames(s).len() as u64)
                .sum::<u64>(),
        );
        world.take_events();
        world.take_commits();
    }

    times.sort();
    allocations.sort();
    frames.sort();
    let p99_us = percentile(&times, 99).as_micros() as u64;
    eprintln!(
        "step_budget: {STEPS} steps, {PLAYERS} characters, {MONSTERS} monsters\n  wall clock us: p50 {} p99 {p99_us} max {}\n  allocations:   p50 {} p99 {} max {}\n  frames:        p50 {} p99 {} max {}",
        percentile(&times, 50).as_micros(),
        times[times.len() - 1].as_micros(),
        percentile(&allocations, 50),
        percentile(&allocations, 99),
        allocations[allocations.len() - 1],
        percentile(&frames, 50),
        percentile(&frames, 99),
        frames[frames.len() - 1],
    );
    if p99_us > P99_WARN_US {
        eprintln!("step_budget: WARNING the step's p99 is {p99_us} us, over {P99_WARN_US} us");
    }
    assert!(
        percentile(&allocations, 99) <= ALLOCATIONS_P99,
        "allocations, p99"
    );
    assert!(
        allocations[allocations.len() - 1] <= ALLOCATIONS_MAX,
        "allocations, max"
    );
    assert!(percentile(&frames, 99) <= FRAMES_P99, "frames, p99");
    assert!(frames[frames.len() - 1] <= FRAMES_MAX, "frames, max");
}
