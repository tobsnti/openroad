//! The binary as the test bench starts it: environment in, events and admin
//! answers out, a client walking from the gateway into the game in between.
//! The answers come from the admin socket, so on Unix alone.

#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest, LobbyCharacter, LobbyItem};
use packets::login::{LoginRequest, LoginResponse};
use packets::Packet;
use postgres::{Config, NoTls};
use serde_json::{json, Value};
use server::refdata::RefData;

mod common;
use common::Wire;

/// The server process with its files; killed when the test ends, also on a
/// failure.
struct Server {
    child: Child,
    dir: PathBuf,
    events: PathBuf,
    admin: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Starts the binary with `fixture`, a textdata folder holding the models
/// 1907 and 1933 (or `textdata`, the user's), and ephemeral ports.
fn start(name: &str, fixture: &Path, textdata: Option<&Path>) -> Server {
    start_with(name, fixture, textdata, &[])
}

/// [`start`] with the further settings `env`.
fn start_with(name: &str, fixture: &Path, textdata: Option<&Path>, env: &[(&str, &str)]) -> Server {
    let dir = std::env::temp_dir().join(format!("or-bench-{}-{name}", std::process::id()));
    let own = dir.join("textdata");
    std::fs::create_dir_all(&own).unwrap();
    // A player's model (type ids 1/1) and a monster's (1/2/1) with their walk
    // and run speeds, the monster with its rarity and its HP.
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
    std::fs::write(own.join("characterdata_test.txt"), rows.join("\n")).unwrap();
    // The user's rows for levels 10 and 11 (`leveldata.txt:10-11`).
    let levels = "10\t23500\t9\r\n11\t34898\t12\r\n";
    std::fs::write(own.join("leveldata.txt"), levels).unwrap();
    let (events, admin) = (dir.join("events.jsonl"), dir.join("admin.sock"));
    let child = Command::new(env!("CARGO_BIN_EXE_openroad-server"))
        .env("BENCH_FIXTURE", fixture)
        .env("BENCH_START_POS", "25000 969 0 1419")
        .env("BENCH_EVENTS", &events)
        .env("BENCH_ADMIN", &admin)
        .env("OPENROAD_TEXTDATA_DIR", textdata.unwrap_or(&own))
        .env("BENCH_GATEWAY", "127.0.0.1:0")
        .env("BENCH_AGENT", "127.0.0.1:0")
        .env_remove("DATABASE_URL")
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    Server {
        child,
        dir,
        events,
        admin,
    }
}

/// `fixture` as a file of its own in a fresh folder.
fn fixture_file(name: &str, fixture: &Value) -> PathBuf {
    let path = std::env::temp_dir().join(format!("or-fixture-{}-{name}.json", std::process::id()));
    std::fs::write(&path, fixture.to_string()).unwrap();
    path
}

/// A fixture of the bench's shape: `charakter_b` names only what differs from
/// `charakter`.
fn bench_fixture() -> Value {
    json!({
        "konto": {"name": "test", "passwort": "test"},
        "konto_b": {"name": "test2", "passwort": "test2"},
        "charakter": {"name": "Gilgamesh", "ref": 1907, "level": 10, "exp": 0, "gold": 100,
            "hp": 1000, "mp": 1000, "str": 20, "int": 20, "statuspunkte": 0},
        "charakter_b": {"name": "Enkidu"},
        "mobs": [{"key": "MOB", "uid": 8195, "ref": 1933, "hp": 1000, "region": 25000,
            "x": 969, "y": 0, "z": 369}],
    })
}

fn bytes(packet: Packet) -> Bytes {
    packet.into_serialize().1
}

/// The first event `ev` the server wrote, waiting for it up to 10 s.
fn event(file: &Path, ev: &str) -> Value {
    let started = Instant::now();
    loop {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        // Complete lines only: the server may be writing the next one.
        let complete = &text[..text.rfind('\n').map_or(0, |end| end + 1)];
        let found = complete
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("a JSON line"))
            .find(|line| line["ev"] == ev);
        if let Some(found) = found {
            return found;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "no {ev} event");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn address(ready: &Value, key: &str) -> SocketAddr {
    ready[key].as_str().unwrap().parse().unwrap()
}

fn admin(socket: &Path, command: &str) -> Value {
    let mut stream = UnixStream::connect(socket).expect("the admin socket accepts");
    writeln!(stream, "{command}").unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).expect("one JSON line")
}

/// Logs `user` in at the gateway; the token for the agent.
fn token(gateway: SocketAddr, user: &str, password: &str) -> u32 {
    let mut gateway = Wire::connect(gateway);
    let login = LoginRequest {
        content_id: 22,
        username: user.to_owned(),
        password: password.to_owned(),
        shard_id: 64,
    };
    gateway.send(0x6102, &bytes(Packet::LoginRequest(login)), true);
    let (opcode, body) = gateway.recv();
    let Ok(Packet::LoginResponse(LoginResponse {
        login_info: Some(agent),
        ..
    })) = Packet::deserialize(opcode, body)
    else {
        panic!("the fixture's account {user} logs in");
    };
    agent.agent_token
}

fn enter_agent(agent: SocketAddr, token: u32, user: &str) -> Wire {
    let mut client = Wire::connect(agent);
    let login = AgentLoginRequest {
        token,
        username: user.to_owned(),
        password: String::new(),
        content_id: 22,
        mac_address: [0; 6],
    };
    client.send(0x6103, &bytes(Packet::AgentLoginRequest(login)), true);
    assert_eq!(client.recv(), (0xA103, Bytes::from_static(&[0x01])));
    client
}

/// The characters the agent lists for a logged-in client.
fn lobby(client: &mut Wire) -> Vec<LobbyCharacter> {
    client.send(0x7007, &[0x02], false);
    let (opcode, body) = client.recv();
    let Ok(Packet::CharacterSelectionActionResponse(list)) = Packet::deserialize(opcode, body)
    else {
        panic!("0xB007 decodes");
    };
    list.characters.expect("a list").characters
}

/// The names of the characters the agent lists for a logged-in client.
fn listed(client: &mut Wire) -> Vec<String> {
    lobby(client).into_iter().map(|c| c.name).collect()
}

#[test]
fn the_bench_sees_a_character_enter_and_its_rejected_frames() {
    let fixture = fixture_file("walk", &bench_fixture());
    let server = start("walk", &fixture, None);
    let ready = event(&server.events, "ready");

    let token_a = token(address(&ready, "gateway"), "test", "test");
    let mut client = enter_agent(address(&ready, "agent"), token_a, "test");
    let join = CharacterJoinRequest {
        character_name: "Gilgamesh".to_owned(),
    };
    client.send(0x7001, &bytes(Packet::CharacterJoinRequest(join)), false);
    let entry: Vec<u16> = (0..5).map(|_| client.recv().0).collect();
    assert_eq!(entry, [0xB001, 0x34A5, 0x3013, 0x34A6, 0x3020]);
    client.send(0x3012, &[], false);

    let joined = event(&server.events, "player.joined");
    assert_eq!(joined["name"], "Gilgamesh");
    let players = admin(&server.admin, "players");
    assert_eq!(players["ok"], true);
    let player = &players["players"][0];
    assert_eq!(player["uid"], joined["uid"]);
    let at = (&player["region"], &player["x"], &player["z"]);
    assert_eq!(at, (&json!(25000), &json!(969.0), &json!(1419.0)));
    // The precondition of the bench's stat chains: a grant across level 10,
    // which asks 23500, then one within level 11.
    let grant = |exp| admin(&server.admin, &format!("grant-exp {} {exp}", joined["uid"]));
    let risen = json!({"ok": true, "leveled_up": true, "level": 11});
    assert_eq!(
        (grant(23500), grant(1)["leveled_up"].clone()),
        (risen, json!(false))
    );
    assert_eq!(
        admin(&server.admin, "loot"),
        json!({"ok": true, "drops": []})
    );

    // The fixture's monster stands where it says, with a uid and the HP of
    // the server: the entry's are the stub's.
    let mobs = admin(&server.admin, "mobs");
    let mob = &mobs["mobs"][0];
    assert!(mob["uid"].as_u64().is_some_and(|uid| uid != 8195), "{mob}");
    let fields = ["ref", "region", "x", "y", "z", "hp"].map(|k| (k, mob[k].clone()));
    let expected =
        json!({"ref": 1933, "region": 25000, "x": 969.0, "y": 0.0, "z": 369.0, "hp": 54});
    assert_eq!(Value::from_iter(fields), expected);

    // There is no action 12: the frame is reported, not answered.
    client.send(0x704F, &[12], false);
    let rejected = event(&server.events, "c2s.rejected");
    let expected = json!({"uid": joined["uid"], "op": "0x704F", "len": 1, "reason": "not_handled"});
    let fields = ["uid", "op", "len", "reason"].map(|k| (k, rejected[k].clone()));
    assert_eq!(Value::from_iter(fields), expected);

    // The second account has its own character, the rest laid over from
    // `charakter`.
    let token_b = token(address(&ready, "gateway"), "test2", "test2");
    let mut client_b = enter_agent(address(&ready, "agent"), token_b, "test2");
    assert_eq!(listed(&mut client_b), ["Enkidu"]);

    // A teleport from the admin socket: the client is told the region, and
    // after its 0x34B6 and 0x3012 the character stands there under a new uid
    // (0x303D comes after the server took the 0x3012).
    let to = format!("teleport {} 25000 976 -6 1834", joined["uid"]);
    assert_eq!(admin(&server.admin, &to), json!({"ok": true}));
    while client.recv().0 != 0x34B5 {}
    client.send(0x34B6, &[], false);
    let reload: Vec<u16> = (0..4).map(|_| client.recv().0).collect();
    assert_eq!(reload, [0x34A5, 0x3013, 0x34A6, 0x3020]);
    client.send(0x3012, &[], false);
    assert_eq!(client.recv().0, 0x303D);
    let there = &admin(&server.admin, "players")["players"][0];
    assert_ne!(there["uid"], joined["uid"]);
    assert_eq!((&there["x"], &there["z"]), (&json!(976.0), &json!(1834.0)));

    // The admin's kill: the client hears of the death first (0x3011), and
    // the dead die once.
    let kill = format!("kill {}", there["uid"]);
    assert_eq!(admin(&server.admin, &kill), json!({"ok": true}));
    while client.recv().0 != 0x3011 {}
    assert_eq!(admin(&server.admin, &kill)["ok"], false);
    let _ = std::fs::remove_file(fixture);
}

/// With `-` the commands go over the console. Players still get in when no more can come.
#[test]
fn the_console_takes_commands_as_the_socket_does() {
    let fixture = fixture_file("console", &bench_fixture());
    let mut server = start_with("console", &fixture, None, &[("BENCH_ADMIN", "-")]);
    let ready = event(&server.events, "ready");
    let mut console = server.child.stdin.take().unwrap();
    writeln!(console, "mobs").unwrap();
    let mut line = String::new();
    let mut answers = BufReader::new(server.child.stdout.take().unwrap());
    answers.read_line(&mut line).unwrap();
    let answer: Value = serde_json::from_str(&line).expect("one JSON line");
    assert_eq!(answer["mobs"][0]["ref"], 1933);

    drop(console);
    token(address(&ready, "gateway"), "test", "test");
    let _ = std::fs::remove_file(fixture);
}

/// What the server says when `wrong` ends it: exit 2 and a message, not a
/// panic. Waits for the end up to 10 s, like [`event`]: a server that takes
/// the fixture runs on.
fn ended_by(name: &str, wrong: &Value) -> String {
    ended_with(name, wrong, &[])
}

/// [`ended_by`] with the further settings `env`.
fn ended_with(name: &str, fixture: &Value, env: &[(&str, &str)]) -> String {
    ended_in(name, fixture, None, env)
}

/// [`ended_with`] on the textdata folder `textdata`.
fn ended_in(name: &str, fixture: &Value, textdata: Option<&Path>, env: &[(&str, &str)]) -> String {
    let fixture = fixture_file(name, fixture);
    let mut server = start_with(name, &fixture, textdata, env);
    let started = Instant::now();
    let status = loop {
        if let Some(status) = server.child.try_wait().unwrap() {
            break status;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the server took the fixture"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut stderr = String::new();
    let mut pipe = server.child.stderr.take().unwrap();
    std::io::Read::read_to_string(&mut pipe, &mut stderr).unwrap();
    let _ = std::fs::remove_file(fixture);
    assert_eq!(status.code(), Some(2), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
    stderr
}

/// A value the server cannot use ends it with a message that names the entry
/// it came from, not with a panic.
#[test]
fn a_wrong_fixture_value_ends_the_server_with_its_key() {
    let mut wrong = bench_fixture();
    wrong["charakter_b"]["ref"] = json!("x");
    let stderr = ended_by("wrong", &wrong);
    assert!(stderr.contains("charakter_b.ref"), "{stderr}");
    let mut foreign = bench_fixture();
    foreign["charakter"]["meisterschaften"] = json!([{"id": 13, "stufe": 1}]);
    let stderr = ended_by("foreign-mastery", &foreign);
    assert!(
        stderr.contains("charakter.meisterschaften[0].id 13"),
        "{stderr}"
    );
}

/// The log names the seed of the world's chance, the one `BENCH_WORLD_SEED`
/// sets or the one drawn, so that a run can be repeated; a seed that is no
/// number ends the server with its key.
#[test]
fn the_log_names_the_world_seed() {
    let fixture = fixture_file("seed", &bench_fixture());
    let seed_line = |env: &[(&str, &str)]| {
        let mut server = start_with("seed", &fixture, None, env);
        let stderr = BufReader::new(server.child.stderr.take().unwrap());
        // The seed comes before the listening addresses; a log without it
        // ends the search there rather than waiting on a running server.
        let mut lines = stderr.lines().map(Result::unwrap);
        let line = |l: &String| l.starts_with("world seed: ") || l.starts_with("gateway on ");
        lines.find(line).unwrap()
    };
    let named = seed_line(&[("BENCH_WORLD_SEED", "19")]);
    assert_eq!(named, "world seed: 19 (BENCH_WORLD_SEED)");
    let drawn = seed_line(&[]);
    assert!(
        drawn.ends_with("(drawn; BENCH_WORLD_SEED repeats it)"),
        "{drawn}"
    );
    let _ = std::fs::remove_file(fixture);
    let wrong = ended_with("bad-seed", &bench_fixture(), &[("BENCH_WORLD_SEED", "x")]);
    assert!(
        wrong.contains("BENCH_WORLD_SEED is not a number: x"),
        "{wrong}"
    );
}

/// Without a manifest next to its textdata the server starts and says the data
/// are unchecked; with one that a listed file no longer matches it refuses to
/// start, naming the file, while an unlisted file only warns.
#[test]
fn a_textdata_file_the_manifest_does_not_match_ends_the_server() {
    let fixture = fixture_file("no-manifest", &bench_fixture());
    let mut server = start("no-manifest", &fixture, None);
    let stderr = BufReader::new(server.child.stderr.take().unwrap());
    let mut lines = stderr.lines().map(Result::unwrap);
    let line = |l: &String| l.starts_with("manifest.json missing") || l.starts_with("gateway on ");
    let warned = lines.find(line).unwrap();
    assert!(warned.contains("data unchecked"), "{warned}");
    let _ = std::fs::remove_file(fixture);

    let root = std::env::temp_dir().join(format!("or-manifest-{}", std::process::id()));
    let textdata = root.join("textdata");
    std::fs::create_dir_all(&textdata).unwrap();
    std::fs::write(textdata.join("leveldata.txt"), "10\t23500\t9\r\n").unwrap();
    std::fs::write(textdata.join(".DS_Store"), "finder").unwrap();
    sro_textdata::manifest::write(&textdata, "").unwrap();
    std::fs::write(textdata.join(".DS_Store"), "finder again").unwrap();
    std::fs::write(textdata.join("extra.txt"), "x").unwrap();
    std::fs::write(textdata.join("leveldata.txt"), "10\t23501\t9\r\n").unwrap();
    let stderr = ended_in("changed", &bench_fixture(), Some(&textdata), &[]);
    assert!(stderr.contains("leveldata.txt: expected "), "{stderr}");
    // An unlisted file only warns, and Finder's `.DS_Store` is no data at all.
    assert!(stderr.contains("/extra.txt: unchecked"), "{stderr}");
    assert!(!stderr.contains(".DS_Store"), "{stderr}");
    let _ = std::fs::remove_dir_all(root);
}

/// A gold chance above 1000 per mille ends the server with its key.
#[test]
fn a_gold_chance_above_1000_ends_the_server() {
    let env = [("BENCH_GOLD_DROP_PERMILLE", "1001")];
    let wrong = ended_with("bad-gold", &bench_fixture(), &env);
    let named = "BENCH_GOLD_DROP_PERMILLE is not 0 to 1000: 1001";
    assert!(wrong.contains(named), "{wrong}");
}

/// An address that may hold no connection ends the server with its key.
#[test]
fn a_per_address_count_of_0_ends_the_server() {
    let env = [("BENCH_PER_ADDRESS", "0")];
    let wrong = ended_with("bad-per-address", &bench_fixture(), &env);
    let named = "BENCH_PER_ADDRESS is not 1 or more: 0";
    assert!(wrong.contains(named), "{wrong}");
}

/// So does a listener that may hold no connection.
#[test]
fn a_capacity_of_0_ends_the_server() {
    let env = [("BENCH_CAPACITY", "0")];
    let wrong = ended_with("bad-capacity", &bench_fixture(), &env);
    let named = "BENCH_CAPACITY is not 1 to 65535: 0";
    assert!(wrong.contains(named), "{wrong}");
}

/// So does a line about the steps every 0 seconds.
#[test]
fn step_times_every_0_seconds_end_the_server() {
    let env = [("BENCH_STEP_TIMES", "0")];
    let wrong = ended_with("bad-step-times", &bench_fixture(), &env);
    let named = "BENCH_STEP_TIMES is not 1 or more: 0";
    assert!(wrong.contains(named), "{wrong}");
}

/// A group part of 0 bytes ends the server with its key.
#[test]
fn a_group_part_of_0_bytes_ends_the_server() {
    let env = [("BENCH_GROUP_PART_BYTES", "0")];
    let wrong = ended_with("bad-part", &bench_fixture(), &env);
    let named = "BENCH_GROUP_PART_BYTES is not 1 to 32767: 0";
    assert!(wrong.contains(named), "{wrong}");
}

/// A monster entry whose model is no monster's ends the server the same way.
#[test]
fn a_mob_that_is_no_monster_ends_the_server_with_its_key() {
    let mut wrong = bench_fixture();
    wrong["mobs"][0]["ref"] = json!(1907);
    let stderr = ended_by("no-monster", &wrong);
    assert!(stderr.contains("mobs[0].ref 1907"), "{stderr}");
}

/// A worn item the user's itemdata does not hold ends the server the same
/// way, naming the entry and the code name.
#[test]
fn an_unknown_worn_item_ends_the_server_with_its_key() {
    let mut wrong = bench_fixture();
    wrong["charakter"]["ausruestung"] = json!([{"platz": 6, "codename": "ITEM_NOWHERE"}]);
    let stderr = ended_by("unknown-item", &wrong);
    let key = "charakter.ausruestung[0].codename ITEM_NOWHERE";
    assert!(stderr.contains(key), "{stderr}");
}

/// Without a database the log says at once that nothing will outlive the
/// server.
#[test]
fn a_server_without_a_database_warns_that_it_is_ephemeral() {
    let fixture = fixture_file("ephemeral", &bench_fixture());
    let mut server = start("ephemeral", &fixture, None);
    let stderr = BufReader::new(server.child.stderr.take().unwrap());
    let mut lines = stderr.lines().map(Result::unwrap);
    let line = |l: &String| l.starts_with("WARNING: ephemeral: ") || l.starts_with("gateway on ");
    let line = lines.find(line).unwrap();
    assert!(line.starts_with("WARNING: ephemeral: "), "{line}");
    let _ = std::fs::remove_file(fixture);
}

/// A database it cannot use ends the server rather than having it play on in
/// memory, and its message keeps the password to itself.
#[test]
fn a_database_it_cannot_use_ends_the_server() {
    let unreachable = "postgres://somebody:s3cret@127.0.0.1:1/none";
    for url in [unreachable, "postgres//somebody:s3cret@", ""] {
        let env = [("DATABASE_URL", url)];
        let stderr = ended_with("no-database", &bench_fixture(), &env);
        assert!(stderr.contains("openroad-server: DATABASE_URL"), "{stderr}");
        assert!(!stderr.contains("s3cret"), "{stderr}");
    }
}

/// With a database the server makes its tables there, and the next one goes on
/// where the last one was killed. The log says which database it is, and
/// never the password.
#[test]
#[ignore = "needs a database: make gate db"]
fn a_database_keeps_the_accounts_over_a_kill() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL names the database");
    let config: Config = url.parse().unwrap();
    let mut database = config.connect(NoTls).unwrap();
    let schema = format!("bench_test_{}", std::process::id());
    database
        .batch_execute(&format!("CREATE SCHEMA {schema}"))
        .unwrap();
    let url = format!("{url}?options=-csearch_path%3D{schema}");
    let fixture = fixture_file("database", &bench_fixture());
    let enter = || {
        let server = start_with("database", &fixture, None, &[("DATABASE_URL", &url)]);
        let ready = event(&server.events, "ready");
        let token = token(address(&ready, "gateway"), "test", "test");
        let client = enter_agent(address(&ready, "agent"), token, "test");
        (server, client)
    };
    let killed = |mut server: Server| {
        server.child.kill().unwrap();
        let mut log = String::new();
        let mut stderr = server.child.stderr.take().unwrap();
        std::io::Read::read_to_string(&mut stderr, &mut log).unwrap();
        log
    };

    let (server, mut client) = enter();
    assert_eq!(lobby(&mut client)[0].level, 10);
    let join = CharacterJoinRequest {
        character_name: "Gilgamesh".to_owned(),
    };
    client.send(0x7001, &bytes(Packet::CharacterJoinRequest(join)), false);
    while client.recv().0 != 0x3020 {}
    client.send(0x3012, &[], false);
    let joined = event(&server.events, "player.joined");
    let grant = format!("grant-exp {} 23500", joined["uid"]);
    assert_eq!(admin(&server.admin, &grant)["level"], 11);
    let level = format!("SELECT level FROM {schema}.characters WHERE name = 'Gilgamesh'");
    let started = Instant::now();
    while database.query_one(&level, &[]).unwrap().get::<_, i16>(0) != 11 {
        assert!(started.elapsed() < Duration::from_secs(10), "it is written");
        std::thread::sleep(Duration::from_millis(5));
    }
    let first = killed(server);

    let (server, mut client) = enter();
    assert_eq!(lobby(&mut client)[0].level, 11);
    let second = killed(server);
    let there = "BENCH_FIXTURE konto: the account test exists and stays as it is";
    assert!(second.contains(there) && !first.contains(there), "{second}");
    let password = String::from_utf8_lossy(config.get_password().unwrap());
    for log in [first, second] {
        assert!(log.contains("store: PostgreSQL, database "), "{log}");
        assert!(!log.contains(&*password), "{log}");
    }
    let _ = std::fs::remove_file(fixture);
    let drop = format!("DROP SCHEMA {schema} CASCADE");
    database.batch_execute(&drop).unwrap();
}

/// The bench's own fixture: its monsters stand where it says, and both of its
/// accounts log in and list their characters, wearing the items the fixture
/// names, in slot order, as the user's itemdata numbers them.
#[test]
#[ignore = "needs the bench's files: OPENROAD_BENCH_FIXTURE=<startwelt.json> \
            OPENROAD_TEXTDATA_DIR=<textdata> cargo test -p server --test bench -- --ignored"]
fn the_benchs_own_fixture_starts_the_server() {
    let fixture = PathBuf::from(std::env::var("OPENROAD_BENCH_FIXTURE").unwrap());
    let textdata = PathBuf::from(std::env::var("OPENROAD_TEXTDATA_DIR").unwrap());
    let entries: Value = serde_json::from_str(&std::fs::read_to_string(&fixture).unwrap()).unwrap();
    let refdata = RefData::load(&textdata).unwrap();
    let server = start("own", &fixture, Some(&textdata));
    let ready = event(&server.events, "ready");
    let mobs = admin(&server.admin, "mobs");
    let at = |m: &Value| ["ref", "region", "x", "y", "z"].map(|k| m[k].as_f64());
    for mob in entries["mobs"].as_array().unwrap() {
        let mut placed = mobs["mobs"].as_array().unwrap().iter();
        assert!(placed.any(|m| at(m) == at(mob)), "{mob}");
    }
    for (konto, charakter) in [("konto", "charakter"), ("konto_b", "charakter_b")] {
        let user = entries[konto]["name"].as_str().unwrap();
        let password = entries[konto]["passwort"]
            .as_str()
            .or(entries["konto"]["passwort"].as_str())
            .unwrap();
        let agent = token(address(&ready, "gateway"), user, password);
        let mut client = enter_agent(address(&ready, "agent"), agent, user);
        // A list the suffixed entry names replaces the unsuffixed one's.
        let named = |field: &str| -> Vec<u32> {
            let list = entries[charakter].get(field);
            let list = list.unwrap_or(&entries["charakter"][field]);
            let mut worn: Vec<(u64, u32)> = Vec::new();
            for w in list.as_array().unwrap() {
                let id = refdata.item_named(w["codename"].as_str().unwrap());
                worn.push((w["platz"].as_u64().unwrap(), id.unwrap()));
            }
            worn.sort_unstable();
            worn.into_iter().map(|(_, id)| id).collect()
        };
        let ids = |items: &[LobbyItem]| -> Vec<u32> { items.iter().map(|i| i.id).collect() };
        let shown: Vec<_> = (lobby(&mut client).iter())
            .map(|c| (c.name.clone(), ids(&c.char_items), ids(&c.avatar_items)))
            .collect();
        let name = entries[charakter]["name"].as_str().unwrap().to_owned();
        assert_eq!(shown, [(name, named("ausruestung"), named("avatar"))]);
    }
}
