//! What the clients of the sessions are sent next.
//!
//! A client has a queue of frames, and the queue is bounded: a peer that stops
//! reading must not make the server hold its backlog forever, so one that falls
//! [`CAPACITY`] frames behind is cut off. The bound is sized from the largest
//! burst measured from a vSRO server, 1,032 despawns within 13 ms [V capture,
//! peer vSRO], with fourfold headroom. Which queues have frames is kept beside
//! them, so that the transport looks at no other connection.

use std::collections::{BTreeSet, HashMap, VecDeque};

use bytes::Bytes;

use crate::wirelog::{Dir, WireLog};
use crate::world::SessionId;

/// Frames a session may have queued before it is cut off.
pub const CAPACITY: usize = 4096;

/// One frame on its way out: opcode and body, before framing and encryption.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub opcode: u16,
    pub body: Bytes,
}

/// The client fell [`CAPACITY`] frames behind.
#[derive(Debug)]
pub(crate) struct Overflow;

struct Client {
    queue: VecDeque<Frame>,
    log: WireLog,
}

/// The clients of the sessions, each until it is gone or does not read any more.
#[derive(Default)]
pub(crate) struct Clients {
    clients: HashMap<SessionId, Client>,
    /// Those whose queue has frames.
    waiting: BTreeSet<SessionId>,
}

impl Clients {
    pub fn add(&mut self, session: SessionId) {
        let client = Client {
            queue: VecDeque::new(),
            log: WireLog::open("agent"),
        };
        self.clients.insert(session, client);
    }

    /// What was queued for it goes with it.
    pub fn remove(&mut self, session: SessionId) {
        self.clients.remove(&session);
        self.waiting.remove(&session);
    }

    pub fn has(&self, session: SessionId) -> bool {
        self.clients.contains_key(&session)
    }

    /// `session`'s client sent a frame; false if the session has none any more.
    pub fn sent(&mut self, session: SessionId, opcode: u16, body: &[u8]) -> bool {
        let client = self.clients.get_mut(&session);
        client
            .map(|client| client.log.record(Dir::C2s, opcode, body))
            .is_some()
    }

    /// Queues `frame` for `session`'s client, if there is one. If it cannot take any
    /// more, it is given up.
    pub fn push(&mut self, session: SessionId, frame: Frame) -> Result<(), Overflow> {
        let Some(client) = self.clients.get_mut(&session) else {
            return Ok(());
        };
        client.log.record(Dir::S2c, frame.opcode, &frame.body);
        if client.queue.len() >= CAPACITY {
            self.remove(session);
            return Err(Overflow);
        }
        if client.queue.is_empty() {
            self.waiting.insert(session);
        }
        client.queue.push_back(frame);
        Ok(())
    }

    /// Everything queued for `session`'s client, oldest first.
    pub fn take(&mut self, session: SessionId) -> Vec<Frame> {
        self.waiting.remove(&session);
        let client = self.clients.get_mut(&session);
        client.map_or(Vec::new(), |client| client.queue.drain(..).collect())
    }

    /// The sessions with frames to take.
    pub fn waiting(&self) -> Vec<SessionId> {
        self.waiting.iter().copied().collect()
    }
}
