//! The server on sockets.
//!
//! One simulation thread owns the world and steps it every 1/30 s; between
//! steps it applies what the connections hand it, and after them it gives each
//! connection the frames the world queued. A step comes when it is due,
//! however much the connections hand over, and one that hands over more than
//! the world takes is cut off ([`INBOUND`]). An agent connection has a thread
//! that reads it and, once its handshake is done, one that writes it; a
//! gateway connection has one thread, because each gateway request is answered
//! at once. Std threads rather than an async runtime (studio decision 0009,
//! addendum): the world and the gateway are synchronous, and the transport is
//! sans-IO, so a later switch stays inside this module.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use bytes::Bytes;

use crate::gateway::{Gateway, GatewayConnection, Shard};
use crate::outbox::Frame;
use crate::store::{self, AccountId, Changes, Character, Storage, Store};
use crate::tick::STEP;
use crate::transport::{frame, Broken, TooLong, Transport};
use crate::world::{Event, SessionId, World};

/// The handshake is two round trips without user input: twice the 5 s our own
/// client allows a handshake frame in flight (`client/src/net/handshake.rs`).
pub const HANDSHAKE: Duration = Duration::from_secs(10);

/// An agent connection that sent nothing for this long is gone, as on the
/// original server [F OpenVSRO, e404152d5]. A shorter time would end slow
/// clients too: our own was silent for 55 s in the game on a machine that
/// stalled, and the vSRO server kept it [V capture, peer vSRO]. The original
/// client was never silent for more than 7 s (3.2 h, 46 joins)
/// [V capture, original client].
pub const AGENT_IDLE: Duration = Duration::from_secs(60);

/// Frames of one connection that may wait for the world; the next one cuts the
/// connection off. The original client sent at most 5 within a second and 24
/// within a minute (3.2 h on the agent) [V capture, original client]. What a
/// network that stood still delivers at once stays far below, since the
/// connection is gone after [`AGENT_IDLE`].
pub const INBOUND: usize = 256;

/// Batches of frames the thread that writes a connection may have in hand: the
/// one it is writing and the next. The frames after them wait in the session's
/// outbox, whose bound cuts off a client that does not read
/// ([`crate::outbox`]).
const WRITING: usize = 2;

/// The time the connections still get before each step while the world is
/// late, a quarter of a step [S]. A world whose steps take longer than their
/// time would otherwise not hear its clients any more.
const LATE_SHARE: Duration = Duration::from_millis(8);

/// On the title screen the original client asks the gateway for the patch
/// state and the shard list every 5 s [V capture, original client]; a gateway
/// connection silent for six of those periods is gone.
pub const GATEWAY_IDLE: Duration = Duration::from_secs(30);

pub struct Config {
    /// What the gateway tells clients. Its capacity also caps the connections
    /// each listener holds at once, since every one binds threads. It
    /// announces its own agent address; an agent port of 0 announces the port
    /// the agent listener got.
    pub gateway: Gateway,
    pub gateway_listen: SocketAddr,
    pub agent_listen: SocketAddr,
    pub handshake: Duration,
    /// How long a client may send nothing, or take nothing of what it is sent,
    /// before its connection is closed.
    pub gateway_idle: Duration,
    pub agent_idle: Duration,
}

/// The connection a [`Notice`] is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    /// `gateway` or `agent`.
    pub listener: &'static str,
    pub address: Option<SocketAddr>,
    /// The sequence and CRC seeds its handshake drew.
    pub seeds: (u32, u32),
}

/// What the connection threads report besides the world: the seeds of every
/// handshake, and why a connection ended when the server ended it or the
/// client left before the handshake was done. The seeds go with both, since
/// a client that stamps the security bytes differently from the original
/// fails for some seeds only (measured 2026-11-14 on a proxy that lacks the
/// original's substitute for a zero seed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The opening 0x5000 is out.
    Opened(Peer),
    Ended {
        peer: Peer,
        /// Whether the handshake was done.
        established: bool,
        why: Why,
    },
}

/// Why a connection ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The client closed before the handshake was done.
    Closed,
    /// The client sent nothing in time, or took nothing: the handshake's
    /// deadline, or the listener's idle time.
    Deadline,
    /// The socket failed.
    Socket(io::ErrorKind),
    /// The client's bytes did not check.
    Broken(Broken),
    /// More of its frames waited for the world than may ([`INBOUND`]).
    Flooded,
}

type Notify = dyn Fn(Notice) + Send + Sync;

/// A started server: where it listens, and a way to ask its world.
pub struct Running {
    pub gateway: SocketAddr,
    pub agent: SocketAddr,
    commands: Sender<Command>,
}

impl Running {
    /// `ask`'s answer about the world, computed on the simulation thread
    /// between two commands; `None` once the simulation has stopped.
    pub fn query<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&World) -> T + Send + 'static,
    ) -> Option<T> {
        self.act(move |world| ask(world))
    }

    /// [`Self::query`] for a change of the world, such as an admin grant;
    /// what it sends leaves with the frames of that turn.
    pub fn act<T: Send + 'static>(
        &self,
        change: impl FnOnce(&mut World) -> T + Send + 'static,
    ) -> Option<T> {
        let (reply, answer) = mpsc::channel();
        let change = move |world: &mut World| {
            let _ = reply.send(change(world));
        };
        self.commands.send(Command::Query(Box::new(change))).ok()?;
        answer.recv().ok()
    }
}

/// Binds both listeners and starts the simulation thread. `report` hears
/// every world event, on that thread; `notice` hears the connections, on
/// theirs.
pub fn start(
    mut config: Config,
    world: World,
    store: Arc<dyn Store + Send + Sync>,
    report: impl FnMut(&World, &Event) + Send + 'static,
    notice: impl Fn(Notice) + Send + Sync + 'static,
) -> io::Result<Running> {
    let gateway_listener = TcpListener::bind(config.gateway_listen)?;
    let agent_listener = TcpListener::bind(config.agent_listen)?;
    let (commands, inbox) = mpsc::channel();
    let running = Running {
        gateway: gateway_listener.local_addr()?,
        agent: agent_listener.local_addr()?,
        commands: commands.clone(),
    };
    if config.gateway.agent_port == 0 {
        config.gateway.agent_port = running.agent.port();
    }
    let cap = usize::from(config.gateway.capacity);
    let commits = store_writer(store.clone());
    thread::spawn(move || simulate(world, inbox, commits, report));

    let agent_commands = commands.clone();
    let agent_idle = config.agent_idle;
    let handshake = config.handshake;
    let notice: Arc<Notify> = Arc::new(notice);
    let agent_notice = notice.clone();
    thread::spawn(move || {
        listen(agent_listener, cap, move |stream| {
            serve_agent(
                stream,
                &agent_commands,
                handshake,
                agent_idle,
                &*agent_notice,
            )
        })
    });
    let gateway = Arc::new(config.gateway);
    let idle = config.gateway_idle;
    thread::spawn(move || {
        listen(gateway_listener, cap, move |stream| {
            let shard = Link {
                store: store.clone(),
                commands: commands.clone(),
            };
            serve_gateway(stream, &gateway, shard, handshake, idle, &*notice)
        })
    });
    Ok(running)
}

/// What a connection hands the simulation thread.
enum Command {
    Connect {
        connection: Connection,
        reply: Sender<SessionId>,
    },
    Receive {
        session: SessionId,
        opcode: u16,
        body: Bytes,
        /// Dropped when the world has taken the frame: the connection's thread
        /// counts its waiting frames by the clones there are.
        waiting: Arc<()>,
    },
    Disconnect(SessionId),
    Online(Sender<usize>),
    Admit {
        account: AccountId,
        username: String,
        characters: Vec<Character>,
        storage: Storage,
        reply: Sender<Option<u32>>,
    },
    Query(Box<dyn FnOnce(&mut World) + Send>),
}

/// What the simulation thread has of an agent connection.
struct Connection {
    stream: Arc<TcpStream>,
    /// To the thread that writes: wire bytes, each with a clone of `writing`
    /// that is dropped once they are written.
    writer: Sender<(Vec<u8>, Arc<()>)>,
    writing: Arc<()>,
}

impl Connection {
    fn write(&self, frames: Vec<Frame>) -> Result<(), TooLong> {
        let mut wire = Vec::new();
        for f in &frames {
            wire.extend(frame(f.opcode, &f.body)?);
        }
        if !wire.is_empty() {
            // A writer that is gone has a reader that reports the disconnect.
            let _ = self.writer.send((wire, self.writing.clone()));
        }
        Ok(())
    }
}

/// Gives the thread that writes `connection` what the world queued for it. The
/// event of a frame that does not go out cuts the connection off.
fn hand_over(world: &mut World, session: SessionId, connection: &Connection) {
    let frames = world.take_frames(session);
    if let Err(TooLong { opcode, len }) = connection.write(frames) {
        world.report(Event::TooLong {
            session,
            opcode,
            len,
        });
    }
}

/// The storage thread: writes what the world commits, in order, so the
/// simulation never waits for the store. A failed write is logged; the
/// world goes on.
fn store_writer(store: Arc<dyn Store + Send + Sync>) -> Sender<Changes> {
    let (commits, queue) = mpsc::channel::<Changes>();
    thread::spawn(move || {
        for changes in queue {
            if let Err(e) = store.commit(&changes) {
                eprintln!("store: a commit failed: {e}");
            }
        }
    });
    commits
}

fn simulate(
    mut world: World,
    inbox: Receiver<Command>,
    commits: Sender<Changes>,
    mut report: impl FnMut(&World, &Event),
) {
    let mut connections: HashMap<SessionId, Connection> = HashMap::new();
    let mut due = Instant::now() + STEP;
    loop {
        let now = Instant::now();
        let until = if now < due { due } else { now + LATE_SHARE };
        match inbox.recv_timeout(due.saturating_duration_since(now)) {
            Ok(command) => {
                apply(&mut world, &mut connections, command);
                while Instant::now() < until {
                    let Ok(command) = inbox.try_recv() else { break };
                    apply(&mut world, &mut connections, command);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if Instant::now() >= due {
            world.step();
            due += STEP;
        }
        for (session, connection) in &connections {
            // One of the clones is the connection's own.
            if Arc::strong_count(&connection.writing) <= WRITING {
                hand_over(&mut world, *session, connection);
            }
        }
        for changes in world.take_commits() {
            let _ = commits.send(changes);
        }
        for event in world.take_events() {
            match event {
                // The last frames go out, however much the writing thread has
                // in hand; it closes the socket after them.
                Event::Closed(session) => {
                    if let Some(connection) = connections.remove(&session) {
                        hand_over(&mut world, session, &connection);
                    }
                }
                // Nothing more goes out. The writing thread of a client that
                // does not read is stuck, and only closing the socket frees it.
                Event::Overflowed(session) | Event::TooLong { session, .. } => {
                    if let Some(connection) = connections.remove(&session) {
                        let _ = connection.stream.shutdown(Shutdown::Both);
                    }
                }
                _ => {}
            }
            report(&world, &event);
        }
    }
}

fn apply(world: &mut World, connections: &mut HashMap<SessionId, Connection>, command: Command) {
    match command {
        Command::Connect { connection, reply } => {
            let session = world.connect();
            connections.insert(session, connection);
            let _ = reply.send(session);
        }
        Command::Receive {
            session,
            opcode,
            body,
            waiting,
        } => {
            world.receive(session, opcode, body);
            drop(waiting);
        }
        Command::Disconnect(session) => {
            world.disconnect(session);
            connections.remove(&session);
        }
        Command::Online(reply) => {
            let _ = reply.send(world.online());
        }
        Command::Admit {
            account,
            username,
            characters,
            storage,
            reply,
        } => {
            let _ = reply.send(world.admit(account, &username, characters, storage));
        }
        Command::Query(ask) => ask(world),
    }
}

/// Serves connections while fewer than `cap` are open; one beyond that is
/// closed at once.
fn listen(listener: TcpListener, cap: usize, serve: impl Fn(TcpStream) + Send + Sync + 'static) {
    let serve = Arc::new(serve);
    let open = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if open.fetch_add(1, Ordering::SeqCst) >= cap {
            open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (serve, open) = (serve.clone(), open.clone());
        thread::spawn(move || {
            serve(stream);
            open.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

/// The handshake on this thread, then the world session: frames go to the
/// simulation thread, and a second thread writes what it hands back.
fn serve_agent(
    stream: TcpStream,
    commands: &Sender<Command>,
    handshake: Duration,
    idle: Duration,
    notice: &Notify,
) {
    let started = Instant::now();
    let (mut transport, opening) = Transport::open();
    let peer = Peer {
        listener: "agent",
        address: stream.peer_addr().ok(),
        seeds: transport.seeds(),
    };
    let stream = Arc::new(stream);
    let mut socket = &*stream;
    let mut session = None;
    let mut buf = [0u8; 4096];
    // The limit holds for every write to the socket, on the writing thread too.
    if stream.set_write_timeout(Some(idle)).is_err() || socket.write_all(&opening).is_err() {
        return;
    }
    notice(Notice::Opened(peer.clone()));
    let waiting = Arc::new(());
    let why = 'reading: loop {
        let limit = match session {
            Some(_) => idle,
            None => left(started, handshake),
        };
        let read = stream
            .set_read_timeout(Some(limit))
            .and_then(|_| socket.read(&mut buf));
        let n = match read {
            Ok(n @ 1..) => n,
            ended => break socket_end(&ended, &transport),
        };
        let inbound = match transport.receive(&buf[..n]) {
            Ok(inbound) => inbound,
            Err(broken) => break Some(Why::Broken(broken)),
        };
        if let Err(e) = socket.write_all(&inbound.reply) {
            break socket_end(&Err(e), &transport);
        }
        if session.is_none() && transport.established() {
            session = connect(commands, &stream);
        }
        let Some(session) = session else { continue };
        for (opcode, body) in inbound.frames {
            // This thread's own handle is one of the clones.
            if Arc::strong_count(&waiting) > INBOUND {
                break 'reading Some(Why::Flooded);
            }
            let _ = commands.send(Command::Receive {
                session,
                opcode,
                body,
                waiting: waiting.clone(),
            });
        }
    };
    notice_end(notice, peer, &transport, why);
    if let Some(session) = session {
        let _ = commands.send(Command::Disconnect(session));
    }
    // The client is cut off now, not only once the world has taken the
    // disconnect and the writing thread ends.
    let _ = stream.shutdown(Shutdown::Both);
}

/// A world session for the connection, and the thread that writes it.
fn connect(commands: &Sender<Command>, stream: &Arc<TcpStream>) -> Option<SessionId> {
    let (writer, wire) = mpsc::channel::<(Vec<u8>, Arc<()>)>();
    let connection = Connection {
        stream: stream.clone(),
        writer,
        writing: Arc::new(()),
    };
    let (reply, session) = mpsc::channel();
    commands.send(Command::Connect { connection, reply }).ok()?;
    let session = session.recv().ok()?;
    let stream = stream.clone();
    thread::spawn(move || {
        for (bytes, _writing) in wire {
            if (&*stream).write_all(&bytes).is_err() {
                break;
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
    });
    Some(session)
}

fn serve_gateway(
    mut stream: TcpStream,
    gateway: &Gateway,
    mut shard: Link,
    handshake: Duration,
    idle: Duration,
    notice: &Notify,
) {
    let started = Instant::now();
    let (mut transport, opening) = Transport::open();
    let peer = Peer {
        listener: "gateway",
        address: stream.peer_addr().ok(),
        seeds: transport.seeds(),
    };
    let mut connection = GatewayConnection::open();
    let mut buf = [0u8; 4096];
    if stream.set_write_timeout(Some(idle)).is_err() || stream.write_all(&opening).is_err() {
        return;
    }
    notice(Notice::Opened(peer.clone()));
    let why = 'serving: loop {
        let limit = match transport.established() {
            true => idle,
            false => left(started, handshake),
        };
        let read = stream
            .set_read_timeout(Some(limit))
            .and_then(|_| stream.read(&mut buf));
        let n = match read {
            Ok(n @ 1..) => n,
            ended => break socket_end(&ended, &transport),
        };
        let inbound = match transport.receive(&buf[..n]) {
            Ok(inbound) => inbound,
            Err(broken) => break Some(Why::Broken(broken)),
        };
        let mut wire = inbound.reply;
        for (opcode, body) in inbound.frames {
            match connection.receive(gateway, &mut shard, opcode, body) {
                Ok(Some(answer)) => match frame(answer.opcode, &answer.body) {
                    Ok(bytes) => wire.extend(bytes),
                    Err(TooLong { .. }) => break 'serving None,
                },
                Ok(None) => {}
                Err(_) => break,
            }
            if connection.closed() {
                break;
            }
        }
        if let Err(e) = stream.write_all(&wire) {
            break socket_end(&Err(e), &transport);
        }
        if connection.closed() {
            break None;
        }
    };
    notice_end(notice, peer, &transport, why);
}

/// Why a read that brought nothing or a write that failed ends the connection,
/// if the end is worth a notice: a client may always close an established
/// connection.
fn socket_end(result: &io::Result<usize>, transport: &Transport) -> Option<Why> {
    match result {
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            Some(Why::Deadline)
        }
        _ if transport.established() => None,
        Ok(_) => Some(Why::Closed),
        Err(e) => Some(Why::Socket(e.kind())),
    }
}

fn notice_end(notice: &Notify, peer: Peer, transport: &Transport, why: Option<Why>) {
    if let Some(why) = why {
        let established = transport.established();
        notice(Notice::Ended {
            peer,
            established,
            why,
        });
    }
}

/// What is left of `limit` since `started`; never zero, which a socket would
/// take as no timeout.
fn left(started: Instant, limit: Duration) -> Duration {
    limit
        .saturating_sub(started.elapsed())
        .max(Duration::from_millis(1))
}

/// The gateway's shard in the server: the password is checked here, on the
/// gateway connection's thread; the rest is asked of the simulation thread.
struct Link {
    store: Arc<dyn Store + Send + Sync>,
    commands: Sender<Command>,
}

impl Link {
    fn ask<T>(&self, command: impl FnOnce(Sender<T>) -> Command) -> Option<T> {
        let (reply, answer) = mpsc::channel();
        self.commands.send(command(reply)).ok()?;
        answer.recv().ok()
    }
}

impl Shard for Link {
    fn login(&mut self, username: &str, password: &str) -> Option<AccountId> {
        store::login(self.store.as_ref(), username, password)
    }

    fn online(&mut self) -> usize {
        self.ask(Command::Online).unwrap_or(0)
    }

    /// The account's characters and storage are read here, on the gateway's
    /// thread, so the simulation never waits for the store.
    fn admit(&mut self, account: AccountId, username: &str) -> Option<u32> {
        let username = username.to_owned();
        let characters = self.store.characters(account);
        let storage = self.store.storage(account);
        self.ask(|reply| Command::Admit {
            account,
            username,
            characters,
            storage,
            reply,
        })
        .flatten()
    }
}
