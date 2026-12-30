//! A client for tests, built from the codec the client uses (`sro_net`): its
//! side of the handshake written out, so it checks `sro_net::handshake`, and its
//! frames written by the client's serializer.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::Command;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest};
use packets::Packet;
use server::gateway::Gateway;
use server::refdata::RefData;
use server::runtime::{Config, AGENT_IDLE, GATEWAY_IDLE, HANDSHAKE, PER_ADDRESS};
use server::store::{Character, Item, Position, Store};
use server::transport::{Inbound, Transport};
use server::world::{Phase, SessionId, World};
use sro_net::blowfish::Blowfish;
use sro_net::crc::CRC;
use sro_net::frame::SilkroadFrame;
use sro_net::key_exchange::{calc_challenge, calc_key, g_pow_x_mod_p, key_transform_value};
use sro_net::security::{SilkroadSecurity, SilkroadSecurityState};
use sro_net::sequence::Sequence;
use sro_net::stream::{next_packet, FrameStep};

/// Loopback listeners on ports of their own; the gateway announces the
/// agent's.
pub fn loopback() -> Config {
    let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    Config {
        gateway: Gateway {
            farm_id: 20,
            farm_name: "OpenRoad".to_owned(),
            farm_ip: Ipv4Addr::LOCALHOST,
            shard_id: 64,
            shard_name: "Testserver".to_owned(),
            capacity: 10,
            agent_ip: "127.0.0.1".to_owned(),
            agent_port: 0,
        },
        gateway_listen: loopback,
        agent_listen: loopback,
        handshake: HANDSHAKE,
        gateway_idle: GATEWAY_IDLE,
        agent_idle: AGENT_IDLE,
        per_address: PER_ADDRESS,
        step_times: None,
    }
}

pub fn plain() -> Arc<RwLock<SilkroadSecurityState>> {
    Arc::new(RwLock::new(SilkroadSecurityState::new()))
}

/// Opcode and body of the one frame in `wire`.
pub fn single(wire: &[u8]) -> (u16, Bytes) {
    let mut wire = wire.to_vec();
    let Ok((_, SilkroadFrame::Packet { opcode, data, .. })) =
        SilkroadFrame::parse(&mut wire, plain())
    else {
        panic!("a single frame");
    };
    (opcode, data)
}

/// The client's half of a connection.
pub struct Client {
    security: Arc<RwLock<SilkroadSecurityState>>,
    secret: u32,
    public: u32,
    server_public: u32,
    handshake_key: u64,
}

impl Client {
    /// Reads the opening; the client and the bytes of its answer.
    pub fn answer(opening: &[u8]) -> (Client, Vec<u8>) {
        let (opcode, body) = single(opening);
        assert_eq!((opcode, body[0], body.len()), (0x5000, 0x0E, 37));
        let u32_at = |at: usize| u32::from_le_bytes(body[at..at + 4].try_into().unwrap());
        let handshake_key = u64::from_le_bytes(body[17..25].try_into().unwrap());
        let (generator, prime, server_public) = (u32_at(25), u32_at(29), u32_at(33));
        let private = 0x0BAD_C0DE;
        let public = g_pow_x_mod_p(generator, private, prime);
        let secret = g_pow_x_mod_p(server_public, private, prime);
        let blowfish = Blowfish::new(&calc_key(secret, server_public, public)).unwrap();
        let mut signature = BytesMut::from(&calc_challenge(secret, public, server_public)[..]);
        blowfish.encrypt(&mut signature);

        let mut state = SilkroadSecurityState::new();
        state.state = SilkroadSecurity::Initialized;
        state.context.sequence = Sequence::from(u32_at(9));
        state.context.crc = Box::new(CRC::from(u32_at(13)));
        state.context.blowfish = Some(blowfish);
        let client = Client {
            security: Arc::new(RwLock::new(state)),
            secret,
            public,
            server_public,
            handshake_key,
        };
        let answer = [&public.to_le_bytes()[..], &signature[..]].concat();
        let wire = client.send(0x5000, &answer, false);
        (client, wire)
    }

    /// Checks the server's signature and switches to the session key.
    pub fn challenged(&self, reply: &[u8]) {
        let (opcode, body) = single(reply);
        let mut state = self.security.write().unwrap();
        let handshake = state.context.blowfish.unwrap();
        let mut expected =
            BytesMut::from(&calc_challenge(self.secret, self.server_public, self.public)[..]);
        handshake.encrypt(&mut expected);
        assert_eq!(
            (opcode, &body[..]),
            (0x5000, &[&[0x10][..], &expected].concat()[..])
        );
        let key = Bytes::copy_from_slice(&self.handshake_key.to_le_bytes());
        let session = key_transform_value(key, self.secret, 3);
        state.context.blowfish = Some(Blowfish::new(&session).unwrap());
        state.state = SilkroadSecurity::Established;
    }

    pub fn send(&self, opcode: u16, body: &[u8], encrypted: bool) -> Vec<u8> {
        let frame = SilkroadFrame::Packet {
            opcode,
            encrypted: u8::from(encrypted),
            count: 0,
            crc: 0,
            data: Bytes::copy_from_slice(body),
        };
        frame.serialize(self.security.clone()).unwrap().to_vec()
    }

    /// The sequence byte the client writes on its next frame.
    pub fn next_sequence_byte(&self) -> u8 {
        let mut sequence = self.security.read().unwrap().context.sequence;
        sequence.next()
    }
}

/// `bytes` handed to the server `split` bytes at a time.
pub fn feed(server: &mut Transport, bytes: &[u8], split: usize) -> Inbound {
    let mut all = Inbound::default();
    for part in bytes.chunks(split) {
        let inbound = server.receive(part).expect("accepted");
        all.frames.extend(inbound.frames);
        all.reply.extend(inbound.reply);
    }
    all
}

/// The client's end of a connection to a running server.
pub struct Wire {
    stream: TcpStream,
    buf: Vec<u8>,
    pub client: Client,
}

impl Wire {
    /// Connects and completes the handshake.
    pub fn connect(server: SocketAddr) -> Wire {
        let stream = TcpStream::connect(server).expect("the server accepts");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut buf = Vec::new();
        let opening = raw_frame(&stream, &mut buf);
        let (client, answer) = Client::answer(&opening);
        (&stream).write_all(&answer).unwrap();
        client.challenged(&raw_frame(&stream, &mut buf));
        (&stream)
            .write_all(&client.send(0x9000, &[], false))
            .unwrap();
        Wire {
            stream,
            buf,
            client,
        }
    }

    pub fn into_stream(self) -> TcpStream {
        self.stream
    }

    /// The socket, for a client that reads or writes at its own pace.
    pub fn stream(&self) -> &TcpStream {
        &self.stream
    }

    pub fn send(&mut self, opcode: u16, body: &[u8], encrypted: bool) {
        let wire = self.client.send(opcode, body, encrypted);
        self.stream.write_all(&wire).unwrap();
    }

    /// The next packet, a multi-part put together as the client does it.
    pub fn recv(&mut self) -> (u16, Bytes) {
        loop {
            match next_packet(&mut self.buf, &plain()) {
                FrameStep::Ready {
                    opcode,
                    data,
                    consumed,
                    ..
                } => {
                    self.buf.drain(..consumed);
                    return (opcode, data);
                }
                FrameStep::Skip { consumed } => {
                    self.buf.drain(..consumed);
                }
                FrameStep::Incomplete => fill(&self.stream, &mut self.buf),
                FrameStep::Corrupt | FrameStep::TooLong { .. } => {
                    panic!("the server sent bytes that are no frame")
                }
            }
        }
    }
}

/// The next frame's bytes as they arrived.
fn raw_frame(stream: &TcpStream, buf: &mut Vec<u8>) -> Vec<u8> {
    loop {
        if let Some(len) = SilkroadFrame::wire_len(buf).filter(|&len| len <= buf.len()) {
            return buf.drain(..len).collect();
        }
        fill(stream, buf);
    }
}

fn fill(mut stream: &TcpStream, buf: &mut Vec<u8>) {
    let mut chunk = [0u8; 4096];
    let n = stream.read(&mut chunk).expect("the server answers");
    assert!(n > 0, "the server closed the connection");
    buf.extend_from_slice(&chunk[..n]);
}

/// How many threads this process has.
pub fn threads() -> usize {
    if let Ok(threads) = std::fs::read_dir("/proc/self/task") {
        return threads.count();
    }
    // macOS lists them under a title.
    let pid = std::process::id().to_string();
    let listed = Command::new("ps").args(["-M", "-p", &pid]).output();
    let listed = String::from_utf8(listed.expect("ps runs").stdout);
    listed.expect("ps writes text").lines().count() - 1
}

/// An itemdata line with the item's id, code name, type ids and durability
/// bounds, at the columns the game's table has them (63 and 64 for the
/// durability). It can be traded (16).
pub fn item_row(id: u32, code: &str, tid: [u32; 4], durability: (u32, u32)) -> String {
    let mut cols = vec![String::from("0"); 161];
    (cols[1], cols[2]) = (id.to_string(), code.to_owned());
    for (i, t) in tid.iter().enumerate() {
        cols[9 + i] = t.to_string();
    }
    cols[16] = "1".into();
    (cols[63], cols[64]) = (durability.0.to_string(), durability.1.to_string());
    cols.join("\t")
}

/// A characterdata line of a player's model (type ids 1/1) with the model's
/// id and speeds, at the columns the game's table has them
/// (`docs/formats/textdata-characterdata.md` §3).
pub fn character_row(ref_id: u32, walk: f32, run: f32) -> String {
    let mut cols = vec![String::from("0"); 105];
    (cols[1], cols[9], cols[10]) = (ref_id.to_string(), "1".into(), "1".into());
    (cols[46], cols[47]) = (walk.to_string(), run.to_string());
    cols.join("\t")
}

/// A player's model (1907), a sword (durability 62 to 76), a heavy armour's
/// body (48 to 59), an avatar flag and a potion, as the user's itemdata has
/// them, but that the sword and the armour cannot be traded there.
pub fn refdata_with_items() -> RefData {
    let mut refdata = RefData::default();
    refdata
        .add_characters(&character_row(1907, 16.0, 50.0))
        .unwrap();
    for (id, code, tid, durability) in [
        (3632, "ITEM_CH_SWORD_01_A_DEF", [3, 1, 6, 2], (62, 76)),
        (3637, "ITEM_CH_M_HEAVY_01_BA_A_DEF", [3, 1, 3, 3], (48, 59)),
        (
            5893,
            "ITEM_ETC_E051021_BLUEDRAGON_BUNTING_M",
            [3, 1, 13, 4],
            (0, 0),
        ),
        (4, "ITEM_ETC_HP_POTION_01", [3, 3, 1, 1], (0, 0)),
    ] {
        refdata
            .add_items(&item_row(id, code, tid, durability))
            .unwrap();
    }
    refdata
}

/// A level 10 character in the start town, with the bench's HP and MP: more
/// than it can have, so it enters with both full.
pub fn level_10(name: &str) -> Character {
    let at = Position::at(25000, 969.0, 0.0, 1419.0);
    Character {
        level: 10,
        max_level: 10,
        hp: 1000,
        mp: 1000,
        ..Character::new(name, 1907, 0x22, at)
    }
}

/// `items` without their serial numbers: what they are, not which.
pub fn unnumbered(items: &[Item]) -> Vec<Item> {
    let items = items.iter();
    items.map(|item| Item { serial: 0, ..*item }).collect()
}

/// A world on `store`, whose accounts are named like their characters, with
/// each of `names` in the game: its session and its unique id.
pub fn world_with(
    store: Arc<dyn Store + Send + Sync>,
    names: &[&str],
) -> (World, Vec<(SessionId, u32)>) {
    let mut world = World::new(store.clone(), refdata_with_items());
    let enter = |name: &&str| {
        let (account, _) = store.account(name).unwrap().expect("seeded");
        let token = world.admit(account, name).expect("nobody has the account");
        let session = world.connect();
        let mut send = |packet: Packet| {
            let (opcode, body) = packet.into_serialize();
            world.receive(session, opcode, body);
        };
        send(Packet::AgentLoginRequest(AgentLoginRequest {
            token,
            username: name.to_string(),
            password: String::new(),
            content_id: 22,
            mac_address: [0; 6],
        }));
        send(Packet::CharacterJoinRequest(CharacterJoinRequest {
            character_name: name.to_string(),
        }));
        world.receive(session, 0x3012, Bytes::new());
        let Some(Phase::Game { uid, .. }) = world.phase(session) else {
            panic!("{name} is in the game");
        };
        (session, uid)
    };
    let entered = names.iter().map(enter).collect();
    (world, entered)
}
