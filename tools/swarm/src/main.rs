//! `swarm`: bots that log in to a server on this machine and stand in its world.
//!
//! Idea: a second player used to be a whole client; a bot is a program that
//! speaks the protocol (`link.rs`), logs in like a client (`bot.rs`) and then
//! does what a scene says (`scene.rs`). The bots are programs, not players.
//!
//! ```text
//! swarm run --welt <fixture.json> [--bots N] [--verhalten platz | --scene FILE]
//!           [--host 127.0.0.1] [--port 4011] [--first K] [--prefix schwarm]
//!           [--hold SECONDS] [--pause-ms 50] [--admin SOCKET]
//! swarm welt --bots N [--per-square 2] [--vorlage FILE] > world.json
//! swarm welt --scene FILE [--vorlage FILE] > world.json
//! ```
//! It logs in the accounts of the world file the server got (`accounts.rs`), one
//! every `--pause-ms` (20 a second: the handshake has a time limit), lets them
//! act for `--hold` seconds after the last one and prints one line a second:
//! bots in the world, failures, packets and bytes in and out, and in a fight how
//! many of each side stand. Bots that hunt learn from the server's admin socket
//! where the monsters are, those that play a match who is in which team, those
//! that have a job or cast every skill where they are themselves, and shoppers
//! where the merchants stand. What merchants sell and what a skill needs is read
//! from the textdata folder in `OPENROAD_TEXTDATA_DIR`. A SIGTERM ends it.

mod ablauf;
mod academies;
mod accounts;
mod bot;
mod fight;
mod groups;
mod guilds;
mod jobs;
mod link;
mod matches;
mod probe;
mod scene;
mod shops;
mod sieges;
mod skills;
mod welt;
mod worlds;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ablauf::{Board, Runner, Step};
use accounts::Account;
use bot::{Bot, Timings};
use fight::{Field, Fighter, Rules};
use jobs::{Jobs, Worker};
use scene::Scene;
use shops::{Shopper, Town};
use skills::{Pupil, Skills};

/// The scenes that come with the program, by the name `--verhalten` takes.
const SCENES: [(&str, &str); 11] = [
    ("platz", include_str!("../szenen/platz.toml")),
    ("hof", include_str!("../szenen/hof.toml")),
    ("verteilt", include_str!("../szenen/verteilt.toml")),
    ("menge", include_str!("../szenen/menge.toml")),
    ("party", include_str!("../szenen/party.toml")),
    ("gruppen", include_str!("../szenen/gruppen.toml")),
    ("jagdgruppe", include_str!("../szenen/jagdgruppe.toml")),
    ("akademie", include_str!("../szenen/akademie.toml")),
    ("gilde", include_str!("../szenen/gilde.toml")),
    ("faehigkeiten", include_str!("../szenen/faehigkeiten.toml")),
    ("laden", include_str!("../szenen/laden.toml")),
];

#[derive(Default)]
struct Stats {
    in_world: AtomicU64,
    failed: AtomicU64,
    packets_in: AtomicU64,
    packets_out: AtomicU64,
    bytes_in: AtomicU64,
    bytes_out: AtomicU64,
    actions: Mutex<[u64; 5]>,
    timings: Mutex<Vec<Timings>>,
    failures: Mutex<Vec<String>>,
    /// Bots that are in the world or gave up on the way in.
    settled: AtomicU64,
    /// When the last of them settled: the clock of a scene that starts `ready`.
    ready_at: Mutex<Option<Instant>>,
}

struct Options {
    address: SocketAddr,
    accounts: Vec<Account>,
    hold: Duration,
    pause: Duration,
    scene: Scene,
    /// What the bots of a fight know of each other.
    field: Option<Arc<Field>>,
    admin: Option<String>,
    /// What the bots of an ablauf know of each other.
    board: Option<Arc<Board>>,
    /// What the bots with a job share.
    jobs: Option<Arc<Jobs>>,
    skills: Option<Arc<Skills>>,
    /// Where the bots go shopping.
    town: Option<Arc<Town>>,
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut host: IpAddr = "127.0.0.1".parse().expect("a literal");
    let (mut port, mut bots, mut first, mut hold, mut pause) =
        (4011u16, None, 0usize, 10u64, 50u64);
    let (mut welt, mut prefix, mut admin) = (None, None, None);
    let mut scene = SCENES[0].1.to_owned();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let value = it.next().ok_or(format!("{flag} needs a value"))?;
        let bad = |_| format!("{flag}: {value} is no number");
        match flag.as_str() {
            "--host" => {
                host = value
                    .parse()
                    .map_err(|_| format!("--host: {value} is no address"))?
            }
            "--port" => port = value.parse().map_err(bad)?,
            "--bots" => bots = Some(value.parse().map_err(bad)?),
            "--first" => first = value.parse().map_err(bad)?,
            "--hold" => hold = value.parse().map_err(bad)?,
            "--pause-ms" => pause = value.parse().map_err(bad)?,
            "--welt" => welt = Some(value.clone()),
            "--prefix" => prefix = Some(value.clone()),
            "--admin" => admin = Some(value.clone()),
            "--verhalten" => {
                let known = SCENES.iter().find(|(name, _)| name == value);
                scene = known
                    .ok_or(format!(
                        "--verhalten: {value} is not one of the built-in scenes"
                    ))?
                    .1
                    .to_owned();
            }
            "--scene" => {
                scene = std::fs::read_to_string(value).map_err(|e| format!("{value}: {e}"))?
            }
            _ => return Err(format!("unknown flag {flag}")),
        }
    }
    let welt = welt.ok_or("--welt <fixture.json> is needed: the accounts come from it")?;
    let text = std::fs::read_to_string(&welt).map_err(|e| format!("{welt}: {e}"))?;
    let fixture = serde_json::from_str(&text).map_err(|e| format!("{welt}: {e}"))?;
    let scene = Scene::parse(&scene)?;
    let crowd = scene.jobs.as_ref().map(jobs::Rules::crowd);
    let crowd = crowd.or(scene.skills.as_ref().map(skills::Rules::crowd));
    let (all_bots, all_prefixes) = crowd.unwrap_or((1, "schwarm".to_owned()));
    let (bots, prefix) = (bots.unwrap_or(all_bots), prefix.unwrap_or(all_prefixes));
    let all = accounts::from_fixture(&fixture, &prefix)?;
    let accounts: Vec<Account> = all.into_iter().skip(first).take(bots).collect();
    if accounts.len() < bots {
        return Err(format!(
            "{welt} has {} accounts named {prefix}* from #{first} on, not {bots}",
            accounts.len()
        ));
    }
    if admin.is_none() && scene.fight.as_ref().is_some_and(Rules::hunts) {
        return Err("--admin <socket> is needed: it knows the monsters to hunt".to_owned());
    }
    if admin.is_none() && scene.fight.as_ref().is_some_and(Rules::has_teams) {
        return Err("--admin <socket> is needed: it knows who is in which team".to_owned());
    }
    let mut steps = scene.ablauf.iter().flat_map(|role| &role.steps);
    if admin.is_none() && steps.any(Step::needs_admin) {
        return Err("--admin <socket> is needed: it knows what no packet tells a bot".to_owned());
    }
    if admin.is_none() && (scene.jobs.is_some() || scene.skills.is_some()) {
        return Err("--admin <socket> is needed: it knows where everybody is".to_owned());
    }
    let town = scene.shops.as_ref().map(|rules| {
        let admin = admin.as_ref();
        let admin = admin.ok_or("--admin <socket> is needed: it knows where the merchants are")?;
        let textdata = std::env::var("OPENROAD_TEXTDATA_DIR");
        let textdata = textdata.map_err(|e| format!("OPENROAD_TEXTDATA_DIR, the prices: {e}"))?;
        Town::new(rules, Path::new(&textdata), admin)
    });
    let town = town.transpose()?.map(Arc::new);
    let field = scene.fight.as_ref();
    let field = field.map(|rules| Arc::new(Field::new(rules, &accounts)));
    let board = (!scene.ablauf.is_empty()).then(|| {
        let mut board = Board::new(accounts.len());
        board.admin.socket.clone_from(&admin);
        board.siege.rules.clone_from(&scene.siege);
        board.worlds.rules.clone_from(&scene.world);
        Arc::new(board)
    });
    let jobs = scene.jobs.as_ref().map(|rules| Arc::new(Jobs::new(rules)));
    let skills = match &scene.skills {
        Some(rules) => Some(Arc::new(Skills::new(rules, &skills::read()?))),
        None => None,
    };
    Ok(Options {
        address: SocketAddr::new(host, port),
        accounts,
        hold: Duration::from_secs(hold),
        pause: Duration::from_millis(pause),
        scene,
        field,
        admin,
        board,
        jobs,
        skills,
        town,
    })
}

fn fail(stats: &Stats, who: &str, why: String) {
    stats
        .failures
        .lock()
        .expect("failures")
        .push(format!("{who}: {why}"));
}

/// Watches the world for the bots in a thread of its own. Once `watch` ends, they go by what it
/// saw last until the run is over, so that counts as a failure and is told at once.
fn follow(
    stats: &Arc<Stats>,
    what: &'static str,
    watch: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> JoinHandle<()> {
    let stats = Arc::clone(stats);
    std::thread::spawn(move || {
        if let Err(why) = watch() {
            println!("{what}: {why}");
            stats.failed.fetch_add(1, Ordering::Relaxed);
            fail(&stats, what, why);
        }
    })
}

/// A bot is in the world or has given up; the last one to settle announces `bereit`.
fn settle(stats: &Stats, total: usize) {
    if stats.settled.fetch_add(1, Ordering::SeqCst) + 1 == total as u64 {
        *stats.ready_at.lock().expect("ready_at") = Some(Instant::now());
        println!("bereit {}", stats.in_world.load(Ordering::SeqCst));
    }
}

fn run_bot(number: usize, options: &Options, stats: &Stats, until: Instant) {
    let account = &options.accounts[number];
    let total = options.accounts.len();
    let scene = &options.scene;
    let mut bot = match Bot::enter(options.address, account, number, scene) {
        Ok(bot) => bot,
        Err(why) => {
            stats.failed.fetch_add(1, Ordering::Relaxed);
            fail(stats, &account.user, why);
            return settle(stats, total);
        }
    };
    stats.in_world.fetch_add(1, Ordering::SeqCst);
    stats.timings.lock().expect("timings").push(bot.timings);
    let fight = scene.fight.as_ref().zip(options.field.as_ref());
    bot.fighter = fight.and_then(|(rules, field)| Fighter::new(rules, field, number, account));
    let board = options.board.as_ref();
    bot.ablauf = board.map(|board| Runner::new(scene, board, number, &bot.name));
    let jobs = options.jobs.as_ref();
    bot.worker = jobs.and_then(|jobs| Worker::new(jobs, number, account));
    let skills = options.skills.as_ref();
    bot.pupil = skills.and_then(|skills| Pupil::new(skills, account));
    let town = options.town.as_ref();
    bot.shopper = town.map(|town| Shopper::new(town, scene, number, &bot.name));
    if let Err(why) = bot.start(scene) {
        fail(stats, &bot.name, why);
    }
    settle(stats, total);
    let beats = scene.weights.total() > 0;
    let (mut counted, mut next_act) = ([0; 4], Instant::now());
    let is_over = |now| {
        board.is_some_and(|board| {
            let is_through = || board.worlds.rules.is_some() && board.is_through(scene);
            board.siege.is_over(now) || is_through()
        })
    };
    while Instant::now() < until && !is_over(Instant::now()) {
        let now = Instant::now();
        let ready = *stats.ready_at.lock().expect("ready_at");
        if let Err(why) = bot
            .play_probe(now)
            .and_then(|()| bot.play_script(now, scene, ready))
            .and_then(|()| bot.fight(now, scene, ready))
            .and_then(|()| bot.play_ablauf(now, scene, ready))
            .and_then(|()| bot.shop(now, scene, ready))
        {
            fail(stats, &bot.name, why);
        }
        if beats && now >= next_act {
            match bot.act(scene) {
                Ok(action) => stats.actions.lock().expect("actions")[action as usize] += 1,
                Err(why) => fail(stats, &bot.name, why),
            }
            let beat = scene.beat_ms * 2 / 3;
            next_act = Instant::now() + Duration::from_millis(beat + bot.jitter(beat));
        }
        if let Err(why) = bot.listen(Duration::from_millis(100)) {
            stats.in_world.fetch_sub(1, Ordering::Relaxed);
            stats.failed.fetch_add(1, Ordering::Relaxed);
            return fail(stats, &bot.name, format!("in the world: {why}"));
        }
        let link = &bot.link;
        let now = [
            link.received,
            link.sent,
            link.bytes_received,
            link.bytes_sent,
        ];
        let totals = [
            &stats.packets_in,
            &stats.packets_out,
            &stats.bytes_in,
            &stats.bytes_out,
        ];
        for ((total, now), before) in totals.into_iter().zip(now).zip(counted) {
            total.fetch_add(now - before, Ordering::Relaxed);
        }
        counted = now;
    }
    let _ = bot.number();
}

fn run(options: Options) {
    let stats = Arc::new(Stats::default());
    let options = Arc::new(options);
    let bots = options.accounts.len();
    println!("scene {}: {bots} bots", options.scene.name);
    let until = Instant::now() + options.pause * bots as u32 + options.hold;
    let started = Instant::now();
    let report = {
        let (stats, field) = (Arc::clone(&stats), options.field.clone());
        let standing = move || Some(format!(" standing={:?}", field.as_ref()?.standing()));
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            println!(
                "t={} in_world={} failed={} packets_in={} packets_out={} bytes_in={} bytes_out={}{}",
                started.elapsed().as_secs(),
                stats.in_world.load(Ordering::Relaxed),
                stats.failed.load(Ordering::Relaxed),
                stats.packets_in.load(Ordering::Relaxed),
                stats.packets_out.load(Ordering::Relaxed),
                stats.bytes_in.load(Ordering::Relaxed),
                stats.bytes_out.load(Ordering::Relaxed),
                standing().unwrap_or_default(),
            );
        })
    };
    if let Some((field, admin)) = options.field.clone().zip(options.admin.clone()) {
        follow(&stats, "the monsters", move || field.watch(&admin));
    }
    if let Some((jobs, admin)) = options.jobs.clone().zip(options.admin.clone()) {
        follow(&stats, "the jobs", move || jobs.watch(&admin));
    }
    if let Some((skills, admin)) = options.skills.clone().zip(options.admin.clone()) {
        follow(&stats, "the skills", move || skills.watch(&admin));
    }
    let board = options.board.clone();
    let board = board.filter(|board| board.siege.rules.is_some());
    if let Some((board, admin)) = board.zip(options.admin.clone()) {
        follow(&stats, "the siege", move || board.siege.watch(&admin));
    }
    let board = options.board.clone();
    let board = board.filter(|board| board.worlds.rules.is_some());
    if let Some((board, admin)) = board.zip(options.admin.clone()) {
        follow(&stats, "the worlds", move || board.worlds.watch(&admin));
    }
    let mut threads = Vec::new();
    let pause = options.pause;
    for number in 0..bots {
        let (stats, options) = (Arc::clone(&stats), Arc::clone(&options));
        threads.push(std::thread::spawn(move || {
            run_bot(number, &options, &stats, until)
        }));
        std::thread::sleep(pause);
    }
    for thread in threads {
        let _ = thread.join();
    }
    if let Some(board) = &options.board {
        board.print(&options.scene);
    }
    if let Some(jobs) = &options.jobs {
        jobs.print();
    }
    if let Some(skills) = &options.skills {
        skills.print();
    }
    let _ = report;
    let failures = stats.failures.lock().expect("failures");
    for failure in failures.iter().take(10) {
        println!("failed: {failure}");
    }
    for (count, why) in kinds(&failures).iter().take(10) {
        println!("failures {count}: {why}");
    }
    let [stand, walk, sit, say, emote] = *stats.actions.lock().expect("actions");
    println!("actions: stand {stand} walk {walk} sit {sit} say {say} emote {emote}");
    let timings = stats.timings.lock().expect("timings");
    let ms = |pick: fn(&Timings) -> Duration| {
        let mut all: Vec<u128> = timings.iter().map(|t| pick(t).as_millis()).collect();
        all.sort_unstable();
        let at = |i: usize| all.get(i).copied().unwrap_or(0);
        let last = all.len().saturating_sub(1);
        (at(0), at(all.len() / 2), at(last * 99 / 100), at(last))
    };
    let (g, a, j) = (ms(|t| t.gateway), ms(|t| t.agent), ms(|t| t.join));
    println!("log-in ms (min/median/p99/max): gateway {g:?} agent {a:?} join {j:?}");
    let shopped = options.town.as_ref().is_none_or(|town| town.print(bots));
    let board = options.board.as_ref();
    let is_taken = board.is_none_or(|board| board.siege.print(board));
    let is_through = |board: &Arc<Board>| board.worlds.print(board.is_through(&options.scene));
    let is_seen = board.is_none_or(is_through);
    let all_in = stats.failed.load(Ordering::Relaxed) == 0;
    std::process::exit(i32::from(!(all_in && shopped && is_taken && is_seen)));
}

/// How often each reason stands in `failures` ("who: why"), the most frequent first.
fn kinds(failures: &[String]) -> Vec<(usize, &str)> {
    let mut counted: HashMap<&str, usize> = HashMap::new();
    for failure in failures {
        let why = failure
            .split_once(": ")
            .map_or(failure.as_str(), |(_, why)| why);
        *counted.entry(why).or_default() += 1;
    }
    let mut kinds: Vec<(usize, &str)> = counted.into_iter().map(|(why, n)| (n, why)).collect();
    kinds.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    kinds
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("run") => match options(&args[1..]) {
            Ok(options) => run(options),
            Err(why) => {
                eprintln!("swarm: {why}");
                std::process::exit(2);
            }
        },
        Some("welt") => match welt::options(&args[1..]).and_then(|o| welt::build(&o)) {
            Ok(world) => println!("{world:#}"),
            Err(why) => {
                eprintln!("swarm: {why}");
                std::process::exit(2);
            }
        },
        _ => {
            eprintln!("usage: swarm run --welt <fixture.json> [--bots N] [--verhalten platz | --scene FILE] [--host H] [--port P] [--first K] [--prefix P] [--hold S] [--pause-ms MS]");
            eprintln!("       swarm welt --bots N [--per-square 2] [--vorlage FILE] > world.json");
            eprintln!("       swarm welt --scene FILE [--vorlage FILE] > world.json");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_count_by_reason_the_most_frequent_first() {
        let failures = [
            "schwarm001: agent: no answer in time",
            "schwarm002: in the world: the server closed the connection",
            "schwarm003: agent: no answer in time",
        ]
        .map(String::from);
        let named: [(usize, &str); 2] = [
            (2, "agent: no answer in time"),
            (1, "in the world: the server closed the connection"),
        ];
        assert_eq!(kinds(&failures), named);
    }

    #[test]
    fn a_watch_that_ends_with_an_error_is_a_failure_of_the_run() {
        let stats = Arc::default();
        let watch = || Err("NPC 2153 is not there".to_owned());
        follow(&stats, "the jobs", watch).join().unwrap();
        assert_eq!(stats.failed.load(Ordering::Relaxed), 1);
        let told = stats.failures.lock().unwrap();
        assert_eq!(*told, ["the jobs: NPC 2153 is not there"]);
    }
}
