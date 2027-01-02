//! The server on sockets.
//!
//! One simulation thread owns the world and steps it every 1/30 s; between
//! steps it applies what the connections hand it, and after them it gives each
//! connection the frames the world queued. A step comes when it is due,
//! however much the connections hand over, and one that hands over more than
//! the world takes is cut off ([`INBOUND`]), as is one that sends more than any
//! player ([`crate::budget`]). The storage thread owns the store and does the
//! world's orders ([`crate::persist`]).
//!
//! A connection is a task on tokio's threads, of which there is one for each
//! core, however many connections there are (ADR 0020). A task may wait for its
//! socket, a time and the world's frames, but never hold its thread. So a login
//! at the gateway, which waits for the store and the hash of the password, has
//! a thread of its own while it is answered ([`LOGINS`]). tokio stays in this
//! module: the world and the gateway are synchronous.
//!
//! A watchdog ends the process when the world hangs ([`crate::watchdog`]).

use std::collections::HashMap;
use std::future::{poll_fn, Future};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};
use std::{thread, vec};

use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{ReadHalf, WriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{oneshot, Notify};
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};

use crate::budget::Budget;
use crate::busy::Busy;
use crate::gateway::{Gateway, GatewayConnection, Shard, LOGIN};
use crate::outbox::Frame;
use crate::output::say;
use crate::persist::{self, ask_account, Order};
use crate::store::{verify, AccountId};
use crate::tick::STEP;
use crate::transport::{frame, Broken, TooLong, Transport};
use crate::watchdog::{watch, At, Pulse, LOOK};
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

/// Batches of frames that may wait for a connection beside the one it writes.
/// It is given the next while none waits; the frames after that one stay in the
/// session's queue, whose bound cuts off a client that does not read
/// ([`crate::outbox`]). The second place is for the last frames of a session
/// the world closes, which go out however far behind the client is.
const BATCHES: usize = 2;

/// Logins the gateway answers at once [S]; the others wait. The hash of a
/// password takes a core for some tens of milliseconds and 19 MiB (argon2id),
/// and after a restart everybody comes back at the same time.
const LOGINS: usize = 4;

/// The time the connections still get before each step while the world is
/// late, a quarter of a step [S]. A world whose steps take longer than their
/// time would otherwise not hear its clients any more.
const LATE_SHARE: Duration = Duration::from_millis(8);

/// The world makes up for the steps it missed as fast as it can, but only for
/// those of this time, as the original's does [F OpenVSRO, e404152d5]. It never
/// takes the others. Or its players would see it race, for minutes when a
/// Windows machine wakes up in the morning.
const MADE_UP: Duration = Duration::from_secs(1);

/// Connections one address may have on a listener, so that it cannot take all
/// the places [S]: four full parties of eight behind one line, twice, because a
/// line that broke leaves its old connections behind until [`AGENT_IDLE`] has
/// passed. The original server counts the users of an address instead, without
/// a limit unless one is set, and never for an internet café
/// [F OpenVSRO, e404152d5].
pub const PER_ADDRESS: usize = 64;

/// How long a listener waits after the machine had no file descriptor for a
/// connection [S]. Tried again at once it would most likely fail
/// again, so without a pause it would do nothing but fail and log it.
const ACCEPT_PAUSE: Duration = Duration::from_secs(1);

/// On the title screen the original client asks the gateway for the patch
/// state and the shard list every 5 s [V capture, original client]; a gateway
/// connection silent for six of those periods is gone.
pub const GATEWAY_IDLE: Duration = Duration::from_secs(30);

pub struct Config {
    /// What the gateway tells clients. Its capacity also caps the connections
    /// each listener holds at once. It announces its own agent address; an agent
    /// port of 0 announces the port the agent listener got.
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

/// What the connections report besides the world: the seeds of every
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
    /// It sent more than it may ([`crate::budget`]), or more of its frames
    /// waited for the world ([`INBOUND`]).
    Flooded,
}

type OnNotice = dyn Fn(Notice) + Send + Sync;

/// A started server: where it listens, and a way to ask its world. Dropped, it
/// closes its listeners and their connections.
pub struct Running {
    pub gateway: SocketAddr,
    pub agent: SocketAddr,
    commands: Sender<Command>,
    _network: Runtime,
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
        act(&self.commands, change)
    }

    /// The account that `username` names.
    pub fn account(&self, username: &str) -> Option<AccountId> {
        let (question, answer) = ask_account(username);
        self.act(|world| world.ask(question))?;
        let (account, _) = answer.recv().ok()??;
        Some(account)
    }
}

fn act<T: Send + 'static>(
    commands: &Sender<Command>,
    change: impl FnOnce(&mut World) -> T + Send + 'static,
) -> Option<T> {
    let (reply, answer) = mpsc::channel();
    let change = move |world: &mut World| {
        let _ = reply.send(change(world));
    };
    commands.send(Command::Query(Box::new(change))).ok()?;
    answer.recv().ok()
}

/// The threads a server cannot be without, by their names.
const WORLD: &str = "world";
const STORE: &str = "store";

/// From now on a panic of the world or of its store ends the process, once it
/// is reported: without them the server would keep its clients waiting for
/// nothing. A connection takes only itself with it.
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

/// Binds both listeners and starts the simulation thread, its watchdog, the
/// storage thread, which takes the world's store, and the network's. `report` hears
/// every world event, on the simulation thread; `notice` hears the connections,
/// on the network's. A store that fails ends the process ([`persist::stop`]).
pub fn start(
    mut config: Config,
    mut world: World,
    report: impl FnMut(&World, &Event) + Send + 'static,
    notice: impl Fn(Notice) + Send + Sync + 'static,
) -> io::Result<Running> {
    let network = Builder::new_multi_thread()
        .thread_name("network")
        .max_blocking_threads(LOGINS)
        .enable_all()
        .build()?;
    let bind = |address: SocketAddr| network.block_on(TcpListener::bind(address));
    let gateway_listener = bind(config.gateway_listen)?;
    let agent_listener = bind(config.agent_listen)?;
    let (gateway, agent) = (gateway_listener.local_addr()?, agent_listener.local_addr()?);
    if config.gateway.agent_port == 0 {
        config.gateway.agent_port = agent.port();
    }
    let (commands, inbox) = mpsc::channel();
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
    let shard = Link {
        orders: orders.clone(),
        commands: commands.clone(),
        online: Arc::default(),
    };
    let online = shard.online.clone();
    let busy = config
        .step_times
        .map(|every| Busy::new(every, Instant::now()));
    let pulse = Arc::new(Pulse::default());
    let watched = Arc::downgrade(&pulse);
    named(WORLD).spawn(move || simulate(world, inbox, orders, &online, &pulse, report, busy))?;
    named("watchdog").spawn(move || watch(&watched, LOOK))?;

    let (cap, per_address) = (usize::from(config.gateway.capacity), config.per_address);
    let handshake = config.handshake;
    let notice: Arc<OnNotice> = Arc::new(notice);
    let serve_on = |listener: TcpListener, side: Side, idle: Duration| {
        let service = Arc::new(Service {
            side,
            handshake,
            idle,
            notice: notice.clone(),
        });
        network.spawn(async move {
            let serve = |stream| serve(stream, service.clone());
            listen(|| listener.accept(), cap, per_address, serve).await;
        });
    };
    let to_gateway = Side::Gateway(Arc::new(config.gateway), shard);
    serve_on(gateway_listener, to_gateway, config.gateway_idle);
    let to_agent = Side::Agent(commands.clone());
    serve_on(agent_listener, to_agent, config.agent_idle);
    Ok(Running {
        gateway,
        agent,
        commands,
        _network: network,
    })
}

/// What a connection hands the simulation thread.
enum Command {
    Connect {
        connection: Connection,
        reply: oneshot::Sender<SessionId>,
    },
    Receive {
        session: SessionId,
        opcode: u16,
        body: Bytes,
        /// Dropped when the world has taken the frame: the connection counts
        /// its waiting frames by the clones there are.
        waiting: Arc<()>,
    },
    Disconnect(SessionId),
    Query(Box<dyn FnOnce(&mut World) + Send>),
}

/// What the simulation thread has of an agent connection. Once it is dropped,
/// the connection writes what it was given and ends.
struct Connection {
    /// Wire bytes to write, [`BATCHES`] at most.
    batches: tokio::sync::mpsc::Sender<Vec<u8>>,
    /// Ends it at once.
    cut: Arc<Notify>,
}

impl Connection {
    /// Whether it has begun to write all it was given.
    fn takes_more(&self) -> bool {
        self.batches.capacity() == BATCHES
    }

    fn write(&self, frames: Vec<Frame>) -> Result<(), TooLong> {
        let mut wire = Vec::new();
        for f in &frames {
            wire.extend(frame(f.opcode, &f.body)?);
        }
        if !wire.is_empty() {
            // One that has ended has told the world, which hears of it soon.
            let _ = self.batches.try_send(wire);
        }
        Ok(())
    }
}

/// Gives `connection` what the world queued for it, and says how many frames that were.
/// The event of a frame that does not go out cuts the connection off.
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
    online: &AtomicUsize,
    pulse: &Pulse,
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
                apply(&mut world, &mut connections, pulse, command);
                while Instant::now() < until {
                    let Ok(command) = inbox.try_recv() else { break };
                    apply(&mut world, &mut connections, pulse, command);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let started = Instant::now();
        if started >= due {
            pulse.is_at(At::Step(None));
            world.step_in_parts(|part| pulse.is_at(At::Step(Some(part))));
            pulse.stepped(world.steps());
            online.store(world.online(), Ordering::Relaxed);
            due += STEP.max((started - due).saturating_sub(MADE_UP));
            let line = busy
                .as_mut()
                .and_then(|b| b.stepped(started, Instant::now(), &world));
            if let Some(line) = line {
                say(line);
            }
        }
        pulse.is_at(At::Turn);
        for session in world.waiting() {
            let connection = connections.get(&session);
            if let Some(connection) = connection.filter(|c| c.takes_more()) {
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
                // The last frames go out, however far behind the client is.
                Event::Closed(session) => {
                    if let Some(connection) = connections.remove(&session) {
                        hand_over(&mut world, session, &connection);
                    }
                }
                // Nothing more goes out: the client would not read it, or
                // would miss a frame.
                Event::Overflowed(session) | Event::TooLong { session, .. } => {
                    if let Some(connection) = connections.remove(&session) {
                        connection.cut.notify_one();
                    }
                }
                _ => {}
            }
            report(&world, &event);
        }
    }
}

fn apply(
    world: &mut World,
    connections: &mut HashMap<SessionId, Connection>,
    pulse: &Pulse,
    command: Command,
) {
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
            pulse.is_at(At::Frame(session, opcode));
            world.receive(session, opcode, body);
            drop(waiting);
        }
        Command::Disconnect(session) => {
            pulse.is_at(At::HangUp(session));
            world.hang_up(session);
            connections.remove(&session);
        }
        Command::Query(ask) => {
            pulse.is_at(At::Query);
            world.act(ask);
        }
    }
}

/// Serves what `accept` gives while fewer than `cap` connections are open, and
/// fewer than `per_address` of the client's address; one beyond that is closed
/// at once. The address comes with the connection: the socket of a client that
/// has left already cannot name it any more.
async fn listen<A, S>(
    mut accept: impl FnMut() -> A,
    cap: usize,
    per_address: usize,
    serve: impl Fn(TcpStream) -> S,
) where
    A: Future<Output = io::Result<(TcpStream, SocketAddr)>>,
    S: Future<Output = ()> + Send + 'static,
{
    // Every open connection holds a clone of `places` and one of its address's,
    // which its task drops however it ends, by a panic too.
    let places = Arc::new(());
    let mut addresses: HashMap<IpAddr, Arc<()>> = HashMap::new();
    loop {
        let (stream, client) = match accept().await {
            Ok(accepted) => accepted,
            Err(e) => match e.kind() {
                // That client left before its turn; the next one may be there. Windows has it as
                // a reset.
                io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset => continue,
                _ => {
                    say(format!("a listener could not take a connection: {e}"));
                    sleep(ACCEPT_PAUSE).await;
                    continue;
                }
            },
        };
        addresses.retain(|_, held| Arc::strong_count(held) > 1);
        let held = addresses.entry(client.ip()).or_default();
        // One of the clones is the map's own.
        let open = Arc::strong_count(held) - 1;
        if Arc::strong_count(&places) > cap {
            say(format!(
                "{client} turned away: a listener holds {cap} connections at most"
            ));
            continue;
        }
        if open >= per_address {
            continue;
        }
        if open + 1 == per_address {
            let address = client.ip();
            say(format!(
                "{address} has {per_address} connections, as many as an address may"
            ));
        }
        let place = (places.clone(), held.clone());
        let serving = serve(stream);
        tokio::spawn(async move {
            serving.await;
            drop(place);
        });
    }
}

/// What the connections of a listener have in common.
struct Service {
    side: Side,
    handshake: Duration,
    idle: Duration,
    notice: Arc<OnNotice>,
}

/// What answers their clients.
enum Side {
    Gateway(Arc<Gateway>, Link),
    Agent(Sender<Command>),
}

/// A connection, from the opening of its handshake to its end.
async fn serve(mut stream: TcpStream, service: Arc<Service>) {
    let (transport, opening) = Transport::open();
    let peer = Peer {
        listener: match service.side {
            Side::Gateway(..) => "gateway",
            Side::Agent(_) => "agent",
        },
        address: stream.peer_addr().ok(),
        seeds: transport.seeds(),
    };
    let idle = service.idle;
    let (socket, writes) = stream.split();
    let mut input = Input {
        socket,
        transport,
        frames: vec![].into_iter(),
        budget: Budget::new(Instant::now()),
        idle,
    };
    let mut output = Output {
        socket: writes,
        idle,
    };
    if output.write(&opening).await.is_err() {
        return;
    }
    (service.notice)(Notice::Opened(peer.clone()));
    let ended = talk(&mut input, &mut output, &service).await;
    let established = input.transport.established();
    match ended {
        Ok(()) => {}
        // A client may always leave an established connection.
        Err(Why::Closed | Why::Socket(_)) if established => {}
        Err(why) => (service.notice)(Notice::Ended {
            peer,
            established,
            why,
        }),
    }
}

/// The handshake and what the client came for, until one side has enough.
async fn talk(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    service: &Service,
) -> Result<(), Why> {
    let handshake = timeout(service.handshake, shake_hands(input, output));
    handshake.await.unwrap_or(Err(Why::Deadline))?;
    match &service.side {
        Side::Gateway(gateway, shard) => answer(input, output, gateway, shard).await,
        Side::Agent(commands) => play(input, output, commands).await,
    }
}

async fn shake_hands(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(), Why> {
    while !input.transport.established() {
        let reply = input.read().await?;
        output.write(&reply).await?;
    }
    Ok(())
}

/// A gateway connection after its handshake: every request is answered before
/// the next one is looked at.
async fn answer(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    gateway: &Arc<Gateway>,
    shard: &Link,
) -> Result<(), Why> {
    let mut connection = GatewayConnection::open();
    while !connection.closed() {
        let (opcode, body) = input.frame().await?;
        let (gateway, mut shard) = (gateway.clone(), shard.clone());
        let receive = move || {
            let answer = connection.receive(&gateway, &mut shard, opcode, body);
            (connection, answer)
        };
        let answered = match opcode {
            LOGIN => spawn_blocking(receive).await,
            _ => Ok(receive()),
        };
        // One that panics takes its connection with it.
        let Ok((back, answer)) = answered else {
            break;
        };
        connection = back;
        if let Ok(Some(answer)) = answer {
            let Ok(wire) = frame(answer.opcode, &answer.body) else {
                break;
            };
            output.write(&wire).await?;
        }
    }
    Ok(())
}

/// An agent connection after its handshake: a session in the world. Its frames
/// go to the simulation thread, and what comes back is written meanwhile.
async fn play(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    commands: &Sender<Command>,
) -> Result<(), Why> {
    let (batches, mut to_write) = tokio::sync::mpsc::channel(BATCHES);
    let cut = Arc::new(Notify::new());
    let connection = Connection {
        batches,
        cut: cut.clone(),
    };
    let (reply, id) = oneshot::channel();
    let _ = commands.send(Command::Connect { connection, reply });
    let Ok(id) = id.await else {
        // The world has stopped.
        return Ok(());
    };
    let session = Session { id, commands };
    let waiting = Arc::new(());
    let reading = async {
        loop {
            let (opcode, body) = input.frame().await?;
            // One of the clones is this task's own.
            if Arc::strong_count(&waiting) > INBOUND {
                return Err(Why::Flooded);
            }
            let _ = commands.send(Command::Receive {
                session: session.id,
                opcode,
                body,
                waiting: waiting.clone(),
            });
        }
    };
    let writing = async {
        while let Some(batch) = to_write.recv().await {
            output.write(&batch).await?;
        }
        // The world has closed the session, and its last frames are out.
        Ok(())
    };
    let cut_off = async {
        cut.notified().await;
        Ok(())
    };
    first(cut_off, first(writing, reading)).await
}

/// What the client sends. It may be silent for `idle`.
struct Input<'a> {
    socket: ReadHalf<'a>,
    transport: Transport,
    /// The frames that came with the last read and are still to be looked at.
    frames: vec::IntoIter<(u16, Bytes)>,
    budget: Budget,
    idle: Duration,
}

impl Input<'_> {
    /// The client's next frame after the handshake.
    async fn frame(&mut self) -> Result<(u16, Bytes), Why> {
        loop {
            if let Some((opcode, body)) = self.frames.next() {
                if !self.budget.allows(opcode, Instant::now()) {
                    return Err(Why::Flooded);
                }
                return Ok((opcode, body));
            }
            self.read().await?;
        }
    }

    /// Reads once, and gives the handshake's answer to it.
    async fn read(&mut self) -> Result<Vec<u8>, Why> {
        let mut buf = [0; 1024];
        let n = within(self.idle, self.socket.read(&mut buf)).await?;
        if n == 0 {
            return Err(Why::Closed);
        }
        let inbound = self.transport.receive(&buf[..n]).map_err(Why::Broken)?;
        self.frames = inbound.frames.into_iter();
        Ok(inbound.reply)
    }
}

/// What the client gets. It may take nothing for `idle`.
struct Output<'a> {
    socket: WriteHalf<'a>,
    idle: Duration,
}

impl Output<'_> {
    async fn write(&mut self, mut bytes: &[u8]) -> Result<(), Why> {
        while !bytes.is_empty() {
            let taken = within(self.idle, self.socket.write(bytes)).await?;
            bytes = &bytes[taken..];
        }
        Ok(())
    }
}

/// What the socket gives, for which it has `time`.
async fn within<T>(time: Duration, io: impl Future<Output = io::Result<T>>) -> Result<T, Why> {
    match timeout(time, io).await {
        Ok(given) => given.map_err(|e| Why::Socket(e.kind())),
        Err(_) => Err(Why::Deadline),
    }
}

/// What the first of the two to end gives. The other goes no further.
async fn first<T>(one: impl Future<Output = T>, other: impl Future<Output = T>) -> T {
    let (mut one, mut other) = (pin!(one), pin!(other));
    poll_fn(|cx| match one.as_mut().poll(cx) {
        Poll::Pending => other.as_mut().poll(cx),
        ended => ended,
    })
    .await
}

/// A connection's session in the world. It ends with the connection's task,
/// however that ends, by a panic too: the world hears that the client is gone.
struct Session<'a> {
    id: SessionId,
    commands: &'a Sender<Command>,
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Disconnect(self.id));
    }
}

/// The gateway's shard in the server: the password is checked here, on the
/// request's thread; the account is asked of the storage thread and the token of
/// the simulation thread.
#[derive(Clone)]
struct Link {
    orders: SyncSender<Order>,
    commands: Sender<Command>,
    /// The characters in the game, as of the last step.
    online: Arc<AtomicUsize>,
}

impl Shard for Link {
    fn login(&mut self, username: &str, password: &str) -> Option<AccountId> {
        let (question, answer) = ask_account(username);
        self.orders.send(Order::Ask(question)).ok()?;
        verify(answer.recv().ok()?, password)
    }

    fn online(&mut self) -> usize {
        self.online.load(Ordering::Relaxed)
    }

    fn admit(&mut self, account: AccountId, username: &str) -> Result<u32, NotAdmitted> {
        let username = username.to_owned();
        let admitted = act(&self.commands, move |world| world.admit(account, &username));
        admitted.unwrap_or(Err(NotAdmitted::Connected))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::ready;
    use std::io::Read;
    use std::net;

    use tokio::task::yield_now;

    use super::*;

    /// A listener that fails waits before it tries again. A client that left
    /// before its turn is no such failure, or anybody could hold a listener up.
    #[test]
    fn a_listener_that_fails_waits() {
        let runtime = Runtime::new().unwrap();
        let tries = |kind: io::ErrorKind, during: Duration| {
            let tries = Cell::new(0);
            let fails = || async {
                tries.set(tries.get() + 1);
                yield_now().await;
                Err(kind.into())
            };
            let listening = listen(fails, 1, 1, |_| ready(()));
            let ended = runtime.block_on(async { timeout(during, listening).await });
            assert!(ended.is_err(), "a listener goes on");
            tries.get()
        };
        assert!(tries(io::ErrorKind::ConnectionAborted, ACCEPT_PAUSE / 10) > 1);
        assert!(tries(io::ErrorKind::ConnectionReset, ACCEPT_PAUSE / 10) > 1);
        assert_eq!(tries(io::ErrorKind::Other, ACCEPT_PAUSE * 3 / 2), 2);
    }

    /// An address that has its connections leaves the other places to others.
    #[test]
    fn one_address_does_not_take_all_the_places() {
        let runtime = Runtime::new().unwrap();
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let from = |address: [u8; 4]| {
            let client = net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (stream, _) = runtime.block_on(listener.accept()).unwrap();
            (client, (stream, SocketAddr::from((address, 0))))
        };
        let (one, other) = ([192, 0, 2, 1], [192, 0, 2, 2]);
        let (clients, incoming): (Vec<_>, Vec<_>) =
            [one, one, one, other].map(from).into_iter().unzip();
        let mut incoming = incoming.into_iter();
        let accept = move || ready(incoming.next().ok_or(io::ErrorKind::Other.into()));
        let serve = |mut stream: TcpStream| async move {
            stream.write_all(&[1]).await.unwrap();
            // Until the client leaves.
            let _ = stream.read(&mut [0]).await;
        };
        runtime.spawn(listen(accept, 10, 2, serve));
        let served = |mut client: &net::TcpStream| client.read(&mut [0]).unwrap() > 0;
        let served: Vec<bool> = clients.iter().map(served).collect();
        assert_eq!(served, [true, true, false, true]);
    }
}
