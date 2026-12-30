//! One connection of a bot to a server on this machine.
//!
//! Idea: the handshake and the framing are `sro_net`'s (the client's role,
//! sans-IO), driven here over a blocking `TcpStream` the way
//! `client/src/net/handshake.rs` drives them; this file adds no cipher or
//! checksum of its own. Frames leave with `encrypted: 0`, as the client sends
//! them. A bot only ever talks to a loopback address: the swarm is a test
//! tool for our own server, not a client for anyone else's.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::Packet;
use sro_net::crc::CRC;
use sro_net::frame::SilkroadFrame;
use sro_net::handshake::client::{Handshake, Step};
use sro_net::handshake::{COMPLETE, SETUP};
use sro_net::security::{SilkroadSecurity, SilkroadSecurityState};
use sro_net::sequence::Sequence;
use sro_net::stream::{next_packet, FrameStep};

/// How long a handshake step may wait for the server.
const STEP: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum LinkError {
    NotLoopback(SocketAddr),
    Io(std::io::Error),
    Refused(String),
    /// The bytes of the server are no frames, or a frame would not build.
    Frame(String),
    Closed,
    Timeout,
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkError::NotLoopback(address) => write!(f, "{address} is not a loopback address"),
            LinkError::Io(e) => write!(f, "{e}"),
            LinkError::Refused(why) => write!(f, "handshake refused: {why}"),
            LinkError::Frame(why) => write!(f, "{why}"),
            LinkError::Closed => write!(f, "the server closed the connection"),
            LinkError::Timeout => write!(f, "the server did not answer in time"),
        }
    }
}

impl From<std::io::Error> for LinkError {
    fn from(e: std::io::Error) -> Self {
        LinkError::Io(e)
    }
}

pub struct Link {
    stream: TcpStream,
    security: Arc<RwLock<SilkroadSecurityState>>,
    buf: Vec<u8>,
    /// Logical packets sent and received since the handshake.
    pub sent: u64,
    pub received: u64,
    /// Bytes on the wire since the handshake, frames and headers included.
    pub bytes_sent: u64,
    pub bytes_received: u64,
}

impl Link {
    /// Connects and completes the handshake. `private` is this session's
    /// Diffie-Hellman value; draw a new one per connection.
    pub fn connect(address: SocketAddr, private: u32) -> Result<Link, LinkError> {
        if !address.ip().is_loopback() {
            return Err(LinkError::NotLoopback(address));
        }
        let stream = TcpStream::connect_timeout(&address, STEP)?;
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(STEP))?;
        let mut link = Link {
            stream,
            security: Arc::new(RwLock::new(SilkroadSecurityState::new())),
            buf: Vec::new(),
            sent: 0,
            received: 0,
            bytes_sent: 0,
            bytes_received: 0,
        };
        let mut handshake = Handshake::new(private);
        loop {
            let (opcode, body) = link.poll(STEP)?.ok_or(LinkError::Timeout)?;
            let step = handshake
                .receive(opcode, &body)
                .map_err(|why| LinkError::Refused(format!("{why:?}")))?;
            handshake = match step {
                Step::Answer(next, answer) => {
                    link.seed(next.seeds());
                    link.send_raw(SETUP, answer)?;
                    next
                }
                Step::Wait(next) => {
                    link.seed(next.seeds());
                    next
                }
                Step::Done(keys) => {
                    {
                        let mut security = link.security.write().expect("security is writable");
                        security.context.blowfish = keys.blowfish;
                        security.state = SilkroadSecurity::Established;
                    }
                    link.send_raw(COMPLETE, Bytes::new())?;
                    (link.sent, link.received) = (0, 0);
                    (link.bytes_sent, link.bytes_received) = (0, 0);
                    return Ok(link);
                }
            };
        }
    }

    /// The sequence and CRC bytes count from the answer to the opening on.
    fn seed(&self, seeds: Option<(u32, u32)>) {
        let mut security = self.security.write().expect("security is writable");
        if let Some((sequence, crc)) = seeds {
            security.context.sequence = Sequence::from(sequence);
            security.context.crc = Box::new(CRC::from(crc));
        }
        security.state = SilkroadSecurity::Initialized;
    }

    pub fn send(&mut self, packet: impl Into<Packet>) -> Result<(), LinkError> {
        let (opcode, body) = packet.into().into_serialize();
        self.send_frame(opcode, body)
    }

    /// A frame of this opcode and body, built by hand (the probe's).
    pub fn send_frame(&mut self, opcode: u16, body: Bytes) -> Result<(), LinkError> {
        self.send_raw(opcode, body)?;
        self.sent += 1;
        Ok(())
    }

    fn send_raw(&mut self, opcode: u16, data: Bytes) -> Result<(), LinkError> {
        let frame = SilkroadFrame::Packet {
            count: 0,
            crc: 0,
            opcode,
            encrypted: 0,
            data,
        };
        let wire = frame
            .serialize(Arc::clone(&self.security))
            .map_err(|e| LinkError::Frame(e.to_string()))?;
        self.stream.write_all(&wire)?;
        self.bytes_sent += wire.len() as u64;
        Ok(())
    }

    /// The next logical packet, waiting at most `wait` for it.
    pub fn poll(&mut self, wait: Duration) -> Result<Option<(u16, Bytes)>, LinkError> {
        let deadline = Instant::now() + wait;
        loop {
            match next_packet(&mut self.buf, &self.security) {
                FrameStep::Ready {
                    opcode,
                    data,
                    consumed,
                    ..
                } => {
                    self.buf.drain(..consumed);
                    self.received += 1;
                    return Ok(Some((opcode, data)));
                }
                FrameStep::Skip { consumed } => {
                    self.buf.drain(..consumed);
                    continue;
                }
                FrameStep::Incomplete => {}
                FrameStep::Corrupt | FrameStep::TooLong { .. } => {
                    return Err(LinkError::Frame("the stream is out of step".to_owned()));
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.stream
                .set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
            let mut chunk = [0u8; 8192];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(LinkError::Closed),
                Ok(n) => {
                    self.bytes_received += n as u64;
                    self.buf.extend_from_slice(&chunk[..n]);
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None)
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}
