//! The server as the test bench starts it (studio bench contract v1): no
//! arguments; the start world, the event file and the admin socket come from
//! the environment. A setting it cannot use ends it with a message naming the
//! setting, not with a panic.
//!
//! - `DATABASE_URL`: the PostgreSQL database that keeps the accounts
//!   (`docs/server-database.md`). Unset, they are in memory and nothing
//!   outlives the process, as the bench wants it; the log warns of it.
//! - `BENCH_FIXTURE`: the start world. Each `konto<suffix>` (`konto`,
//!   `konto_b`) becomes an account with `charakter<suffix>` as its character,
//!   unless the database has an account of that name: that one stays as it is.
//!   As the fixture's own rule says, a suffixed entry names only what differs:
//!   it is laid over its unsuffixed one. A character wears the items its
//!   `ausruestung` and `avatar` name by itemdata code name, and arrows with a bow, bolts with a
//!   crossbow. An account that names `charaktere`, a list of up to four whole entries, has those
//!   instead of its `charakter<suffix>`.
//!   The `abnutzung` of a piece of equipment is what is gone of its durability. The character
//!   stands at the `region`, `x`, `y` and `z` of its `steht`, if it has one.
//!   Each of the `mobs` stands as a monster of its `ref` at its `region`, `x`,
//!   `y` and `z`; its uid and HP are the server's (decision 0019), so the
//!   entry's `uid` and `hp` are left to the frozen stub.
//! - `BENCH_START_POS`: `<region> <x> <y> <z>`, where a character without a
//!   `steht` stands.
//! - `BENCH_EVENTS`: a file the events go to, one JSON line each: `ready`,
//!   `player.joined`, `c2s.rejected`, `session.opened` (a handshake's seeds)
//!   and `session.ended` (why the server ended a connection, or the client
//!   left before its handshake was done; also a line on stderr).
//! - `BENCH_ADMIN`: a Unix socket; one command line in, one JSON line out.
//! - `OPENROAD_TEXTDATA_DIR`: the user's textdata, for the reference data.
//!   When a `manifest.json` lies next to it (`tools/data_manifest`), a listed
//!   file that is missing or changed ends the server, naming the file, and an
//!   unlisted one is a warning; without a manifest the server starts with a
//!   warning that the data are unchecked.
//! - `SRO_PK2_PATH`: the folder of the user's `Data.pk2`, with the key in
//!   `SRO_PK2_KEY` and `SRO_PK2_SALT` as for the client: the ground and the
//!   walls of the regions in `refregion.txt`. Unset, the monsters know neither.
//! - `OPENROAD_FORTRESS_PLAN`: a file that says when the wars for the fortresses are and when
//!   guilds apply for them, as `server/data/fortress_plan.tsv` does, which holds unless it is
//!   set; `off` for wars by the admin commands alone.
//! - `BENCH_GATEWAY`, `BENCH_AGENT`: where to listen; the bench's ports
//!   127.0.0.1:4011 and 4012 unless set.
//! - `BENCH_AGENT_ADVERTISE`: the agent address the gateway tells clients
//!   (0xA102), for a client that reaches the agent through a relay;
//!   `BENCH_AGENT` unless set.
//! - `BENCH_WORLD_SEED`: the seed of the world's chance (a `u64`), so that a
//!   run repeats; drawn from the system unless set. The log names the seed in
//!   force either way.
//! - `BENCH_PER_ADDRESS`: how many connections one address may hold, 1 or
//!   more (`runtime::PER_ADDRESS`, 64, unless set), so that a swarm of bots
//!   from 127.0.0.1 can pass the 64 a real address never needs.
//! - `BENCH_CAPACITY`: how many connections each listener holds at once, 1 to
//!   65535, which the shard list names as the capacity too (the captured 1000
//!   unless set), so that a swarm can pass 1000; stderr names each connection
//!   turned away at the limit.
//! - `BENCH_STEP_TIMES`: every how many seconds, 1 or more, stderr gets a line
//!   about what the steps take, how busy their thread is, who is in the game and
//!   what goes out (`busy`); never unless set.
//! - `BENCH_GOLD_DROP_PERMILLE`: 0 to 1000, the chance of the one pile of
//!   gold a kill then drops (the contract's test knob); unset, a kill drops
//!   gold as measured on the vSRO server.
//! - `OPENROAD_FESTIVALS`: the festivals that begin and end by the calendar,
//!   separated by commas (`festival` on the admin socket names them all); unset,
//!   none does, as on the original.
//! - `BENCH_GROUP_PART_BYTES`: 1 to 32767, the most record bytes one 0x3019
//!   of a group carries, so that a small world sends a group over several
//!   (the contract's test knob); unset, a group is split only past one frame.

use std::env::VarError;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::ops::RangeInclusive;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use packets::agent::barena::ArenaKind;
use packets::agent::character_data::{ItemClass, ItemClassResolver};
use serde_json::{json, Map, Value};
use server::gateway::Gateway;
use server::ground::Ground;
use server::pg_store::{self, PgStore};
use server::quests::{Quest, Suit, Task, Text};
use server::refdata::RefData;
use server::runtime::{
    self, Config, Notice, Peer, Running, Why, AGENT_IDLE, GATEWAY_IDLE, HANDSHAKE, PER_ADDRESS,
};
use server::store::{
    seed_account, Character, Item, MemoryStore, Position, Storage, Store, BAG_START, STORAGE_SIZE,
};
use server::transport::{Broken, MAX_BODY};
use server::world::{Event, Phase, Reason, World};
use server::{Held, Penalty, WarPlan};
use sro_textdata::manifest;

fn main() -> ExitCode {
    runtime::end_on_panic();
    eprintln!("server build: commit {}", env!("OPENROAD_BUILD_COMMIT"));
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("openroad-server: {why}");
            ExitCode::from(2)
        }
    }
}

/// The textdata against the manifest next to it (C-BESCHLUSS E-06). A missing
/// manifest is no data error, so a new installation still starts; the warning
/// names the data stamp it leaves, which no data run counts as evidence. A
/// file the manifest does not list only warns, so that exported tables can be
/// tried out: the server reads them, and the stamp says that they are there. A
/// listed file that is missing or changed ends the server.
fn check_manifest(dir: &Path) -> Result<(), String> {
    let shown = dir.display();
    let check = manifest::check(dir).map_err(|e| format!("OPENROAD_TEXTDATA_DIR {shown}: {e}"))?;
    if let Some(check) = &check {
        for file in &check.extra {
            eprintln!(
                "manifest.json does not list {shown}/{file}: unchecked, so this run is no evidence"
            );
        }
    }
    match check {
        None => eprintln!(
            "manifest.json missing next to {shown}: data unchecked (data stamp manifest=fehlt) \
             — `data_manifest {shown}` (tools) writes it"
        ),
        Some(check) if check.differences.is_empty() => eprintln!(
            "manifest.json: manifest={}, {} files match",
            check.stamp,
            check.files - check.extra.len()
        ),
        Some(check) => {
            return Err(format!(
                "OPENROAD_TEXTDATA_DIR {shown} differs from its manifest.json (manifest={}):\n  {}",
                check.stamp,
                check.differences.join("\n  ")
            ))
        }
    }
    Ok(())
}

/// The ground of `regions`, from the user's archive if there is one.
fn ground(regions: &[u16]) -> Result<Ground, String> {
    let Ok(folder) = var("SRO_PK2_PATH") else {
        eprintln!("SRO_PK2_PATH is not set: the world is flat and has no walls");
        return Ok(Ground::default());
    };
    let ground = Ground::read(Path::new(&folder), regions)
        .map_err(|e| format!("SRO_PK2_PATH {folder}: {e}"))?;
    let (regions, objects) = ground.size();
    eprintln!("ground: {regions} regions with {objects} objects from {folder}/Data.pk2");
    Ok(ground)
}

fn run() -> Result<(), String> {
    let path = var("BENCH_FIXTURE")?;
    let fixture = fs::read_to_string(&path).map_err(|e| format!("BENCH_FIXTURE {path}: {e}"))?;
    let fixture: Value =
        serde_json::from_str(&fixture).map_err(|e| format!("BENCH_FIXTURE {path}: {e}"))?;
    let textdata = var("OPENROAD_TEXTDATA_DIR")?;
    check_manifest(Path::new(&textdata))?;
    let mut refdata = RefData::load(Path::new(&textdata))
        .map_err(|e| format!("OPENROAD_TEXTDATA_DIR {textdata}: {e}"))?;
    if let Ok(ids) = std::env::var("OPENROAD_ORIGINAL") {
        let chosen = refdata.switches.choose_original(&ids);
        chosen.map_err(|e| format!("OPENROAD_ORIGINAL: {e}"))?;
    }
    refdata.ground = ground(&refdata.regions)?;
    let start = start_position(&var("BENCH_START_POS")?)?;
    let store = store()?;
    add_accounts(&*store, &fixture, start, &refdata)?;
    let events = var("BENCH_EVENTS")?;
    let events = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&events)
        .map_err(|e| format!("BENCH_EVENTS {events}: {e}"))?;
    let events = Events(Arc::new(Mutex::new(events)));

    let agent_listen = listen_on("BENCH_AGENT", 4012)?;
    let config = Config {
        gateway: gateway(
            address_or("BENCH_AGENT_ADVERTISE", agent_listen)?,
            capacity()?,
        ),
        gateway_listen: listen_on("BENCH_GATEWAY", 4011)?,
        agent_listen,
        handshake: HANDSHAKE,
        gateway_idle: GATEWAY_IDLE,
        agent_idle: AGENT_IDLE,
        per_address: per_address()?,
        step_times: step_times()?,
    };
    let mut world = World::seeded(store, refdata, world_seed()?);
    if let Some(plan) = war_plan()? {
        server::set_war_plan(&mut world, plan);
    }
    if let Some(bytes) = group_part()? {
        world.limit_group_parts(bytes);
    }
    if let Some(permille) = gold_drop()? {
        world.fix_gold_drop(permille);
    }
    let (npcs, monsters) = (world.npcs().count(), world.monsters().count());
    let skipped = world.skipped_npc_rows();
    eprintln!("npcpos.txt: {npcs} NPCs and {monsters} monsters placed, {skipped} rows skipped (no model in the client's data)");
    eprintln!(
        "teleportbuilding.txt: {} gate buildings placed",
        world.gates().count()
    );
    place_mobs(&fixture, &mut world)?;
    let reporter = events.clone();
    let notices = events.clone();
    let running = runtime::start(
        config,
        world,
        move |world, event| reporter.report(world, event),
        move |notice| notices.notice(&notice),
    )
    .map_err(|e| format!("the listeners: {e}"))?;
    eprintln!("gateway on {}, agent on {}", running.gateway, running.agent);
    hold_festivals(&running)?;

    let admin = var("BENCH_ADMIN")?;
    // A socket file an earlier run left behind would make the bind fail.
    let _ = fs::remove_file(&admin);
    let admin = UnixListener::bind(&admin).map_err(|e| format!("BENCH_ADMIN {admin}: {e}"))?;
    let addresses =
        json!({"gateway": running.gateway.to_string(), "agent": running.agent.to_string()});
    events.write("ready", addresses);
    for stream in admin.incoming().flatten() {
        let mut command = String::new();
        if BufReader::new(&stream).read_line(&mut command).is_ok() {
            let _ = writeln!(&stream, "{}", answer(command.trim(), &running));
        }
    }
    Ok(())
}

/// Has the festivals that `OPENROAD_FESTIVALS` names, separated by commas, held on their days.
fn hold_festivals(running: &Running) -> Result<(), String> {
    let names = std::env::var("OPENROAD_FESTIVALS").unwrap_or_default();
    let names = names.split(',').map(|name| name.trim().to_owned());
    for name in names.filter(|name| !name.is_empty()) {
        let held = name.clone();
        let held = running.act(move |world| server::hold_festival(world, &held, Held::OnItsDays));
        if held != Some(true) {
            return Err(format!("OPENROAD_FESTIVALS: there is no festival `{name}`"));
        }
    }
    Ok(())
}

/// When the wars for the fortresses are, as `OPENROAD_FORTRESS_PLAN` has it.
fn war_plan() -> Result<Option<WarPlan>, String> {
    let path = match std::env::var("OPENROAD_FORTRESS_PLAN") {
        Ok(off) if off == "off" => return Ok(None),
        Ok(path) => path,
        Err(_) => return Ok(Some(WarPlan::default())),
    };
    let table = fs::read_to_string(&path).map_err(|e| e.to_string());
    let plan = table.and_then(|table| table.parse());
    let plan = plan.map_err(|e| format!("OPENROAD_FORTRESS_PLAN {path}: {e}"))?;
    Ok(Some(plan))
}

/// What keeps the accounts, as `DATABASE_URL` has it. The log says which it is,
/// and never the password.
fn store() -> Result<Arc<dyn Store + Send + Sync>, String> {
    let url = match std::env::var("DATABASE_URL") {
        Ok(url) => url,
        Err(VarError::NotPresent) => {
            eprintln!("WARNING: ephemeral: accounts are kept in memory and nothing outlives this process (DATABASE_URL is not set)");
            return Ok(Arc::new(MemoryStore::default()));
        }
        Err(VarError::NotUnicode(_)) => return Err("DATABASE_URL is not text".to_owned()),
    };
    // The reason could quote the URL, and with it the password.
    let config = url.parse();
    let config = config.map_err(|_| "DATABASE_URL is no PostgreSQL connection string")?;
    let place = pg_store::place(&config);
    let store = PgStore::open(&config, &server::migrations());
    let store = store.map_err(|why| format!("DATABASE_URL: {place}: {why}"))?;
    eprintln!("store: PostgreSQL, {place}");
    Ok(Arc::new(store))
}

/// Gives `store` every `konto<suffix>` of the fixture with its
/// `charakter<suffix>` and its `lager<suffix>`.
fn add_accounts(
    store: &dyn Store,
    fixture: &Value,
    start: Position,
    refdata: &RefData,
) -> Result<(), String> {
    let entries = fixture
        .as_object()
        .ok_or("BENCH_FIXTURE is not a JSON object")?;
    for key in entries.keys().filter(|key| key.starts_with("konto")) {
        let suffix = &key["konto".len()..];
        let account = laid_over(entries, "konto", key)?;
        let characters = characters(entries, suffix, &account, key, start, refdata)?;
        let user = text(&account, key, "name")?;
        let password = text(&account, key, "passwort")?;
        let storage = storage(entries, suffix, refdata)?;
        if seed_account(store, user, password, &characters, storage)?.is_none() {
            eprintln!("BENCH_FIXTURE {key}: the account {user} exists and stays as it is");
        }
    }
    Ok(())
}

/// The most characters of an account, as in the lobby.
const MOST_CHARACTERS: usize = 4;

/// The characters of the account `key`: those that its `charaktere` lists, each a
/// whole entry of its own, or else its `charakter<suffix>`.
fn characters(
    entries: &Map<String, Value>,
    suffix: &str,
    account: &Value,
    key: &str,
    start: Position,
    refdata: &RefData,
) -> Result<Vec<Character>, String> {
    let Some(list) = account.get("charaktere") else {
        let name = format!("charakter{suffix}");
        let entry = laid_over(entries, "charakter", &name)?;
        return Ok(vec![character(&entry, &name, start, refdata)?]);
    };
    let list = list
        .as_array()
        .filter(|list| (1..=MOST_CHARACTERS).contains(&list.len()));
    let list = list.ok_or(format!(
        "BENCH_FIXTURE {key}.charaktere is not a list of 1 to {MOST_CHARACTERS} entries"
    ))?;
    let at = |i| format!("{key}.charaktere[{i}]");
    let made = list.iter().enumerate();
    made.map(|(i, entry)| character(entry, &at(i), start, refdata))
        .collect()
}

/// The entry `key` laid over the entry `base`, field by field.
fn laid_over(entries: &Map<String, Value>, base: &str, key: &str) -> Result<Value, String> {
    let object = |key: &str| {
        let entry = entries
            .get(key)
            .ok_or(format!("BENCH_FIXTURE has no {key}"))?;
        entry
            .as_object()
            .cloned()
            .ok_or(format!("BENCH_FIXTURE {key} is not an object"))
    };
    let mut merged = object(base)?;
    merged.extend(object(key)?);
    Ok(Value::Object(merged))
}

fn mob_row((uid, m): (u32, &server::monster::Monster)) -> Value {
    let at = m.position;
    json!({"uid": uid, "ref": m.ref_id, "rarity": m.data.rarity & 0x0F, "region": at.region,
        "x": at.x, "y": at.y, "z": at.z, "hp": m.hp, "layer": at.layer.told()})
}

fn drop_row((uid, item): (u32, &server::placed::GroundItem)) -> Value {
    let at = item.position;
    json!({"uid": uid, "ref": item.what.ref_id(), "from": item.dropper, "region": at.region,
        "x": at.x, "y": at.y, "z": at.z})
}

/// The admin commands of the bench contract that this server can answer yet.
fn answer(command: &str, running: &Running) -> Value {
    match command.split_whitespace().next() {
        Some("players") => {
            let players = running.query(|world| {
                let row = |(uid, p): (u32, &server::world::Player)| {
                    let c = &p.character;
                    let at = c.position;
                    json!({"uid": uid, "name": c.name, "region": at.region, "x": at.x,
                        "y": at.y, "z": at.z, "hp": c.hp, "mp": c.mp,
                        "match": server::team_in_match(world, uid)})
                };
                world.players().map(row).collect::<Vec<_>>()
            });
            json!({"ok": true, "players": players.unwrap_or_default()})
        }
        Some("npcs") => {
            let npcs = running.query(|world| {
                let row = |(uid, n): (u32, &server::placed::Npc)| {
                    let at = n.position;
                    json!({"uid": uid, "ref": n.ref_id, "region": at.region, "x": at.x,
                        "y": at.y, "z": at.z, "layer": at.layer.told()})
                };
                world.npcs().map(row).collect::<Vec<_>>()
            });
            json!({"ok": true, "npcs": npcs.unwrap_or_default()})
        }
        Some("mobs") => {
            let of = command.split_whitespace().nth(1).map(str::parse::<u32>);
            let Ok(of) = of.transpose() else {
                return json!({"ok": false, "error": "usage: mobs [<ref>]"});
            };
            let mobs = running.query(move |world| {
                let mobs = world.monsters();
                let mobs = mobs.filter(|(_, m)| of.is_none_or(|of| m.ref_id == of));
                mobs.map(mob_row).collect::<Vec<_>>()
            });
            json!({"ok": true, "mobs": mobs.unwrap_or_default()})
        }
        Some("loot") => {
            let drops = running.query(|world| world.ground_items().map(drop_row).collect());
            json!({"ok": true, "drops": drops.unwrap_or_else(Vec::new)})
        }
        // The monsters and what lies on the ground that a character's client knows.
        Some("near") => {
            let uid = command.split_whitespace().nth(1);
            let Some(uid) = uid.and_then(|uid| uid.parse::<u32>().ok()) else {
                return json!({"ok": false, "error": "usage: near <uid>"});
            };
            let near = running.query(move |world| {
                let known = world.known(world.session_of(uid)?);
                let mob = |&uid: &u32| Some(mob_row((uid, world.monster(uid)?)));
                let drop = |&uid: &u32| Some(drop_row((uid, world.ground_item(uid)?)));
                let mobs: Vec<Value> = known.iter().filter_map(mob).collect();
                Some((mobs, known.iter().filter_map(drop).collect::<Vec<_>>()))
            });
            match near {
                Some(Some((mobs, drops))) => json!({"ok": true, "mobs": mobs, "drops": drops}),
                _ => json!({"ok": false, "error": "no such player in the game"}),
            }
        }
        Some("teleport") => {
            let mut args = command.split_whitespace().skip(1);
            let mut next = || args.next().map(str::to_owned);
            let parsed = (|| {
                let uid = next()?.parse::<u32>().ok()?;
                let region = next()?.parse::<u16>().ok()?;
                let [x, y, z] = [next()?, next()?, next()?].map(|v| v.parse::<f32>());
                let at = Position::at(region, x.ok()?, y.ok()?, z.ok()?);
                next().is_none().then_some((uid, at))
            })();
            let Some((uid, at)) = parsed else {
                return json!({"ok": false, "error": "usage: teleport <uid> <region> <x> <y> <z>"});
            };
            match running.act(move |world| server::start_teleport(world, uid, at)) {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "no such player in the game"}),
            }
        }
        Some("kill") => {
            let mut args = command.split_whitespace().skip(1).map(str::parse::<u32>);
            let (Some(Ok(uid)), None) = (args.next(), args.next()) else {
                return json!({"ok": false, "error": "usage: kill <uid>"});
            };
            match running.act(move |world| server::kill(world, uid)) {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "no such living player in the game"}),
            }
        }
        Some("grant-exp") => {
            let mut args = command.split_whitespace().skip(1).map(str::parse::<u32>);
            let (Some(Ok(uid)), Some(Ok(exp)), None) = (args.next(), args.next(), args.next())
            else {
                return json!({"ok": false, "error": "usage: grant-exp <uid> <exp>"});
            };
            match running.act(move |world| server::grant_exp(world, uid, exp)) {
                Some(Some((leveled_up, level))) => {
                    json!({"ok": true, "leveled_up": leveled_up, "level": level})
                }
                _ => json!({"ok": false, "error": "no such player"}),
            }
        }
        Some("level") => {
            let mut args = command.split_whitespace().skip(1);
            let uid = args.next().and_then(|uid| uid.parse::<u32>().ok());
            let level = args.next().and_then(|level| level.parse::<u8>().ok());
            let (Some(uid), Some(level), None) = (uid, level, args.next()) else {
                return json!({"ok": false, "error": "usage: level <uid> <level>"});
            };
            match running.act(move |world| server::raise_level(world, uid, level)) {
                Some(Some(level)) => json!({"ok": true, "level": level}),
                _ => json!({"ok": false, "error": "no such player in the game"}),
            }
        }
        Some("silk") => {
            let numbers = command.split_whitespace().skip(1).map(str::parse::<u32>);
            let numbers: Vec<u32> = numbers.collect::<Result<_, _>>().unwrap_or_default();
            let [uid, own, gift, points] = numbers[..] else {
                return json!({"ok": false, "error": "usage: silk <uid> <own> <gift> <points>"});
            };
            match running.act(move |world| server::grant_silk(world, uid, [own, gift, points])) {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "no such player in the game"}),
            }
        }
        Some("gm") => {
            let mut args = command.split_whitespace().skip(1);
            let uid = args.next().and_then(|uid| uid.parse::<u32>().ok());
            let level = args.next().and_then(|level| level.parse::<u8>().ok());
            let (Some(uid), Some(level), None) = (uid, level, args.next()) else {
                return json!({"ok": false, "error": "usage: gm <uid> <level>"});
            };
            match running.act(move |world| server::set_gm_level(world, uid, level)) {
                Some(true) => json!({"ok": true}),
                _ => {
                    json!({"ok": false, "error": "no such player in the game, or a level above 6"})
                }
            }
        }
        Some("fortress") => {
            let mut args = command.split_whitespace().skip(1).map(str::parse::<u32>);
            let (Some(Ok(id)), Some(Ok(uid)), None) = (args.next(), args.next(), args.next())
            else {
                return json!({"ok": false, "error": "usage: fortress <id> <uid>"});
            };
            match running.act(move |world| server::give_fortress(world, id, uid)) {
                Some(true) => json!({"ok": true}),
                _ => {
                    json!({"ok": false, "error": "no such fortress, or nobody in the game with a guild"})
                }
            }
        }
        Some("war") => {
            let mut args = command.split_whitespace().skip(1);
            let (Some(what), None) = (args.next(), args.next()) else {
                return json!({"ok": false, "error": "usage: war <minutes>, or war end"});
            };
            let turned = match (what, what.parse::<u32>()) {
                ("end", _) => running.act(server::end_war),
                (_, Ok(minutes)) => running.act(move |world| server::begin_war(world, minutes)),
                _ => return json!({"ok": false, "error": "usage: war <minutes>, or war end"}),
            };
            match turned {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "there is a war already, or none to end"}),
            }
        }
        Some("arena") => {
            let usage =
                || json!({"ok": false, "error": "usage: arena <random|party|guild|job> [now]"});
            let args: Vec<&str> = command.split_whitespace().skip(1).collect();
            let kind = match args.first() {
                Some(&"random") => ArenaKind::Random,
                Some(&"party") => ArenaKind::Party,
                Some(&"guild") => ArenaKind::Guild,
                Some(&"job") => ArenaKind::Job,
                _ => return usage(),
            };
            let turned = match args[1..] {
                [] => running.act(move |world| server::open_arena(world, kind)),
                ["now"] => running.act(move |world| server::hurry_arena(world, kind)),
                _ => return usage(),
            };
            match turned {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "it is so already, or there is no arena"}),
            }
        }
        Some("flagwar") => {
            let turned = match command.split_whitespace().skip(1).collect::<Vec<_>>()[..] {
                [] => running.act(server::open_flag_war),
                ["now"] => running.act(server::hurry_flag_war),
                _ => return json!({"ok": false, "error": "usage: flagwar [now]"}),
            };
            match turned {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "it is so already, or there is no cave"}),
            }
        }
        Some(what @ ("applications" | "taxes")) => {
            let open = match command.split_whitespace().skip(1).collect::<Vec<_>>()[..] {
                ["on"] => true,
                ["off"] => false,
                _ => return json!({"ok": false, "error": format!("usage: {what} <on|off>")}),
            };
            let take = match what {
                "taxes" => server::take_taxes,
                _ => server::take_applications,
            };
            match running.act(move |world| take(world, open)) {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "it is so already"}),
            }
        }
        Some("apply") => {
            let mut args = command.split_whitespace().skip(1).map(str::parse::<u32>);
            let (Some(Ok(id)), Some(Ok(uid)), None) = (args.next(), args.next(), args.next())
            else {
                return json!({"ok": false, "error": "usage: apply <fortress> <uid>"});
            };
            match running.act(move |world| server::apply_for_war(world, id, uid)) {
                Some(true) => json!({"ok": true}),
                _ => {
                    json!({"ok": false, "error": "no such fortress, or no guild that has not applied"})
                }
            }
        }
        Some("greeting") => {
            let args: Vec<&str> = command.split_whitespace().skip(1).collect();
            let asked = match args[..] {
                [id, "forbid"] => id.parse().ok().map(|id| (id, true)),
                [id, "allow"] => id.parse().ok().map(|id| (id, false)),
                _ => None,
            };
            let Some((id, is_forbidden)) = asked else {
                return json!({"ok": false, "error": "usage: greeting <fortress> forbid|allow"});
            };
            match running.act(move |world| server::forbid_greeting(world, id, is_forbidden)) {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "no such fortress"}),
            }
        }
        Some("notice") => {
            let text = command["notice".len()..].trim().to_owned();
            if text.is_empty() {
                return json!({"ok": false, "error": "usage: notice <text>"});
            }
            running.act(move |world| server::announce(world, text));
            json!({"ok": true})
        }
        Some("say") => {
            let mut args = command.split_whitespace().skip(1);
            let ref_id = args.next().map(str::parse::<u32>);
            let (Some(Ok(ref_id)), Some(key), None) = (ref_id, args.next(), args.next()) else {
                return json!({"ok": false, "error": "usage: say <character> <text key>"});
            };
            let key = key.to_owned();
            match running.act(move |world| server::have_say(world, ref_id, &key)) {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "no such NPC or monster in the game"}),
            }
        }
        Some("scene") => {
            let mut args = command.split_whitespace().skip(1);
            let uid = args.next().map(str::parse::<u32>);
            let name = args.next();
            let seconds = args.next().map(str::parse::<u32>);
            let (Some(Ok(uid)), Some(name), Some(Ok(seconds)), None) =
                (uid, name, seconds, args.next())
            else {
                return json!({"ok": false, "error": "usage: scene <uid> <name> <seconds>"});
            };
            let name = name.to_owned();
            match running.act(move |world| server::play_scene(world, uid, &name, seconds)) {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "no such player in the game"}),
            }
        }
        Some("berserk") => {
            let mut args = command.split_whitespace().skip(1);
            let uid = args.next().map(str::parse::<u32>);
            let level = args.next().map(str::parse::<u8>);
            let (Some(Ok(uid)), Some(Ok(level @ 0..=6)), None) = (uid, level, args.next()) else {
                return json!({"ok": false, "error": "usage: berserk <uid> <level from 0 to 6>"});
            };
            match running.act(move |world| server::set_berserk_level(world, uid, level)) {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "no such player in the game"}),
            }
        }
        Some("festival" | "snow") => {
            let words = command.split_whitespace();
            let words: Vec<_> = words.skip_while(|word| *word == "festival").collect();
            let (name, held) = match words[..] {
                [] => {
                    let all = running.act(|world| server::festivals(world));
                    let all = all.unwrap_or_default().into_iter();
                    let all: Map<_, _> = all.map(|(name, on)| (name.into(), on.into())).collect();
                    return json!({"ok": true, "festivals": all});
                }
                [name, "on"] => (name.to_owned(), Held::Now),
                [name, "off"] => (name.to_owned(), Held::Never),
                [name, "calendar"] => (name.to_owned(), Held::OnItsDays),
                _ => {
                    return json!({"ok": false, "error":
                        "usage: festival [<name> <on|off|calendar>]"})
                }
            };
            match running.act(move |world| server::hold_festival(world, &name, held)) {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "no such festival"}),
            }
        }
        Some("mission") => {
            let mut args = command.split_whitespace().skip(1).map(str::parse::<u32>);
            let (Some(Ok(mission)), Some(Ok(uid)), None) = (args.next(), args.next(), args.next())
            else {
                return json!({"ok": false, "error": "usage: mission <number> <uid>"});
            };
            match running.act(move |world| server::fulfil_mission(world, mission, uid)) {
                Some(true) => json!({"ok": true}),
                _ => json!({"ok": false, "error": "no such player or mission in the game"}),
            }
        }
        Some("quests") => {
            let told = running.query(|world| {
                let refdata = world.refdata();
                let quests = refdata.quests().iter().map(quest_row);
                let items = refdata.quests().iter().flat_map(quest_items);
                let classes = items.map(|item| (item.to_string(), class(refdata, item)));
                (quests.collect::<Vec<_>>(), classes.collect::<Map<_, _>>())
            });
            let (quests, items) = told.unwrap_or_default();
            json!({"ok": true, "quests": quests, "items": items})
        }
        Some("penalty") => {
            let mut args = command.split_whitespace().skip(1);
            let username = args.next();
            let penalty = args.next().and_then(|penalty| match penalty {
                "login" => Some(Penalty::Login),
                "trade" => Some(Penalty::Trade),
                "speech" => Some(Penalty::Speech),
                _ => None,
            });
            let minutes = args.next().and_then(|minutes| minutes.parse::<u32>().ok());
            let (Some(username), Some(penalty), Some(minutes)) = (username, penalty, minutes)
            else {
                return json!({"ok": false, "error":
                    "usage: penalty <account> <login|trade|speech> <minutes> [<reason>]"});
            };
            let reason = args.collect::<Vec<_>>().join(" ");
            let Some(account) = running.account(username) else {
                return json!({"ok": false, "error": "no such account"});
            };
            running.act(move |world| server::punish(world, account, penalty, minutes, reason));
            json!({"ok": true})
        }
        _ => json!({"ok": false, "error": "unknown command"}),
    }
}

/// A quest in the answer to `quests`: who can take it from whom, what it asks for and what it
/// gives. No packet tells a client that, so whoever plays it by a program asks here.
fn quest_row(quest: &Quest) -> Value {
    let suit = quest.suit.map(|suit| match suit {
        Suit::Of(job) => json!({"of": job as u8}),
        Suit::NotOf(job) => json!({"not_of": job as u8}),
    });
    let answers = quest.answers.iter();
    let answers = answers.map(|answer| json!([answer.says, answer.closes]));
    let goals = quest.goals.iter();
    let goals =
        goals.map(|goal| json!({"line": goal.line, "count": goal.count, "task": task(&goal.task)}));
    json!({
        "id": quest.id, "code": quest.code, "from": quest.from, "country": quest.country,
        "suit": suit, "times": quest.times, "once": quest.once, "after": quest.after,
        "instead": quest.instead, "party": !quest.text(Text::Alone).is_empty(),
        "daily": quest.is_daily(), "timed": quest.places.is_some(), "npc": quest.npc,
        "payer": quest.payer, "answers": answers.collect::<Vec<_>>(), "parcel": quest.parcel(),
        "goals": goals.collect::<Vec<_>>(), "gold": quest.gold, "exp": quest.exp,
        "skill_points": quest.skill_points, "items": quest.items, "choice": quest.choice,
    })
}

/// Every item that a character can get for a quest.
fn quest_items(quest: &Quest) -> Vec<u32> {
    let stacks = [quest.items.clone(), quest.choice.clone(), quest.parcel()];
    let given = quest.visits().flat_map(|visit| visit.gives.clone());
    let won = quest.trial().map(|(_, trial)| trial.gives.clone());
    let stacks = stacks.into_iter().flatten().chain(given);
    let stacks = stacks.chain(won.into_iter().flatten());
    let pieces = quest.goals.iter().filter_map(|goal| goal.item());
    let tools = quest.tools();
    let tools = tools.flat_map(|tool| [Some(tool.item), tool.bad.as_ref().map(|bad| bad.item)]);
    let stacks = stacks.map(|(item, _)| item);
    stacks.chain(pieces).chain(tools.flatten()).collect()
}

/// By what a client reads the record of an `item`: the last two of its type numbers, none for a
/// piece of equipment.
fn class(refdata: &RefData, item: u32) -> Value {
    match refdata.items().item_class(item) {
        ItemClass::Expendable { tid3, tid4 } => json!([3, tid3, tid4]),
        ItemClass::Container { tid3, tid4 } => json!([2, tid3, tid4]),
        ItemClass::Equipment | ItemClass::Unknown => Value::Null,
    }
}

/// What a line of a quest asks for, under the name of its kind.
fn task(task: &Task) -> Value {
    match task {
        Task::Hunt { monsters, rarity } => {
            json!({"hunt": {"monsters": monsters, "rarity": rarity}})
        }
        Task::Gather { monsters, item } => json!({"gather": {"monsters": monsters, "item": item}}),
        Task::Slay { level, .. } => json!({"slay": {"level": level}}),
        Task::Visit(visit) => json!({"visit": {"npc": visit.npc}}),
        Task::Trial(trial) => json!({"trial": {
            "enter": trial.enter, "foe": trial.foe.model, "waits": trial.waits,
            "lasts": trial.lasts, "ghost": trial.calm.is_some()}}),
        Task::Tool(tool) => {
            let places = tool.places.iter();
            let places = places.map(|(at, far)| json!([at.region, at.x, at.y, at.z, far]));
            json!({"tool": {
                "item": tool.item, "monsters": tool.monsters, "piece": tool.piece,
                "places": places.collect::<Vec<_>>(), "seconds": tool.seconds,
                "on": tool.on, "calls": tool.calls}})
        }
        Task::Catch(trap) => json!({"catch": {
            "monster": trap.monster, "captive": trap.captive, "minutes": trap.minutes}}),
        Task::Collection(theme) => json!({"collection": {"theme": theme}}),
    }
}

#[derive(Clone)]
struct Events(Arc<Mutex<File>>);

impl Events {
    fn write(&self, ev: &str, mut fields: Value) {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        fields["t_ms"] = json!(since_epoch.as_millis() as u64);
        fields["ev"] = json!(ev);
        // One write per line, so a reader never sees half of one.
        let line = format!("{fields}\n");
        let mut file = self.0.lock().expect("no writer panicked");
        file.write_all(line.as_bytes())
            .expect("BENCH_EVENTS can be written");
    }

    fn report(&self, world: &World, event: &Event) {
        match *event {
            Event::Joined { uid, .. } => {
                let name = world.player(uid).map(|p| p.character.name.as_str());
                self.write("player.joined", json!({"uid": uid, "name": name}));
            }
            Event::Overflowed(session) => {
                eprintln!("session {}: cut off, its client does not read", session.0);
            }
            Event::TooLong {
                session,
                opcode,
                len,
            } => {
                eprintln!(
                    "session {}: cut off, a 0x{opcode:04X} of {len} bytes does not fit a frame",
                    session.0
                );
            }
            Event::Rejected {
                session,
                opcode,
                len,
                reason,
            } => {
                let uid = match world.phase(session) {
                    Some(
                        Phase::Joining { uid, .. }
                        | Phase::Teleporting { uid, .. }
                        | Phase::Game { uid, .. },
                    ) => Some(uid),
                    _ => None,
                };
                let reason = match reason {
                    Reason::UnknownOpcode => "unknown_opcode",
                    Reason::DecodeError => "decode_error",
                    Reason::NotHandled => "not_handled",
                    Reason::Forbidden => "forbidden",
                    Reason::Barred => "barred",
                };
                let op = format!("0x{opcode:04X}");
                self.write(
                    "c2s.rejected",
                    json!({"uid": uid, "op": op, "len": len, "reason": reason}),
                );
            }
            Event::UnknownItem { ref_id, .. } => {
                eprintln!("item {ref_id}: no itemdata row, so its owner's client is not sent it");
            }
            Event::Unwritable {
                session,
                section,
                ref items,
            } => {
                eprintln!(
                    "session {}: its {section} cannot be written, items that do not fit their \
                     class: {items:?}",
                    session.0
                );
            }
            _ => {}
        }
    }

    fn notice(&self, notice: &Notice) {
        let fields = |peer: &Peer| {
            let address = peer.address.map(|a| a.to_string());
            json!({"conn": peer.listener, "peer": address,
                   "count_seed": peer.seeds.0, "crc_seed": peer.seeds.1})
        };
        match notice {
            Notice::Opened(peer) => self.write("session.opened", fields(peer)),
            Notice::Ended {
                peer,
                established,
                why,
            } => {
                let (count, crc) = peer.seeds;
                let address = peer.address.map(|a| a.to_string()).unwrap_or_default();
                let phase = if *established { "session" } else { "handshake" };
                eprintln!(
                    "{} connection {address} ended in the {phase}: {why:?} (seeds {count}/{crc})",
                    peer.listener
                );
                let mut fields = fields(peer);
                fields["established"] = json!(established);
                fields["reason"] = json!(reason(why));
                self.write("session.ended", fields);
            }
        }
    }
}

/// The `reason` of a `session.ended`.
fn reason(why: &Why) -> &'static str {
    match why {
        Why::Closed => "closed",
        Why::Deadline => "deadline",
        Why::Socket(_) => "socket",
        Why::Broken(Broken::SecurityBytes) => "security",
        Why::Broken(Broken::Frame) => "frame",
        Why::Broken(Broken::Handshake(_)) => "handshake",
        Why::Flooded => "flood",
    }
}

/// The captured vSRO gateway's farm and shard ids (0xA101: farm 20, shard 64
/// [V capture, peer vSRO]) under our names, with `capacity`; the farm address
/// to ping is the loopback, which that gateway sends as well.
fn gateway(agent: SocketAddr, capacity: u16) -> Gateway {
    Gateway {
        farm_id: 20,
        farm_name: "OpenRoad".to_owned(),
        farm_ip: Ipv4Addr::LOCALHOST,
        shard_id: 64,
        shard_name: "OpenRoad".to_owned(),
        capacity,
        agent_ip: agent.ip().to_string(),
        agent_port: agent.port(),
    }
}

/// The fixture's character `key`. What the fixture does not name is set to what
/// the captured vSRO records carry (243 records) [V capture, peer vSRO]: height
/// and build 0x22 for this model, 109 inventory slots, the masteries of its
/// country at level 0 but those of `meisterschaften` ([`masteries`]), no skills
/// but its `faehigkeiten` ([`skills`]), and no skill points but its `sp`. It stands at
/// its `steht` ([`place`]), or at `start`, wears its `ausruestung` and `avatar`
/// ([`worn`]), carries its `tasche` ([`bag`]) and returns to the first return
/// point, or to its `rueckkehrpunkt`.
fn character(
    c: &Value,
    key: &str,
    start: Position,
    refdata: &RefData,
) -> Result<Character, String> {
    let level = number(c, key, "level")?;
    let position = match c.get("steht") {
        Some(at) => place(at, &format!("{key}.steht"))?,
        None => start,
    };
    let ref_id: u32 = number(c, key, "ref")?;
    let new = Character::new(text(c, key, "name")?, ref_id, 0x22, position);
    Ok(Character {
        level,
        max_level: level,
        exp: number(c, key, "exp")?,
        gold: number(c, key, "gold")?,
        skill_points: match c.get("sp") {
            Some(_) => number(c, key, "sp")?,
            None => 0,
        },
        strength: number(c, key, "str")?,
        intellect: number(c, key, "int")?,
        stat_points: number(c, key, "statuspunkte")?,
        hp: number(c, key, "hp")?,
        mp: number(c, key, "mp")?,
        masteries: masteries(c, key, ref_id, refdata)?,
        skills: skills(c, key, refdata)?,
        return_point: match c.get("rueckkehrpunkt") {
            Some(_) => number(c, key, "rueckkehrpunkt")?,
            None => new.return_point,
        },
        equipment: with_arrows(worn(c, key, "ausruestung", refdata, 0..=12)?, refdata),
        avatar: worn(c, key, "avatar", refdata, 0..=4)?,
        bag: bag(c, key, refdata)?,
        ..new
    })
}

/// The masteries of the model's country ([`RefData::masteries_of`]), at the levels
/// `meisterschaften` names (`id` and `stufe`) and at 0 else. Another mastery ends
/// the server, naming the entry.
fn masteries(
    c: &Value,
    key: &str,
    ref_id: u32,
    refdata: &RefData,
) -> Result<Vec<(u32, u8)>, String> {
    let mut masteries: Vec<(u32, u8)> = refdata
        .masteries_of(ref_id)
        .iter()
        .map(|id| (*id, 0))
        .collect();
    let Some(list) = c.get("meisterschaften") else {
        return Ok(masteries);
    };
    let list = list
        .as_array()
        .ok_or(format!("BENCH_FIXTURE {key}.meisterschaften is not a list"))?;
    for (i, entry) in list.iter().enumerate() {
        let at = format!("{key}.meisterschaften[{i}]");
        let id: u32 = number(entry, &at, "id")?;
        let mastery = masteries.iter_mut().find(|(m, _)| *m == id).ok_or(format!(
            "BENCH_FIXTURE {at}.id {id} is no mastery of its country"
        ))?;
        mastery.1 = number(entry, &at, "stufe")?;
    }
    Ok(masteries)
}

/// The skills the fixture's character `key` has learned (`faehigkeiten`, skilldata
/// ids), none without the list. An id that no skilldata table holds ends the
/// server, naming the entry.
fn skills(c: &Value, key: &str, refdata: &RefData) -> Result<Vec<u32>, String> {
    let Some(list) = c.get("faehigkeiten") else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or(format!("BENCH_FIXTURE {key}.faehigkeiten is not a list"))?;
    let mut skills = Vec::new();
    for (i, id) in list.iter().enumerate() {
        let at = format!("{key}.faehigkeiten[{i}]");
        let id = id
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
            .filter(|id| refdata.skill(*id).is_some())
            .ok_or(format!("BENCH_FIXTURE {at} is no skill of skilldata"))?;
        skills.push(id);
    }
    Ok(skills)
}

/// The bag of the fixture's character `key` (`tasche`): each entry a bag index
/// (`fach`) and an item ([`held`]). No list carries nothing. An index past the
/// 109 slots or one taken twice ends the server, naming the entry.
fn bag(c: &Value, key: &str, refdata: &RefData) -> Result<Vec<Item>, String> {
    let Some(list) = c.get("tasche") else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or(format!("BENCH_FIXTURE {key}.tasche is not a list"))?;
    let mut bag: Vec<Item> = Vec::new();
    for (i, entry) in list.iter().enumerate() {
        let at = format!("{key}.tasche[{i}]");
        let index: u8 = number(entry, &at, "fach")?;
        let slot = BAG_START
            .checked_add(index)
            .filter(|slot| *slot < 109 && bag.iter().all(|item| item.slot != *slot))
            .ok_or(format!(
                "BENCH_FIXTURE {at}.fach {index} is no free bag slot"
            ))?;
        bag.push(held(entry, &at, refdata, slot)?);
    }
    Ok(bag)
}

/// The storage of the account `konto<suffix>`: the fixture's `lager<suffix>`
/// with its `gold` and its `inhalt`, each entry a slot (`fach`) and an item
/// ([`held`]). Without such an entry the storage is empty. The
/// fixture's `faecher` is the stub's; the size is the vSRO server's
/// ([`STORAGE_SIZE`]). A slot past it or one taken twice ends the server,
/// naming the entry.
fn storage(
    entries: &Map<String, Value>,
    suffix: &str,
    refdata: &RefData,
) -> Result<Storage, String> {
    let key = format!("lager{suffix}");
    let Some(entry) = entries.get(&key) else {
        return Ok(Storage::default());
    };
    let list = match entry.get("inhalt") {
        Some(list) => list
            .as_array()
            .ok_or(format!("BENCH_FIXTURE {key}.inhalt is not a list"))?
            .as_slice(),
        None => &[],
    };
    let mut items: Vec<Item> = Vec::new();
    for (i, item) in list.iter().enumerate() {
        let at = format!("{key}.inhalt[{i}]");
        let slot: u8 = number(item, &at, "fach")?;
        if slot >= STORAGE_SIZE || items.iter().any(|taken| taken.slot == slot) {
            return Err(format!(
                "BENCH_FIXTURE {at}.fach {slot} is no free storage slot"
            ));
        }
        items.push(held(item, &at, refdata, slot)?);
    }
    let gold = number(entry, &key, "gold")?;
    Ok(Storage { gold, items })
}

/// The item of the fixture entry `at`, in `slot`: an itemdata ref (`ref`) and
/// the count of a stack (`anzahl`, 1 to the item's MaxStack) or the plus of a
/// piece of equipment (`plus`). Only plain stacks are taken, not the stones and
/// cards whose records carry more than a count (`server/src/held.rs`); anything
/// else ends the server.
fn held(entry: &Value, at: &str, refdata: &RefData, slot: u8) -> Result<Item, String> {
    let ref_id: u32 = number(entry, at, "ref")?;
    match refdata.items().item_class(ref_id) {
        ItemClass::Equipment => {
            let plus = number(entry, at, "plus")?;
            return Ok(Item {
                plus,
                wear: wear(entry, at)?,
                ..Item::one(slot, ref_id)
            });
        }
        ItemClass::Expendable { tid3, tid4 } if tid3 != 14 && !(tid3 == 11 && tid4 <= 2) => {}
        _ => {
            return Err(format!(
                "BENCH_FIXTURE {at}.ref {ref_id} is no item the server keeps there"
            ))
        }
    }
    let count: u16 = number(entry, at, "anzahl")?;
    let most = refdata.max_stack(ref_id);
    if count == 0 || u32::from(count) > most {
        return Err(format!(
            "BENCH_FIXTURE {at}.anzahl {count} is not 1 to its MaxStack {most}"
        ));
    }
    Ok(Item::new(slot, ref_id, count))
}

/// The items the fixture's character `key` wears under `field`: each a slot
/// (`platz`) and an itemdata code name (`codename`). No list wears nothing. A
/// code name the user's itemdata does not hold, an item that is no equipment,
/// or a slot out of `slots` or taken twice ends the server, naming the entry.
/// Inventory slots end at 12: 0 to 8 are what the lobby and the spawn show, the last that of
/// the suit of a job [F OpenVSRO, e404152d5], and 9 to 12 hold the jewellery
/// ([`Character::shown_equipment`] leaves it out); avatar slots end at 4, the last of the
/// five the record announces.
fn worn(
    c: &Value,
    key: &str,
    field: &str,
    refdata: &RefData,
    slots: RangeInclusive<u8>,
) -> Result<Vec<Item>, String> {
    let Some(list) = c.get(field) else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or(format!("BENCH_FIXTURE {key}.{field} is not a list"))?;
    let mut worn: Vec<Item> = Vec::new();
    for (i, entry) in list.iter().enumerate() {
        let at = format!("{key}.{field}[{i}]");
        let slot: u8 = number(entry, &at, "platz")?;
        if !slots.contains(&slot) || worn.iter().any(|taken| taken.slot == slot) {
            return Err(format!(
                "BENCH_FIXTURE {at}.platz {slot} is no free slot of {slots:?}"
            ));
        }
        let code = text(entry, &at, "codename")?;
        let ref_id = refdata.item_named(code).ok_or(format!(
            "BENCH_FIXTURE {at}.codename {code} is in no itemdata table"
        ))?;
        if refdata.items().item_class(ref_id) != ItemClass::Equipment {
            return Err(format!(
                "BENCH_FIXTURE {at}.codename {code} is no equipment"
            ));
        }
        worn.push(Item {
            wear: wear(entry, &at)?,
            ..Item::one(slot, ref_id)
        });
    }
    Ok(worn)
}

/// `worn` with a full stack of arrows for a bow, or of bolts for a crossbow, and an empty
/// other hand, since no entry of the fixture names ammunition.
fn with_arrows(mut worn: Vec<Item>, refdata: &RefData) -> Vec<Item> {
    const BOW: u8 = 6;
    const CROSSBOW: u8 = 12;
    let weapon = worn.iter().find(|item| item.slot == 6);
    let kind = weapon.and_then(|item| refdata.weapon_kind(Some(item.ref_id)));
    let ammunition = match kind {
        Some(BOW) => "ITEM_ETC_AMMO_ARROW_01",
        Some(CROSSBOW) => "ITEM_ETC_AMMO_BOLT_01",
        _ => return worn,
    };
    let held = worn.iter().any(|item| item.slot == 7);
    if let Some(ammunition) = refdata.item_named(ammunition).filter(|_| !held) {
        let most = u16::try_from(refdata.max_stack(ammunition)).unwrap_or(u16::MAX);
        worn.push(Item::new(7, ammunition, most));
    }
    worn
}

/// What is gone of the durability of the item of the fixture entry `at`
/// (`abnutzung`). Without the field it is whole.
fn wear(entry: &Value, at: &str) -> Result<u32, String> {
    match entry.get("abnutzung") {
        Some(_) => number(entry, at, "abnutzung"),
        None => Ok(0),
    }
}

/// The fixture's `mobs`, each placed as a monster; one whose `ref` is no
/// monster model ends the server, naming the entry.
fn place_mobs(fixture: &Value, world: &mut World) -> Result<(), String> {
    let Some(mobs) = fixture.get("mobs") else {
        return Ok(());
    };
    let mobs = mobs.as_array().ok_or("BENCH_FIXTURE mobs is not a list")?;
    for (i, entry) in mobs.iter().enumerate() {
        let key = format!("mobs[{i}]");
        let at = place(entry, &key)?;
        let ref_id = number(entry, &key, "ref")?;
        world.place_monster(ref_id, at).ok_or(format!(
            "BENCH_FIXTURE {key}.ref {ref_id} is no monster model in characterdata"
        ))?;
    }
    Ok(())
}

/// Where the fixture's entry `key` stands: its `region`, `x`, `y` and `z`.
fn place(entry: &Value, key: &str) -> Result<Position, String> {
    let coordinate = |field: &str| {
        let value = entry[field].as_f64().map(|v| v as f32);
        value.ok_or(format!("BENCH_FIXTURE {key}.{field} is not a number"))
    };
    Ok(Position::at(
        number(entry, key, "region")?,
        coordinate("x")?,
        coordinate("y")?,
        coordinate("z")?,
    ))
}

fn start_position(text: &str) -> Result<Position, String> {
    let wrong = || format!("BENCH_START_POS is `<region> <x> <y> <z>`, not `{text}`");
    let parts: Vec<&str> = text.split_whitespace().collect();
    let [region, x, y, z] = parts[..] else {
        return Err(wrong());
    };
    let coordinate = |v: &str| v.parse().map_err(|_| wrong());
    let region = region.parse().map_err(|_| wrong())?;
    Ok(Position::at(
        region,
        coordinate(x)?,
        coordinate(y)?,
        coordinate(z)?,
    ))
}

fn number<T: TryFrom<u64>>(entry: &Value, key: &str, field: &str) -> Result<T, String> {
    let value = entry[field].as_u64();
    value
        .and_then(|value| T::try_from(value).ok())
        .ok_or(format!(
            "BENCH_FIXTURE {key}.{field} is not a number in range"
        ))
}

fn text<'a>(entry: &'a Value, key: &str, field: &str) -> Result<&'a str, String> {
    entry[field]
        .as_str()
        .ok_or(format!("BENCH_FIXTURE {key}.{field} is not text"))
}

/// The seed of the world's chance, `BENCH_WORLD_SEED` or drawn; the log
/// names it, so that any run can be repeated.
fn world_seed() -> Result<u64, String> {
    let (seed, from) = match std::env::var("BENCH_WORLD_SEED") {
        Ok(seed) => (
            seed.parse()
                .map_err(|_| format!("BENCH_WORLD_SEED is not a number: {seed}"))?,
            "BENCH_WORLD_SEED",
        ),
        Err(_) => (fastrand::u64(..), "drawn; BENCH_WORLD_SEED repeats it"),
    };
    eprintln!("world seed: {seed} ({from})");
    Ok(seed)
}

/// `BENCH_PER_ADDRESS`, when set; the log names it. Unset it is [`PER_ADDRESS`].
fn per_address() -> Result<usize, String> {
    let Ok(value) = std::env::var("BENCH_PER_ADDRESS") else {
        return Ok(PER_ADDRESS);
    };
    let count = value.parse().ok().filter(|n| *n >= 1);
    let count = count.ok_or(format!("BENCH_PER_ADDRESS is not 1 or more: {value}"))?;
    eprintln!("connections per address: {count} (BENCH_PER_ADDRESS)");
    Ok(count)
}

/// `BENCH_CAPACITY`, when set; the log names it. Unset it is the captured
/// gateway's capacity (0xA101: 1000 [V capture, peer vSRO]).
fn capacity() -> Result<u16, String> {
    let Ok(value) = std::env::var("BENCH_CAPACITY") else {
        return Ok(1000);
    };
    let count = value.parse().ok().filter(|n| *n >= 1);
    let count = count.ok_or(format!("BENCH_CAPACITY is not 1 to 65535: {value}"))?;
    eprintln!("connections per listener: {count} (BENCH_CAPACITY)");
    Ok(count)
}

/// `BENCH_STEP_TIMES`, when set.
fn step_times() -> Result<Option<u32>, String> {
    let Ok(value) = std::env::var("BENCH_STEP_TIMES") else {
        return Ok(None);
    };
    let seconds = value.parse().ok().filter(|n| *n >= 1);
    let named = || format!("BENCH_STEP_TIMES is not 1 or more: {value}");
    seconds.map(Some).ok_or_else(named)
}

/// `BENCH_GOLD_DROP_PERMILLE`, when set; the log names it.
fn gold_drop() -> Result<Option<u16>, String> {
    let Ok(value) = std::env::var("BENCH_GOLD_DROP_PERMILLE") else {
        return Ok(None);
    };
    let permille = value.parse().ok().filter(|p| *p <= 1000);
    let permille = permille.ok_or(format!(
        "BENCH_GOLD_DROP_PERMILLE is not 0 to 1000: {value}"
    ))?;
    eprintln!("gold drop: one pile per kill at {permille} per mille (BENCH_GOLD_DROP_PERMILLE)");
    Ok(Some(permille))
}

/// `BENCH_GROUP_PART_BYTES`, when set; the log names it.
fn group_part() -> Result<Option<usize>, String> {
    let Ok(value) = std::env::var("BENCH_GROUP_PART_BYTES") else {
        return Ok(None);
    };
    let bytes = value.parse().ok().filter(|b| (1..=MAX_BODY).contains(b));
    let bytes = bytes.ok_or(format!(
        "BENCH_GROUP_PART_BYTES is not 1 to {MAX_BODY}: {value}"
    ))?;
    eprintln!("group parts: at most {bytes} bytes of records per 0x3019 (BENCH_GROUP_PART_BYTES)");
    Ok(Some(bytes))
}

fn var(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set"))
}

fn listen_on(name: &str, port: u16) -> Result<SocketAddr, String> {
    address_or(name, SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
}

/// The address in the variable `name`, or `default` when it is not set.
fn address_or(name: &str, default: SocketAddr) -> Result<SocketAddr, String> {
    match std::env::var(name) {
        Ok(address) => address
            .parse()
            .map_err(|_| format!("{name} is not an address: {address}")),
        Err(_) => Ok(default),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of the user's itemdata, in the columns the reader takes.
    fn row(id: u32, code: &str, tid: [u32; 4], most: u32) -> String {
        let mut cols = vec![String::from("0"); 161];
        (cols[1], cols[2], cols[57]) = (id.to_string(), code.to_owned(), most.to_string());
        for (i, t) in tid.iter().enumerate() {
            cols[9 + i] = t.to_string();
        }
        cols.join("\t")
    }

    /// The HP potion (a stack of up to 1000) and a sword.
    fn potion_and_sword() -> RefData {
        let mut refdata = RefData::default();
        refdata
            .add_items(&row(4, "ITEM_ETC_HP_POTION_01", [3, 3, 1, 1], 1000))
            .unwrap();
        refdata
            .add_items(&row(71, "ITEM_CH_SWORD_01_A", [3, 1, 6, 2], 1))
            .unwrap();
        refdata
    }

    #[test]
    fn the_bag_puts_each_bag_index_behind_the_worn_slots() {
        let c = serde_json::json!({ "tasche": [
            { "fach": 0, "ref": 4, "anzahl": 50 },
            { "fach": 2, "ref": 4, "anzahl": 1000 }
        ] });
        let stack = |slot, count| Item::new(slot, 4, count);
        let bag = bag(&c, "charakter", &potion_and_sword());
        assert_eq!(bag, Ok(vec![stack(13, 50), stack(15, 1000)]));
    }

    #[test]
    fn the_storage_takes_stacks_and_equipment_with_its_plus() {
        let entries = serde_json::json!({ "lager": { "gold": 1234, "inhalt": [
            { "fach": 0, "ref": 4, "anzahl": 1 },
            { "fach": 1, "ref": 71, "plus": 3, "abnutzung": 5 }
        ] } });
        let entries = entries.as_object().unwrap();
        let mut sword = Item::one(1, 71);
        (sword.plus, sword.wear) = (3, 5);
        let expected = Storage {
            gold: 1234,
            items: vec![Item::one(0, 4), sword],
        };
        assert_eq!(storage(entries, "", &potion_and_sword()), Ok(expected));
    }

    #[test]
    fn a_character_stands_at_its_own_place_or_at_the_start() {
        let at = |x, z| Position::at(25000, x, 0.0, z);
        let mut entry = serde_json::json!({ "name": "Ann", "ref": 1907, "level": 1, "exp": 0,
            "gold": 0, "str": 20, "int": 20, "statuspunkte": 0, "hp": 200, "mp": 200 });
        let stands = |entry: &Value| {
            let character = character(entry, "charakter", at(100.0, 200.0), &RefData::default());
            character.map(|character| character.position)
        };
        assert_eq!(stands(&entry), Ok(at(100.0, 200.0)));
        entry["steht"] = serde_json::json!({ "region": 25000, "x": 900.5, "y": 0, "z": 1400 });
        assert_eq!(stands(&entry), Ok(at(900.5, 1400.0)));
        entry["steht"]["z"] = "far".into();
        assert!(stands(&entry).is_err());
    }

    #[test]
    fn an_account_names_up_to_four_characters_of_its_own() {
        let entry = |name: &str| {
            serde_json::json!({ "name": name, "ref": 1907, "level": 1, "exp": 0,
            "gold": 0, "str": 20, "int": 20, "statuspunkte": 0, "hp": 200, "mp": 200 })
        };
        let entries = serde_json::json!({ "charakter": entry("Solo") });
        let entries = entries.as_object().unwrap();
        let names = |account: Value| {
            let start = Position::at(25000, 0.0, 0.0, 0.0);
            let made = characters(entries, "", &account, "konto", start, &RefData::default());
            made.map(|made| made.into_iter().map(|c| c.name).collect::<Vec<_>>())
        };
        assert_eq!(names(serde_json::json!({})), Ok(vec!["Solo".to_owned()]));
        let list = |n: usize| {
            (0..n)
                .map(|i| entry(&format!("Ann{i}")))
                .collect::<Vec<_>>()
        };
        let four = serde_json::json!({ "charaktere": list(4) });
        assert_eq!(names(four).map(|names| names.len()), Ok(4));
        for wrong in [0, 5] {
            assert!(names(serde_json::json!({ "charaktere": list(wrong) })).is_err());
        }
    }

    /// `fixtures/testers.json` loads in full: each of its 28 characters is found, with the
    /// masteries of its country, the models of both countries among them.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_testers_load_with_the_users_data() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let refdata = RefData::load(Path::new(&dir)).unwrap();
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/testers.json");
        let fixture: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        let entries = fixture.as_object().unwrap();
        let start = Position::at(25000, 969.0, 0.0, 1369.0);
        let mut found = Vec::new();
        for key in entries.keys() {
            let account = laid_over(entries, "konto", key).unwrap();
            let suffix = &key["konto".len()..];
            found.extend(characters(entries, suffix, &account, key, start, &refdata).unwrap());
        }
        assert_eq!(found.len(), 28);
        let names: std::collections::HashSet<_> = found.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names.len(), 28);
        for c in &found {
            let masteries: Vec<u32> = c.masteries.iter().map(|(id, _)| *id).collect();
            assert_eq!(masteries, refdata.masteries_of(c.ref_id), "{}", c.name);
            assert!(refdata.country(c.ref_id).is_some(), "{}", c.name);
        }
    }

    #[test]
    fn a_crossbow_comes_with_bolts() {
        let mut refdata = potion_and_sword();
        for (id, code, tid, most) in [
            (10383, "ITEM_ETC_AMMO_BOLT_01", [3, 3, 4, 2], 250),
            (10891, "ITEM_EU_CROSSBOW_01_A", [3, 1, 6, 12], 1),
        ] {
            refdata.add_items(&row(id, code, tid, most)).unwrap();
        }
        let worn = with_arrows(vec![Item::one(6, 10891)], &refdata);
        assert_eq!(worn, [Item::one(6, 10891), Item::new(7, 10383, 250)]);
    }

    #[test]
    fn a_bow_alone_comes_with_arrows() {
        let mut refdata = potion_and_sword();
        for (id, code, tid, most) in [
            (62, "ITEM_ETC_AMMO_ARROW_01", [3, 3, 4, 1], 250),
            (215, "ITEM_CH_BOW_01_A", [3, 1, 6, 6], 1),
        ] {
            refdata.add_items(&row(id, code, tid, most)).unwrap();
        }
        let wears = |all: &[Item]| with_arrows(all.to_vec(), &refdata);
        let (sword, bow, arrows) = (Item::one(6, 71), Item::one(6, 215), Item::new(7, 62, 250));
        assert_eq!(wears(&[sword]), [sword]);
        assert_eq!(wears(&[bow]), [bow, arrows]);
        let few = Item::new(7, 62, 3);
        assert_eq!(wears(&[bow, few]), [bow, few]);
    }

    #[test]
    fn what_a_character_wears_can_be_worn_down() {
        let sword = |wear: Value| {
            let mut entry = serde_json::json!({ "platz": 6, "codename": "ITEM_CH_SWORD_01_A" });
            entry["abnutzung"] = wear;
            let c = serde_json::json!({ "ausruestung": [entry] });
            worn(&c, "charakter", "ausruestung", &potion_and_sword(), 0..=8)
        };
        let mut expected = Item::one(6, 71);
        expected.wear = 40;
        assert_eq!(sword(40.into()), Ok(vec![expected]));
        assert!(sword("much".into()).is_err());
    }

    #[test]
    fn a_bag_entry_that_is_no_stack_or_too_many_ends_the_server() {
        let refused = |entry: Value| {
            let c = serde_json::json!({ "tasche": [entry] });
            bag(&c, "charakter", &potion_and_sword()).is_err()
        };
        let sword = serde_json::json!({ "fach": 0, "ref": 71, "anzahl": 1 });
        let too_many = serde_json::json!({ "fach": 0, "ref": 4, "anzahl": 1001 });
        assert!(refused(sword) && refused(too_many));
    }
}
