//! The socket side of the client's handshake. What the packets say and what
//! comes next is decided by [`sro_net::handshake::client`]; this module reads
//! whole frames, sends the answers and seeds the bytes every later frame
//! carries.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use bevy::log::debug;
use bytes::Bytes;
use sro_net::crc::CRC;
use sro_net::frame::{SilkroadFrame, SilkroadFrameError};
use sro_net::handshake::client::{Handshake, Step};
use sro_net::handshake::{Refused, COMPLETE, SETUP};
use sro_net::security::{SilkroadSecurity, SilkroadSecurityState};
use sro_net::sequence::Sequence;
use thiserror::Error;

/// Why the connect phase ended without a session.
#[derive(Error, Debug)]
pub enum ConnectError {
    #[error("handshake refused: {0:?}")]
    Refused(Refused),
    #[error("a multi-part frame where the handshake expects a packet")]
    NotAPacket,
    #[error("reading or sending a connect frame failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("parsing a connect frame failed: {0}")]
    Frame(#[from] SilkroadFrameError),
    /// Our own buffer, not a protocol limit: a frame carries a 16-bit length
    /// field, but the handshake's frames measure 43/15/26 bytes on the wire, so
    /// 4 KiB is generous for this one reader.
    #[error("a connect frame did not fit in our {0}-byte buffer")]
    FrameTooLarge(usize),
}

/// Runs the handshake to its end. After it, `security` holds the session key,
/// and its sequence and CRC bytes have counted the frames sent here.
pub(crate) fn run(
    stream: &mut TcpStream,
    security: &Arc<RwLock<SilkroadSecurityState>>,
) -> Result<(), ConnectError> {
    let mut handshake = Handshake::new(rand::random());
    loop {
        let (opcode, body) = read_packet(stream, security)?;
        let step = handshake
            .receive(opcode, &body)
            .map_err(ConnectError::Refused)?;
        handshake = match step {
            Step::Answer(next, answer) => {
                seed(security, next.seeds());
                send(stream, security, SETUP, answer)?;
                debug!("handshake: opening answered");
                next
            }
            Step::Wait(next) => {
                seed(security, next.seeds());
                next
            }
            Step::Done(keys) => {
                {
                    let mut security = security.write().expect("security to be writable");
                    security.context.blowfish = keys.blowfish;
                    security.state = SilkroadSecurity::Established;
                }
                send(stream, security, COMPLETE, Bytes::new())?;
                debug!("handshake: done");
                return Ok(());
            }
        };
    }
}

/// The sequence and CRC bytes count from the answer to the opening on. Without
/// seeds in the opening they stay unseeded.
fn seed(security: &RwLock<SilkroadSecurityState>, seeds: Option<(u32, u32)>) {
    let mut security = security.write().expect("security to be writable");
    if let Some((sequence, crc)) = seeds {
        security.context.sequence = Sequence::from(sequence);
        security.context.crc = Box::new(CRC::from(crc));
    }
    security.state = SilkroadSecurity::Initialized;
}

fn send(
    stream: &mut TcpStream,
    security: &Arc<RwLock<SilkroadSecurityState>>,
    opcode: u16,
    data: Bytes,
) -> Result<(), ConnectError> {
    let frame = SilkroadFrame::Packet {
        count: 0,
        crc: 0,
        opcode,
        encrypted: 0,
        data,
    };
    stream.write_all(&frame.serialize(Arc::clone(security))?)?;
    Ok(())
}

/// How long the rest of a frame already in flight may take to arrive.
///
/// Not a value from the original: the peer has already sent this frame's head,
/// so its tail is one round trip away, and the number's only job is to end a
/// stall — not to time the network.
const FRAME_COMPLETION_TIMEOUT: Duration = Duration::from_secs(5);

/// Reads one whole frame, carrying a frame that TCP split across segments.
///
/// The in-game loop keeps a frame's tail and reads again
/// (`plugins/net/plugin.rs`, `FrameStep::Incomplete => break`); the connect
/// phase does the same here, so a split 43-byte setup frame or a split module
/// identification no longer fails the login. Re-parsing the growing buffer is
/// sound because the frame's length comes from its unencrypted size prefix.
///
/// Reading until the peer is done would be the next defect, so three bounds end
/// the loop: end of stream, a frame that does not fit [`CONNECT_FRAME_MAX`]
/// (ours, not the protocol's), and [`FRAME_COMPLETION_TIMEOUT`] on the
/// continuation reads. The first read keeps the socket's own blocking
/// behaviour.
fn read_packet(
    stream: &mut TcpStream,
    security: &Arc<RwLock<SilkroadSecurityState>>,
) -> Result<(u16, Bytes), ConnectError> {
    // The handshake is strictly one request per response: whatever a read
    // carries behind its frame is not ours to keep.
    match read_frame_into(stream, Arc::clone(security), &mut Vec::new())? {
        SilkroadFrame::Packet { opcode, data, .. } => Ok((opcode, data)),
        _ => Err(ConnectError::NotAPacket),
    }
}

/// Largest frame the connect phase accepts; the handshake and the module
/// identification are a few dozen bytes.
const CONNECT_FRAME_MAX: usize = 4096;

/// Reads one frame as [`read_packet`] does, but `carry` holds the bytes already
/// read and keeps the ones that arrived behind the frame — the start of what the
/// caller reads next.
pub(crate) fn read_frame_into(
    stream: &mut TcpStream,
    security: Arc<RwLock<SilkroadSecurityState>>,
    carry: &mut Vec<u8>,
) -> Result<SilkroadFrame, ConnectError> {
    let mut chunk = [0; CONNECT_FRAME_MAX];
    if carry.is_empty() {
        let read = stream.read(&mut chunk)?;
        carry.extend_from_slice(&chunk[..read]);
    }
    loop {
        match SilkroadFrame::wire_len(carry) {
            Some(len) if len > CONNECT_FRAME_MAX => {
                return Err(ConnectError::FrameTooLarge(CONNECT_FRAME_MAX))
            }
            Some(len) if len <= carry.len() => {
                let (_, frame) = SilkroadFrame::parse(&mut carry[..len], security.clone())?;
                carry.drain(..len);
                return Ok(frame);
            }
            _ => {}
        }
        let read = read_continuation(stream, &mut chunk)?;
        if read == 0 {
            return Err(std::io::Error::from(ErrorKind::UnexpectedEof).into());
        }
        carry.extend_from_slice(&chunk[..read]);
    }
}

/// One continuation read, bounded in time so a peer that stops mid-frame cannot
/// hold the connect thread. The previous timeout is put back before returning:
/// the module-identification read that follows the handshake keeps its own
/// behaviour.
fn read_continuation(stream: &mut TcpStream, buf: &mut [u8]) -> Result<usize, ConnectError> {
    let previous = stream.read_timeout()?;
    stream.set_read_timeout(Some(FRAME_COMPLETION_TIMEOUT))?;
    let read = stream.read(buf);
    let _ = stream.set_read_timeout(previous);
    Ok(read?)
}

#[cfg(test)]
mod test {
    use std::net::TcpListener;

    use rand_core::OsRng;
    use sro_net::blowfish::Blowfish;
    use sro_net::handshake::server;

    use super::*;

    /// One server frame in two segments, with a gap so they cannot coalesce.
    fn send_split(peer: &mut TcpStream, opcode: u16, body: &[u8]) {
        let mut frame = (body.len() as u16).to_le_bytes().to_vec();
        frame.extend_from_slice(&opcode.to_le_bytes());
        frame.extend_from_slice(&[0, 0]);
        frame.extend_from_slice(body);
        let (head, tail) = frame.split_at(frame.len() / 2);
        peer.write_all(head).expect("write the first segment");
        std::thread::sleep(Duration::from_millis(20));
        peer.write_all(tail).expect("write the second segment");
    }

    fn read_client_frame(peer: &mut TcpStream) -> (u16, Vec<u8>) {
        let mut head = [0; 6];
        peer.read_exact(&mut head).expect("read the frame's head");
        let mut body = vec![0; usize::from(u16::from_le_bytes([head[0], head[1]]))];
        peer.read_exact(&mut body).expect("read the frame's body");
        (u16::from_le_bytes([head[2], head[3]]), body)
    }

    fn sample(cipher: &Blowfish) -> [u8; 8] {
        let mut block = [7; 8];
        cipher.encrypt(&mut block);
        block
    }

    /// The whole handshake against the server's role, every server frame split
    /// by TCP: both ends hold the same session key, and the client's sequence
    /// has counted its two frames.
    #[test]
    fn the_handshake_runs_over_a_socket_that_splits_its_frames() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
        let addr = listener.local_addr().expect("listener address");
        let peer = std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().expect("accept the client");
            let (handshake, opening) = server::Handshake::open(&mut OsRng);
            send_split(&mut peer, SETUP, &opening);
            let (opcode, answer) = read_client_frame(&mut peer);
            let Ok(server::Step::Answer(handshake, challenge)) = handshake.receive(opcode, &answer)
            else {
                panic!("the client's answer is accepted");
            };
            send_split(&mut peer, SETUP, &challenge);
            let (opcode, body) = read_client_frame(&mut peer);
            let Ok(server::Step::Done(keys)) = handshake.receive(opcode, &body) else {
                panic!("the client completes it");
            };
            keys
        });

        let mut stream = TcpStream::connect(addr).expect("connect to the listener");
        let security = Arc::new(RwLock::new(SilkroadSecurityState::new()));
        run(&mut stream, &security).expect("the handshake completes");
        let keys = peer.join().expect("listener thread");

        let mut state = security.write().expect("security to be writable");
        assert!(matches!(state.state, SilkroadSecurity::Established));
        let ours = state.context.blowfish.expect("a session key");
        assert_eq!(sample(&ours), sample(&keys.blowfish));
        let mut expected = Sequence::from(keys.sequence_seed);
        expected.next();
        expected.next();
        assert_eq!(state.context.sequence.next(), expected.next());
    }

    /// A peer that stops in the middle of the opening is an error for the
    /// caller, not a panic of the connect thread.
    #[test]
    fn an_opening_cut_short_by_a_closing_peer_is_an_error() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
        let addr = listener.local_addr().expect("listener address");
        let peer = std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().expect("accept the client");
            // The head announces 37 bytes, 14 follow, then the socket closes.
            let mut half = vec![37, 0, 0x00, 0x50, 0, 0];
            half.resize(20, 0);
            peer.write_all(&half).expect("write half a frame");
        });

        let mut stream = TcpStream::connect(addr).expect("connect to the listener");
        let security = Arc::new(RwLock::new(SilkroadSecurityState::new()));
        let error = run(&mut stream, &security).expect_err("half a frame is no opening");
        assert!(
            matches!(error, ConnectError::Frame(_) | ConnectError::Io(_)),
            "expected a reported read/parse error, got {error}"
        );
        peer.join().expect("listener thread");
    }

    /// The module identification after the handshake, split by TCP and
    /// followed in the same segment by the server's next frame: the frame is
    /// read whole, and the bytes behind it are kept for the receive loop
    /// instead of being dropped. A single read failed the login here.
    #[test]
    fn a_split_frame_is_read_whole_and_what_follows_is_kept() {
        // 0x2001 "AgentServer" + 0, unencrypted: size, opcode, count, crc, body
        let mut body = 11u16.to_le_bytes().to_vec();
        body.extend_from_slice(b"AgentServer");
        body.push(0);
        let mut frame = (body.len() as u16).to_le_bytes().to_vec();
        frame.extend_from_slice(&0x2001u16.to_le_bytes());
        frame.extend_from_slice(&[0, 0]);
        frame.extend_from_slice(&body);
        let next = [0x02u8, 0x00, 0x05, 0x20, 0x00, 0x00, 0x01, 0x02];

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
        let addr = listener.local_addr().expect("listener address");
        let (head, tail) = frame.split_at(5);
        let (head, tail) = (head.to_vec(), [tail, &next[..]].concat());
        let peer = std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().expect("accept the client");
            peer.write_all(&head).expect("write the first segment");
            std::thread::sleep(Duration::from_millis(20));
            peer.write_all(&tail)
                .expect("write the rest and the next frame");
        });

        let mut stream = TcpStream::connect(addr).expect("connect to the listener");
        let security = Arc::new(RwLock::new(SilkroadSecurityState::new()));
        let mut carry = Vec::new();
        let SilkroadFrame::Packet { opcode, data, .. } =
            read_frame_into(&mut stream, security, &mut carry).expect("the split frame is read")
        else {
            panic!("a packet frame");
        };
        assert_eq!(opcode, 0x2001);
        assert_eq!(&data[..], &body[..]);
        assert_eq!(carry, next, "the bytes behind the frame are kept");
        peer.join().expect("listener thread");
    }

    /// The bound that keeps waiting for the tail from becoming the next defect:
    /// a `0x7FFF` content length can never be satisfied out of the handshake's
    /// own buffer, so `parse` answers `Incomplete` for every read. The asserted
    /// variant is the point — without the bound this peer, which is still
    /// sending, gets blamed for an "unexpected end of file" instead.
    #[test]
    fn a_length_prefix_larger_than_the_handshake_buffer_is_rejected() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
        let addr = listener.local_addr().expect("listener address");
        let peer = std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().expect("accept the client");
            // content length 0x7FFF, unencrypted, then opcode/count/crc
            let mut head = vec![0xFF, 0x7F];
            head.extend_from_slice(&[0; 6]);
            let _ = peer.write_all(&head);
            // Keep feeding: the reader has to stop on the bound, not on silence.
            let filler = [0; 1024];
            for _ in 0..8 {
                if peer.write_all(&filler).is_err() {
                    break;
                }
            }
        });

        let mut stream = TcpStream::connect(addr).expect("connect to the listener");
        let security = Arc::new(RwLock::new(SilkroadSecurityState::new()));
        let Err(error) = run(&mut stream, &security) else {
            panic!("an oversized frame cannot initialize");
        };
        assert!(
            matches!(error, ConnectError::FrameTooLarge(4096)),
            "expected the buffer bound to fire, got {error}"
        );
        let _ = peer.join();
    }
}
