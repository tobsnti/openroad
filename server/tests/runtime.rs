//! The server on sockets: a client walks the gateway and enters the world over
//! loopback, and a connection's limits hold.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::ops::Range;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::prelude::{
    AgentLoginRequest, CharacterJoinRequest, ChatUpdate, MovementRequest,
};
use packets::gateway::PatchRequest;
use packets::login::{LoginInfo, LoginRequest, LoginResponse};
use packets::Packet;
use server::gateway::Gateway;
use server::grant_exp;
use server::output::say;
use server::persist::rows::{Change, Row, Table, Value};
use server::persist::{PATIENCE, STORE_FAILED};
use server::runtime::{
    end_on_panic, start, Config, Notice, Peer, Running, Why, GATEWAY_IDLE, HANDSHAKE, INBOUND,
};
use server::store::{MemoryStore, Store};
use server::tick::STEPS_PER_SECOND;
use server::transport::Broken;
use server::world::{Phase, SessionId, World};
use sro_net::sequence::Sequence;

mod common;
use common::{level_10, threads, Wire};

/// A running server with `admin` (password `secret`) and Hero, and its store.
fn server(
    capacity: u16,
    handshake: Duration,
    gateway_idle: Duration,
) -> (Running, Arc<MemoryStore>) {
    noticed(capacity, handshake, gateway_idle, |_| {})
}

/// [`server`], its connections' notices going to `notice`.
fn noticed(
    capacity: u16,
    handshake: Duration,
    gateway_idle: Duration,
    notice: impl Fn(Notice) + Send + Sync + 'static,
) -> (Running, Arc<MemoryStore>) {
    started(config(capacity, handshake, gateway_idle), notice)
}

fn config(capacity: u16, handshake: Duration, gateway_idle: Duration) -> Config {
    let loopback = common::loopback();
    Config {
        gateway: Gateway {
            capacity,
            ..loopback.gateway
        },
        handshake,
        gateway_idle,
        // A test's clients all come from one address.
        per_address: usize::from(capacity),
        ..loopback
    }
}

/// A server on `config` with `admin` (password `secret`) and Hero.
fn started(
    config: Config,
    notice: impl Fn(Notice) + Send + Sync + 'static,
) -> (Running, Arc<MemoryStore>) {
    let mut store = MemoryStore::default();
    store.add_account("admin", "secret", vec![level_10("Hero")]);
    let store = Arc::new(store);
    let (world, _) = common::world_with(store.clone(), &[]);
    let running = start(config, world, |_, _| {}, notice).expect("the server starts");
    (running, store)
}

fn bytes(packet: Packet) -> Bytes {
    packet.into_serialize().1
}

/// The client names itself, and reads the server's answer. The original client
/// encrypts this and its logins on the way out [V capture, original client].
fn identify(client: &mut Wire) {
    client.send(0x2001, b"\x09\x00SR_Client\x00", true);
    assert_eq!(client.recv().0, 0x2001);
}

/// `admin` logs in at the gateway, which answers with 0xA102.
fn ask_to_login(gateway: &mut Wire) {
    let login = LoginRequest {
        content_id: 22,
        username: "admin".to_owned(),
        password: "secret".to_owned(),
        shard_id: 64,
    };
    gateway.send(0x6102, &bytes(Packet::LoginRequest(login)), true);
}

/// Where the gateway says the agent is, when `admin` has logged in.
fn gateway_login(server: &Running) -> LoginInfo {
    let mut gateway = Wire::connect(server.gateway);
    identify(&mut gateway);
    let patch = PatchRequest {
        locale: 22,
        module_name: "SR_Client".to_owned(),
        version: 188,
    };
    gateway.send(0x6100, &bytes(Packet::PatchRequest(patch)), true);
    assert_eq!(gateway.recv(), (0xA100, Bytes::from_static(&[0x01])));
    ask_to_login(&mut gateway);
    let (opcode, body) = gateway.recv();
    let Ok(Packet::LoginResponse(LoginResponse {
        login_info: Some(agent),
        ..
    })) = Packet::deserialize(opcode, body)
    else {
        panic!("a successful login");
    };
    agent
}

/// `admin` logs in at the agent with the gateway's `token`.
fn agent_login(server: &Running, token: u32) -> Wire {
    let mut agent = Wire::connect(server.agent);
    identify(&mut agent);
    let login = AgentLoginRequest {
        token,
        username: "admin".to_owned(),
        password: "secret".to_owned(),
        content_id: 22,
        mac_address: [0; 6],
    };
    agent.send(0x6103, &bytes(Packet::AgentLoginRequest(login)), true);
    assert_eq!(agent.recv(), (0xA103, Bytes::from_static(&[0x01])));
    agent
}

#[test]
fn a_client_walks_the_gateway_and_enters_the_world_over_sockets() {
    let (server, store) = server(10, HANDSHAKE, GATEWAY_IDLE);
    let agent = gateway_login(&server);
    assert_eq!(agent.agent_port, server.agent.port());

    let mut agent_wire = agent_login(&server, agent.agent_token);
    agent_wire.send(0x7007, &[0x02], false);
    assert_eq!(agent_wire.recv().0, 0xB007);
    let join = CharacterJoinRequest {
        character_name: "Hero".to_owned(),
    };
    agent_wire.send(0x7001, &bytes(Packet::CharacterJoinRequest(join)), false);
    let entry: Vec<u16> = (0..5).map(|_| agent_wire.recv().0).collect();
    assert_eq!(entry, [0xB001, 0x34A5, 0x3013, 0x34A6, 0x3020]);
    agent_wire.send(0x3012, &[], false);
    let names = || {
        server.query(|world| {
            world
                .players()
                .map(|(_, p)| p.character.name.clone())
                .collect()
        })
    };
    let started = Instant::now();
    while names() != Some(vec!["Hero".to_owned()]) {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the character enters the game"
        );
    }

    // From the next step on the shard list counts it.
    let mut title = Wire::connect(server.gateway);
    let mut online = || {
        title.send(0x6101, &[], false);
        let (opcode, body) = title.recv();
        let Ok(Packet::ShardListResponse(list)) = Packet::deserialize(opcode, body) else {
            panic!("the shard list");
        };
        list.shards[0].online_count
    };
    let started = Instant::now();
    while online() != 1 {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the shard list counts the character"
        );
    }

    // It turns and leaves: five seconds later it is gone, and the storage thread writes it as it
    // left.
    let turn = MovementRequest::ToAngle { angle: 0x4000 };
    agent_wire.send(0x7021, &bytes(Packet::MovementRequest(turn)), false);
    drop(agent_wire);
    let (account, _) = store.account("admin").unwrap().expect("seeded");
    let heading = || store.characters(account).unwrap()[0].position.heading;
    let started = Instant::now();
    while heading() != 0x4000 {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the store has the character as it left"
        );
    }
}

/// A client that reaches the agent through a relay is told the relay's
/// address, not the one the agent listens on.
#[test]
fn the_gateway_announces_the_agent_address_it_is_given() {
    let mut config = config(10, HANDSHAKE, GATEWAY_IDLE);
    (config.gateway.agent_ip, config.gateway.agent_port) = ("192.0.2.7".to_owned(), 4002);
    let (server, _) = started(config, |_| {});
    let agent = gateway_login(&server);
    assert_eq!(
        (agent.agent_ip.as_str(), agent.agent_port),
        ("192.0.2.7", 4002)
    );
}

/// Reads what the server sends until it closes the connection; how long that
/// took.
fn until_closed(mut stream: TcpStream) -> Duration {
    let started = Instant::now();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut buf = [0u8; 256];
    while stream.read(&mut buf).expect("closed, not timed out") > 0 {}
    started.elapsed()
}

#[test]
fn a_connection_that_does_not_finish_its_handshake_is_closed() {
    let (server, _) = server(10, Duration::from_millis(300), GATEWAY_IDLE);
    for listener in [server.agent, server.gateway] {
        let silent = TcpStream::connect(listener).unwrap();
        assert!(until_closed(silent) < Duration::from_secs(2));
    }
}

#[test]
fn a_silent_gateway_connection_is_closed() {
    let (server, _) = server(10, HANDSHAKE, Duration::from_millis(300));
    let gateway = Wire::connect(server.gateway);
    assert!(until_closed(gateway.into_stream()) < Duration::from_secs(2));
}

/// A client that is gone without a word, its network for one, does not keep
/// its account: the agent closes the silent connection, and the account logs in
/// again.
#[test]
fn a_silent_agent_connection_is_closed_and_its_account_logs_in_again() {
    let mut config = config(10, HANDSHAKE, GATEWAY_IDLE);
    config.agent_idle = Duration::from_millis(300);
    let (server, _) = started(config, |_| {});
    let silent = agent_login(&server, gateway_login(&server).agent_token);
    assert!(until_closed(silent.into_stream()) < Duration::from_secs(2));
    agent_login(&server, gateway_login(&server).agent_token);
}

/// A client is not gone while anything of it arrives, however slowly: here its
/// heartbeats come byte by byte, for twice the idle time.
#[test]
fn a_client_whose_bytes_trickle_in_stays() {
    let mut config = config(10, HANDSHAKE, GATEWAY_IDLE);
    config.agent_idle = Duration::from_secs(1);
    let (server, _) = started(config, |_| {});
    let mut slow = agent_login(&server, gateway_login(&server).agent_token);
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(2) {
        for byte in slow.client.send(0x2002, &[], false) {
            slow.stream().write_all(&[byte]).unwrap();
            thread::sleep(Duration::from_millis(100));
        }
    }
    slow.send(0x7007, &[0x02], false);
    assert_eq!(slow.recv().0, 0xB007);
}

/// A listener holds no more connections than the shard's capacity; the next is
/// closed at once.
#[test]
fn a_listener_holds_at_most_the_shards_capacity() {
    let (server, _) = server(2, HANDSHAKE, GATEWAY_IDLE);
    let _held = [Wire::connect(server.agent), Wire::connect(server.agent)];
    let third = TcpStream::connect(server.agent).unwrap();
    assert!(until_closed(third) < Duration::from_secs(1));
}

/// Whether `listener` serves one more connection: it opens the handshake with
/// it, and closes one it has no place for at once.
fn has_a_place(listener: SocketAddr) -> bool {
    let mut next = TcpStream::connect(listener).unwrap();
    next.read(&mut [0u8; 1]).is_ok_and(|n| n > 0)
}

/// Waits until `listener` has a free place again, doing `meanwhile` every 10 ms.
fn until_a_place_is_free(listener: SocketAddr, mut meanwhile: impl FnMut()) {
    let started = Instant::now();
    while !has_a_place(listener) {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the client keeps its place"
        );
        meanwhile();
        thread::sleep(Duration::from_millis(10));
    }
}

/// An address that has its connections is closed any further one at once, on
/// either listener, and gets the next when some of them have left.
#[test]
fn an_address_holds_no_more_connections_than_it_may() {
    let mut config = config(10, HANDSHAKE, GATEWAY_IDLE);
    config.per_address = 2;
    let (server, _) = started(config, |_| {});
    for listener in [server.agent, server.gateway] {
        let held = [Wire::connect(listener), Wire::connect(listener)];
        assert!(!has_a_place(listener));
        drop(held);
        until_a_place_is_free(listener, || {});
    }
}

/// Lines of chat of `len` bytes each, numbered by their speaker.
fn chat(lines: Range<u32>, len: usize) -> impl Iterator<Item = Packet> {
    lines.map(move |sender_id| {
        Packet::ChatUpdate(ChatUpdate::All {
            sender_id,
            message: "x".repeat(len),
        })
    })
}

/// The world sends its first session [`chat`], in one turn.
fn send_chat(server: &Running, lines: Range<u32>, len: usize) {
    server.act(move |world| chat(lines, len).for_each(|line| world.send(SessionId(1), line)));
}

/// A client that takes nothing of what the world sends it is cut off once it is
/// as far behind as the outbox lets it be, although its connection is waiting
/// for the full socket.
#[test]
fn a_client_that_does_not_read_is_cut_off() {
    let (server, _) = server(1, HANDSHAKE, GATEWAY_IDLE);
    let mut deaf = Wire::connect(server.agent);
    identify(&mut deaf);
    until_a_place_is_free(server.agent, || send_chat(&server, 0..1000, 100));
}

/// Behind by less than that, it is cut off when its socket took nothing for the
/// idle time, whatever it still sends.
#[test]
fn a_client_whose_socket_is_full_is_cut_off_after_the_idle_time() {
    let mut config = config(1, HANDSHAKE, GATEWAY_IDLE);
    config.agent_idle = Duration::from_millis(500);
    let (server, _) = started(config, |_| {});
    let mut deaf = Wire::connect(server.agent);
    identify(&mut deaf);
    send_chat(&server, 0..1000, 5000);
    until_a_place_is_free(server.agent, || {
        let heartbeat = deaf.client.send(0x2002, &[], false);
        let _ = deaf.stream().write_all(&heartbeat);
    });
}

/// Whom the server cut off, one after the other, and why.
type Ends = Arc<Mutex<Vec<(Option<SocketAddr>, Why)>>>;

/// An empty list of them, and the notice that fills it.
fn ends() -> (Ends, impl Fn(Notice) + Send + Sync) {
    let ends = Ends::default();
    let heard = ends.clone();
    let notice = move |notice: Notice| {
        if let Notice::Ended { peer, why, .. } = notice {
            heard.lock().unwrap().push((peer.address, why));
        }
    };
    (ends, notice)
}

/// The gateway takes no request before the answer to the last one is out: a
/// client that asks and asks and never reads leaves it waiting, for the idle
/// time. Its requests are fewer than it may send at once, so the answers are
/// long: 10 MB, more than the sockets hold.
#[test]
fn a_gateway_client_that_does_not_read_is_cut_off() {
    let mut config = config(1, HANDSHAKE, Duration::from_millis(500));
    config.gateway.shard_name = "x".repeat(20_000);
    let (ends, notice) = ends();
    let (server, _) = started(config, notice);
    let mut deaf = Wire::connect(server.gateway);
    for _ in 0..500 {
        deaf.send(0x6101, &[], false);
    }
    until_a_place_is_free(server.gateway, || {});
    let deaf = deaf.stream().local_addr().ok();
    assert_eq!(ends.lock().unwrap()[0], (deaf, Why::Deadline));
}

/// Nobody waits for clients that do not read, although there is one more of them
/// than the network has threads.
#[test]
fn clients_that_do_not_read_hold_nobody_up() {
    let (server, _) = server(100, HANDSHAKE, GATEWAY_IDLE);
    let connect = |_| {
        let mut client = Wire::connect(server.agent);
        identify(&mut client);
        client
    };
    let cores = thread::available_parallelism().unwrap().get();
    let deaf: Vec<Wire> = (0..=cores).map(connect).collect();
    let mut reads = connect(0);
    let everybody = 1..=deaf.len() as u32 + 1;
    server.act(move |world| {
        for session in everybody {
            chat(0..1000, 5000).for_each(|line| world.send(SessionId(session), line));
        }
    });
    for line in chat(0..1000, 5000) {
        assert_eq!(reads.recv(), line.into_serialize());
    }
}

/// The title screens go on while logins wait, here for a world that stands
/// still, although there are more of them than are answered at once.
#[test]
fn logins_that_wait_hold_no_other_gateway_client_up() {
    let (server, _) = server(100, HANDSHAKE, GATEWAY_IDLE);
    let (go_on, wait) = mpsc::sync_channel(0);
    thread::scope(|threads| {
        threads.spawn(|| server.act(move |_| wait.iter().last()));
        // Once the world has taken this, it waits for the next.
        go_on.send(()).unwrap();
        let mut logins: Vec<Wire> = (0..20).map(|_| Wire::connect(server.gateway)).collect();
        logins.iter_mut().for_each(ask_to_login);
        identify(&mut Wire::connect(server.gateway));
        drop(go_on);
        for login in &mut logins {
            assert_eq!(login.recv().0, 0xA102);
        }
    });
}

/// A client that reads slowly is not one that does not read: over twice the
/// idle time it takes 5 MB, more than the sockets hold, and misses nothing.
#[test]
fn a_client_that_reads_slowly_gets_every_frame() {
    let mut config = config(10, HANDSHAKE, GATEWAY_IDLE);
    config.agent_idle = Duration::from_secs(1);
    let (server, _) = started(config, |_| {});
    let mut slow = Wire::connect(server.agent);
    identify(&mut slow);
    send_chat(&server, 0..1000, 5000);
    for (n, line) in chat(0..1000, 5000).enumerate() {
        if n % 50 == 0 {
            thread::sleep(Duration::from_millis(100));
            slow.send(0x2002, &[], false);
        }
        assert_eq!(slow.recv(), line.into_serialize());
    }
}

/// The world closes a session whose client is behind, here over a login
/// without a ticket: the client still gets all it was sent, the refusal last.
#[test]
fn a_closed_session_gets_its_last_frames() {
    let (server, _) = server(10, HANDSHAKE, GATEWAY_IDLE);
    let mut behind = Wire::connect(server.agent);
    identify(&mut behind);
    // Four turns: the first fills the socket, the second waits for the
    // connection, and the others are still in the session's queue.
    for turn in 0..4 {
        send_chat(&server, turn * 250..(turn + 1) * 250, 5000);
    }
    let login = AgentLoginRequest {
        token: 0,
        username: "admin".to_owned(),
        password: "secret".to_owned(),
        content_id: 22,
        mac_address: [0; 6],
    };
    behind.send(0x6103, &bytes(Packet::AgentLoginRequest(login)), true);
    while server.query(|world| world.phase(SessionId(1))) != Some(Some(Phase::Closed)) {}
    for line in chat(0..1000, 5000) {
        assert_eq!(behind.recv(), line.into_serialize());
    }
    assert_eq!(behind.recv(), (0xA103, Bytes::from_static(&[0x02, 0x01])));
    until_closed(behind.into_stream());
}

/// A frame the wire has no size for ends the connection it was for, and not the
/// world of the others.
#[test]
fn a_frame_too_long_for_the_wire_ends_its_connection_alone() {
    let (server, _) = server(10, HANDSHAKE, GATEWAY_IDLE);
    let (mut first, mut other) = (Wire::connect(server.agent), Wire::connect(server.agent));
    identify(&mut first);
    identify(&mut other);
    send_chat(&server, 0..1, 40_000);
    until_closed(first.into_stream());
    identify(&mut other);
}

/// A panic in a connection, here out of its notice, ends that connection like
/// any other end: its place is free again, and its session is gone from the
/// world with its account.
#[test]
fn a_panic_in_a_connection_frees_its_place_and_its_session() {
    let (server, _) = noticed(1, HANDSHAKE, GATEWAY_IDLE, |notice| {
        let is_end = matches!(notice, Notice::Ended { .. });
        assert!(!is_end, "the panic of this test");
    });
    let client = agent_login(&server, gateway_login(&server).agent_token);
    let mut broken = client.client.send(0x2002, &[], false);
    broken[5] ^= 0xFF;
    client.stream().write_all(&broken).unwrap();
    until_a_place_is_free(server.agent, || {});
    assert_eq!(
        server.query(|world| world.phase(SessionId(1))),
        Some(None::<Phase>)
    );
}

/// A step that is due does not wait until nobody asks anything of the world any
/// more: here four callers see to it that there is always a command waiting.
#[test]
fn the_world_steps_on_while_commands_keep_coming() {
    let (server, _) = server(10, HANDSHAKE, GATEWAY_IDLE);
    let done = AtomicBool::new(false);
    let stepped = thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    server.query(|_| thread::sleep(Duration::from_millis(1)));
                }
            });
        }
        let steps = || server.query(World::steps).expect("the world runs");
        let started = Instant::now();
        while steps() < STEPS_PER_SECOND && started.elapsed() < Duration::from_secs(5) {}
        let stepped = steps();
        done.store(true, Ordering::Relaxed);
        stepped
    });
    assert!(stepped >= STEPS_PER_SECOND, "{stepped} steps in 5 s");
}

/// A world that stood still makes up for one second and not for the others, or
/// its players would see it race. Here it stands still for three.
#[test]
fn a_world_that_stood_still_makes_up_for_one_second() {
    let (server, _) = server(1, HANDSHAKE, GATEWAY_IDLE);
    let steps = || server.query(World::steps).expect("the world runs");
    let (started, before) = (Instant::now(), steps());
    server.query(|_| thread::sleep(Duration::from_secs(3)));
    // Time enough for all the steps that it missed.
    thread::sleep(Duration::from_secs(1));
    let stepped = (steps() - before) as f64 / STEPS_PER_SECOND as f64;
    let lost = started.elapsed().as_secs_f64() - stepped;
    assert!((1.5..2.5).contains(&lost), "{lost} s are lost");
}

/// While the world stands still, one connection has as many frames waiting as
/// it may, and another one more: that one is cut off at once, and the first
/// goes on when the world does.
#[test]
fn a_connection_with_too_many_frames_waiting_is_cut_off_and_no_other() {
    let (ends, notice) = ends();
    let (server, _) = noticed(10, HANDSHAKE, GATEWAY_IDLE, notice);
    let (mut full, mut flooding) = (Wire::connect(server.agent), Wire::connect(server.agent));
    identify(&mut full);
    identify(&mut flooding);
    let flooder = flooding.stream().local_addr().ok();
    let (stands, standing) = mpsc::channel();
    let (go_on, wait) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let go_on = go_on;
        scope.spawn(|| {
            server.query(move |_| {
                stands.send(()).unwrap();
                let _ = wait.recv();
            })
        });
        standing.recv().unwrap();
        for _ in 0..INBOUND {
            full.send(0x2002, &[], false);
            flooding.send(0x2002, &[], false);
        }
        flooding.send(0x2002, &[], false);
        assert!(until_closed(flooding.into_stream()) < Duration::from_secs(2));
        drop(go_on);
    });
    // An answer from behind the waiting frames: the world has taken them.
    server.query(|_| ());
    identify(&mut full);
    assert_eq!(*ends.lock().unwrap(), [(flooder, Why::Flooded)]);
}

/// On either listener a client may send some hundred frames at once, and is cut
/// off when it goes on like that, although each of them was taken at once.
#[test]
fn a_client_that_sends_without_end_is_cut_off_and_no_other() {
    let (ends, notice) = ends();
    let (server, _) = noticed(10, HANDSHAKE, GATEWAY_IDLE, notice);
    for listener in [server.gateway, server.agent] {
        let (mut flooding, mut other) = (Wire::connect(listener), Wire::connect(listener));
        let flooder = flooding.stream().local_addr().ok();
        for _ in 0..5 {
            for _ in 0..100 {
                flooding.send(0x2002, &[], false);
            }
            // Its answer comes when all before it are taken.
            identify(&mut flooding);
        }
        assert!(ends.lock().unwrap().is_empty());
        let mut socket = flooding.stream();
        for _ in 0..100 {
            // The server may be gone before the last one.
            let _ = socket.write_all(&flooding.client.send(0x2002, &[], false));
        }
        let _ = socket.read_to_end(&mut Vec::new());
        identify(&mut other);
        let ended = std::mem::take(&mut *ends.lock().unwrap());
        assert_eq!(ended, [(flooder, Why::Flooded)]);
    }
}

/// The server says why it let a connection go, with the seeds the client was
/// to stamp its frames with: here an answer whose sequence byte is wrong.
#[test]
fn a_connection_ended_over_its_security_bytes_is_noticed_with_its_seeds() {
    let notices = Arc::new(Mutex::new(Vec::new()));
    let heard = notices.clone();
    let (server, _) = noticed(10, HANDSHAKE, GATEWAY_IDLE, move |notice| {
        heard.lock().unwrap().push(notice)
    });
    let mut client = TcpStream::connect(server.agent).unwrap();
    let mut opening = [0u8; 6 + 37];
    client.read_exact(&mut opening).unwrap();
    let seed = |at: usize| u32::from_le_bytes(opening[6 + at..10 + at].try_into().unwrap());
    let seeds = (seed(9), seed(13));
    let wrong = Sequence::from(seeds.0).next() ^ 0xFF;
    let mut answer = vec![12, 0, 0x00, 0x50, wrong, 0];
    answer.extend([0u8; 12]);
    client.write_all(&answer).unwrap();
    let address = client.local_addr().ok();
    until_closed(client);

    let peer = Peer {
        listener: "agent",
        address,
        seeds,
    };
    let ended = Notice::Ended {
        peer: peer.clone(),
        established: false,
        why: Why::Broken(Broken::SecurityBytes),
    };
    assert_eq!(*notices.lock().unwrap(), [Notice::Opened(peer), ended]);
}

/// Set for a child process, a test of this program run by another one.
const CHILD: &str = "OPENROAD_TEST_CHILD";

/// The child process `test`, and where what it says to standard error goes.
fn child(test: &str, says: Stdio) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--ignored", "--nocapture"])
        .env(CHILD, "1")
        .stdout(Stdio::null())
        .stderr(says)
        .spawn()
        .unwrap()
}

/// How the child process `test` ended, for which it has twenty seconds.
fn end_of(test: &str) -> ExitStatus {
    let mut child = child(test, Stdio::null());
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        thread::sleep(Duration::from_millis(5));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    panic!("{test} goes on");
}

/// Clients cost the server no threads. It is `ps` that counts them, so on Unix alone.
#[cfg(unix)]
#[test]
fn a_hundred_clients_run_on_the_threads_of_none() {
    assert!(end_of("the_server_with_a_hundred_clients").success());
}

#[test]
#[ignore = "a child process of a_hundred_clients_run_on_the_threads_of_none"]
fn the_server_with_a_hundred_clients() {
    if std::env::var_os(CHILD).is_some() {
        let (server, _) = server(100, HANDSHAKE, GATEWAY_IDLE);
        // The first line of the log starts the thread that writes them all. One comes with the
        // hundredth client, for its address may have no more.
        say("a hundred clients come".to_owned());
        let before = threads();
        let connect = |_| {
            let mut client = Wire::connect(server.agent);
            identify(&mut client);
            client
        };
        let _clients: Vec<Wire> = (0..100).map(connect).collect();
        assert_eq!(threads(), before);
    }
}

/// A store like any other until the server runs, and then one that writes like this. What the
/// world writes before that depends on the time of day: a war for a shrine may be on.
struct Faulty {
    store: MemoryStore,
    runs: AtomicBool,
    write: fn() -> Result<(), String>,
}

impl Store for Faulty {
    fn read(
        &self,
        table: &'static Table,
        only: &[(&'static str, Value)],
    ) -> Result<Vec<Row>, String> {
        self.store.read(table, only)
    }

    fn write(&self, changes: &[Change]) -> Result<(), String> {
        if self.runs.load(Ordering::Relaxed) {
            return (self.write)();
        }
        self.store.write(changes)
    }
}

/// A server on a [`Faulty`] store with Hero in its world.
fn faulty(write: fn() -> Result<(), String>) -> (Running, u32) {
    let mut store = MemoryStore::default();
    store.add_account("Hero", "", vec![level_10("Hero")]);
    let runs = AtomicBool::new(false);
    let store = Arc::new(Faulty { store, runs, write });
    let (world, entered) = common::world_with(store.clone(), &["Hero"]);
    store.runs.store(true, Ordering::Relaxed);
    let server = start(common::loopback(), world, |_, _| {}, |_| {});
    (server.expect("the server starts"), entered[0].1)
}

fn no_space() -> Result<(), String> {
    Err("no space left".to_owned())
}

fn hang() -> Result<(), String> {
    loop {
        thread::park();
    }
}

/// What the store did not take, no later action may build on.
#[test]
fn a_server_whose_store_fails_ends() {
    let status = end_of("the_server_whose_store_fails");
    assert_eq!(status.code(), Some(STORE_FAILED));
}

#[test]
#[ignore = "a child process of a_server_whose_store_fails_ends"]
fn the_server_whose_store_fails() {
    if std::env::var_os(CHILD).is_some() {
        let (server, hero) = faulty(no_space);
        server.act(move |world| grant_exp(world, hero, 1));
        thread::sleep(Duration::from_secs(5));
    }
}

/// A store that hangs holds the world once the queue is full, and ends the
/// server when it has not gone on in time.
#[test]
fn a_server_whose_store_hangs_ends() {
    let started = Instant::now();
    let status = end_of("the_server_whose_store_hangs");
    assert_eq!(status.code(), Some(STORE_FAILED));
    assert!(started.elapsed() >= PATIENCE);
}

#[test]
#[ignore = "a child process of a_server_whose_store_hangs_ends"]
fn the_server_whose_store_hangs() {
    if std::env::var_os(CHILD).is_some() {
        let (server, hero) = faulty(hang);
        loop {
            server.act(move |world| grant_exp(world, hero, 1));
        }
    }
}

/// How long the next server runs before its world hangs.
const RUNS: Duration = Duration::from_secs(3);

/// The watchdog says what a world hangs over, here something that was asked of it. It counts from
/// the last step: a world that takes its steps is left alone.
#[test]
fn a_server_whose_world_hangs_says_so() {
    let started = Instant::now();
    let mut child = child("the_server_whose_world_hangs", Stdio::piped());
    let said = BufReader::new(child.stderr.take().unwrap()).lines();
    let line = said.map(Result::unwrap).find(|l| l.contains("no step"));
    let after = started.elapsed();
    child.kill().unwrap();
    child.wait().unwrap();
    let reported = "world: no step for 10 s, it was at a command; the server ends after 60 s";
    assert_eq!(line.as_deref(), Some(reported));
    assert!(after > RUNS + Duration::from_secs(9), "after {after:?}");
}

#[test]
#[ignore = "a child process of a_server_whose_world_hangs_says_so"]
fn the_server_whose_world_hangs() {
    if std::env::var_os(CHILD).is_some() {
        let (server, _) = server(1, HANDSHAKE, GATEWAY_IDLE);
        thread::sleep(RUNS);
        thread::spawn(move || server.act(|_| hang()));
        thread::sleep(Duration::from_secs(17));
    }
}

/// Without its world a server would keep its clients waiting for nothing.
#[test]
fn a_panic_in_the_world_ends_the_server() {
    assert!(!end_of("the_server_that_panics").success());
}

#[test]
#[ignore = "a child process of a_panic_in_the_world_ends_the_server"]
fn the_server_that_panics() {
    if std::env::var_os(CHILD).is_some() {
        end_on_panic();
        let (server, _) = faulty(no_space);
        server.act(|_| -> () { panic!("a mistake") });
        thread::sleep(Duration::from_secs(5));
    }
}
