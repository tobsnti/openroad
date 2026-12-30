//! The server on sockets.
//!
//! One simulation thread owns the world and steps it every 1/30 s; between
//! steps it applies what the connections hand it, and after them it gives each
//! connection the frames the world queued. A step comes when it is due,
//! however much the connections hand over, and one that hands over more than
//! the world takes is cut off ([`INBOUND`]). The storage thread owns the store
//! and does the world's orders ([`crate::persist`]). An agent connection has a
//! thread that reads it and, once its handshake is done, one that writes it; a
//! gateway connection has one thread, because each gateway request is answered
//! at once. Std threads rather than an async runtime (studio decision 0009,
//! addendum): the world and the gateway are synchronous, and the transport is
//! sans-IO, so a later switch stays inside this module.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::iter;
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use bytes::Bytes;

use crate::busy::Busy;
use crate::gateway::{Gateway, GatewayConnection, Shard};
use crate::outbox::Frame;
use crate::persist::{self, ask_account, Order};
use crate::store::{verify, AccountId};
use crate::tick::STEP;
use crate::transport::{frame, Broken, TooLong, Transport};
use crate::world::{Event, NotAdmitted, SessionId, World};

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

/// Connections one address may have on a listener, so that it cannot take all
/// the places [S]: four full parties of eight behind one line, twice, because a
/// line that broke leaves its old connections behind until [`AGENT_IDLE`] has
/// passed. The original server counts the users of an address instead, without
/// a limit unless one is set, and never for an internet café
/// [F OpenVSRO, e404152d5].
pub const PER_ADDRESS: usize = 64;

/// How long a listener waits after the machine had no file descriptor or no
/// thread for a connection [S]. Tried again at once it would most likely fail
/// again, so without a pause it would do nothing but fail and log it.
const ACCEPT_PAUSE: Duration = Duration::from_secs(1);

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
    /// How many connections one address may have on each listener. All clients
    /// of a relay come from its address.
    pub per_address: usize,
    /// Every how many seconds stderr gets a line about what the steps take
    /// ([`crate::busy`]); never unless set.
    pub step_times: Option<u32>,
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

    /// The account that `username` names.
    pub fn account(&self, username: &str) -> Option<AccountId> {
        let (question, answer) = ask_account(username);
        self.act(|world| world.ask(question))?;
        let (account, _) = answer.recv().ok()??;
        Some(account)
    }
}

/// The threads a server cannot be without, by their names.
const WORLD: &str = "world";
const STORE: &str = "store";

/// From now on a panic of the world or of its store ends the process, once it
/// is reported: without them the server would keep its clients waiting for
/// nothing. A connection's thread takes only its connection with it.
pub fn end_on_panic() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        report(panic);
        if matches!(thread::current().name(), Some(WORLD | STORE)) {
            std::process::abort();
        }
    }));
}

fn named(thread: &str) -> thread::Builder {
    thread::Builder::new().name(thread.to_owned())
}

/// Binds both listeners and starts the simulation thread and the storage
/// thread, which takes the world's store. `report` hears every world event, on
/// the simulation thread; `notice` hears the connections, on theirs. A store
/// that fails ends the process ([`persist::stop`]).
pub fn start(
    mut config: Config,
    mut world: World,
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
    let per_address = config.per_address;
    let store = world.take_store();
    let (orders, queue) = mpsc::sync_channel(persist::QUEUE);
    let answers = commands.clone();
    named(STORE).spawn(move || {
        let answer = |answer| {
            let _ = answers.send(Command::Query(answer));
        };
        if let Err(why) = persist::serve(&*store, queue, answer) {
            persist::stop(&why);
        }
    })?;
    let world_orders = orders.clone();
    let busy = config
        .step_times
        .map(|every| Busy::new(every, Instant::now()));
    named(WORLD).spawn(move || simulate(world, inbox, world_orders, report, busy))?;

    let agent_commands = commands.clone();
    let agent_idle = config.agent_idle;
    let handshake = config.handshake;
    let notice: Arc<Notify> = Arc::new(notice);
    let agent_notice = notice.clone();
    thread::spawn(move || {
        let incoming = iter::repeat_with(|| agent_listener.accept());
        listen(incoming, cap, per_address, move |stream| {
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
        let incoming = iter::repeat_with(|| gateway_listener.accept());
        listen(incoming, cap, per_address, move |stream| {
            let shard = Link {
                orders: orders.clone(),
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
        reply: Sender<Result<u32, NotAdmitted>>,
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

/// Gives the thread that writes `connection` what the world queued for it, and says how
/// many frames that were. The event of a frame that does not go out cuts the connection
/// off.
fn hand_over(world: &mut World, session: SessionId, connection: &Connection) -> usize {
    let frames = world.take_frames(session);
    let count = frames.len();
    if let Err(TooLong { opcode, len }) = connection.write(frames) {
        world.report(Event::TooLong {
            session,
            opcode,
            len,
        });
    }
    count
}

fn simulate(
    mut world: World,
    inbox: Receiver<Command>,
    orders: SyncSender<Order>,
    mut report: impl FnMut(&World, &Event),
    mut busy: Option<Busy>,
) {
    let mut connections: HashMap<SessionId, Connection> = HashMap::new();
    let mut due = Instant::now() + STEP;
    loop {
        let now = Instant::now();
        let until = if now < due { due } else { now + LATE_SHARE };
        let command = inbox.recv_timeout(due.saturating_duration_since(now));
        if let Some(busy) = &mut busy {
            busy.waited += now.elapsed();
        }
        match command {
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
        let started = Instant::now();
        if started >= due {
            world.step();
            due += STEP;
            let line = busy
                .as_mut()
                .and_then(|b| b.stepped(started, Instant::now(), &world));
            if let Some(line) = line {
                eprintln!("{line}");
            }
        }
        for session in world.waiting() {
            let connection = connections.get(&session);
            // One of the clones is the connection's own.
            let takes_more = |c: &&Connection| Arc::strong_count(&c.writing) <= WRITING;
            if let Some(connection) = connection.filter(takes_more) {
                let frames = hand_over(&mut world, session, connection);
                if let Some(busy) = &mut busy {
                    busy.frames += frames;
                }
            }
        }
        for order in world.take_orders() {
            if let Err(why) = persist::enqueue(&orders, order, persist::PATIENCE) {
                persist::stop(&why);
            }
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
            world.hang_up(session);
            connections.remove(&session);
        }
        Command::Online(reply) => {
            let _ = reply.send(world.online());
        }
        Command::Admit {
            account,
            username,
            reply,
        } => {
            let _ = reply.send(world.admit(account, &username));
        }
        Command::Query(ask) => world.act(ask),
    }
}

/// Serves connections while fewer than `cap` are open, and fewer than
/// `per_address` of the client's address; one beyond that is closed at once.
/// The address comes with the connection: the socket of a client that has left
/// already cannot name it any more.
fn listen(
    incoming: impl Iterator<Item = io::Result<(TcpStream, SocketAddr)>>,
    cap: usize,
    per_address: usize,
    serve: impl Fn(TcpStream) + Send + Sync + 'static,
) {
    let serve = Arc::new(serve);
    // Every open connection holds a clone of `places` and one of its address's,
    // which its thread drops however it ends, by a panic too.
    let places = Arc::new(());
    let mut addresses: HashMap<IpAddr, Arc<()>> = HashMap::new();
    for connection in incoming {
        let taken = connection.and_then(|(stream, client)| {
            addresses.retain(|_, held| Arc::strong_count(held) > 1);
            let held = addresses.entry(client.ip()).or_default();
            // One of the clones is the map's own.
            let open = Arc::strong_count(held) - 1;
            if Arc::strong_count(&places) > cap {
                eprintln!("{client} turned away: a listener holds {cap} connections at most");
                return Ok(());
            }
            if open >= per_address {
                return Ok(());
            }
            if open + 1 == per_address {
                let address = client.ip();
                eprintln!("{address} has {per_address} connections, as many as an address may");
            }
            let (serve, place) = (serve.clone(), (places.clone(), held.clone()));
            let serving = move || {
                serve(stream);
                drop(place);
            };
            thread::Builder::new().spawn(serving).map(drop)
        });
        match taken {
            Ok(()) => {}
            // That client left before its turn; the next one may be there.
            Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => {}
            Err(e) => {
                eprintln!("a listener could not take a connection: {e}");
                thread::sleep(ACCEPT_PAUSE);
            }
        }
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
    let mut session: Option<Session> = None;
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
            if session.is_none() {
                break None;
            }
        }
        let Some(session) = &session else { continue };
        for (opcode, body) in inbound.frames {
            // This thread's own handle is one of the clones.
            if Arc::strong_count(&waiting) > INBOUND {
                break 'reading Some(Why::Flooded);
            }
            let _ = commands.send(Command::Receive {
                session: session.id,
                opcode,
                body,
                waiting: waiting.clone(),
            });
        }
    };
    notice_end(notice, peer, &transport, why);
}

/// A connection's session in the world. It ends with the connection's thread,
/// however that ends, by a panic too: the world hears that the client is gone.
struct Session<'a> {
    id: SessionId,
    stream: &'a TcpStream,
    commands: &'a Sender<Command>,
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Disconnect(self.id));
        // The client is cut off now, not only once the world has taken the
        // disconnect and the writing thread ends.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// A world session for the connection, and the thread that writes it.
fn connect<'a>(commands: &'a Sender<Command>, stream: &'a Arc<TcpStream>) -> Option<Session<'a>> {
    let (writer, wire) = mpsc::channel::<(Vec<u8>, Arc<()>)>();
    let connection = Connection {
        stream: stream.clone(),
        writer,
        writing: Arc::new(()),
    };
    let writing = stream.clone();
    let write = move || {
        for (bytes, _writing) in wire {
            if (&*writing).write_all(&bytes).is_err() {
                break;
            }
        }
        let _ = writing.shutdown(Shutdown::Both);
    };
    thread::Builder::new().spawn(write).ok()?;
    let (reply, id) = mpsc::channel();
    commands.send(Command::Connect { connection, reply }).ok()?;
    Some(Session {
        id: id.recv().ok()?,
        stream,
        commands,
    })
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
/// gateway connection's thread; the account is asked of the storage thread and
/// the rest of the simulation thread.
struct Link {
    orders: SyncSender<Order>,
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
        let (question, answer) = ask_account(username);
        self.orders.send(Order::Ask(question)).ok()?;
        verify(answer.recv().ok()?, password)
    }

    fn online(&mut self) -> usize {
        self.ask(Command::Online).unwrap_or(0)
    }

    fn admit(&mut self, account: AccountId, username: &str) -> Result<u32, NotAdmitted> {
        let username = username.to_owned();
        let admitted = self.ask(|reply| Command::Admit {
            account,
            username,
            reply,
        });
        admitted.unwrap_or(Err(NotAdmitted::Connected))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A listener that fails waits before it tries again. A client that left
    /// before its turn is no such failure, or anybody could hold a listener up.
    #[test]
    fn a_listener_that_fails_waits() {
        let failing = |kind: io::ErrorKind| {
            let started = Instant::now();
            listen([Err(kind.into())].into_iter(), 1, 1, |_| {});
            started.elapsed()
        };
        assert!(failing(io::ErrorKind::ConnectionAborted) < ACCEPT_PAUSE);
        assert!(failing(io::ErrorKind::Other) >= ACCEPT_PAUSE);
    }

    /// An address that has its connections leaves the other places to others.
    #[test]
    fn one_address_does_not_take_all_the_places() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let from = |address: [u8; 4]| {
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (stream, _) = listener.accept().unwrap();
            (client, Ok((stream, SocketAddr::from((address, 0)))))
        };
        let (one, other) = ([192, 0, 2, 1], [192, 0, 2, 2]);
        let (clients, incoming): (Vec<_>, Vec<_>) =
            [one, one, one, other].map(from).into_iter().unzip();
        listen(incoming.into_iter(), 10, 2, |mut stream| {
            stream.write_all(&[1]).unwrap();
            // Until the client leaves.
            let _ = stream.read(&mut [0]);
        });
        let served = |mut client: &TcpStream| client.read(&mut [0]).unwrap() > 0;
        let served: Vec<bool> = clients.iter().map(served).collect();
        assert_eq!(served, [true, true, false, true]);
    }
}
