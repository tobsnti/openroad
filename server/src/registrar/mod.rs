//! Which function acts on which client request (ADR 0015).
//!
//! Idea: a handler takes its request as a type, and the type stands for the
//! opcode ([`C2s`]). So no handler gets the body of another packet, and a
//! packet that only servers send cannot have one. The registrar reads the
//! body strictly, checks the session's phase and calls the handler. What the
//! client is owed in return is the handler's signature, with a method for
//! each: [`Registrar::handle`], [`Registrar::handle_silent`] and
//! [`Registrar::handle_locked`].
//!
//! Each module registers its own handlers, and [`crate::features`] lists the
//! modules (`docs/server-features.md` shows how).

mod phases;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use bytes::Bytes;
use packets::judge::{decode_exact, decode_exact_as};
use packets::{C2s, Packet, S2c};

pub use phases::Phases;

use crate::world::{reason_of, Reason, SessionId, World};

/// A packet a handler can take: a client sends it, and it can be read strictly
/// ([`decode_exact_as`]).
pub trait Request: C2s + Clone + TryFrom<Bytes> + Into<Bytes> + 'static {}

impl<P: C2s + Clone + TryFrom<Bytes> + Into<Bytes> + 'static> Request for P {}

/// The handlers by opcode. Two for one opcode are a mistake in the wiring and
/// panic when the server starts.
#[derive(Default)]
pub struct Registrar {
    handlers: BTreeMap<u16, Box<Run>>,
}

type Run = dyn Fn(&mut World, SessionId, &[u8]) -> Outcome + Send + Sync;

/// What is left to do for a frame once its handler ran.
pub(crate) struct Outcome {
    /// The one answer a locked request gets.
    pub answer: Option<Packet>,
    /// Why the frame was not acted on.
    pub rejected: Option<Reason>,
}

impl Registrar {
    /// A request the handler answers with any number of frames, or does not act
    /// on for a [`Reason`], which is reported but not told the client.
    pub fn handle<P: Request>(
        &mut self,
        handler: fn(&mut World, SessionId, P) -> Result<(), Reason>,
        phases: Phases,
    ) {
        self.add::<P>(move |world, session, body| {
            let request = read(world, session, body, phases);
            let handled = request.and_then(|request| handler(world, session, request));
            Outcome {
                answer: None,
                rejected: handled.err(),
            }
        });
    }

    /// A request the client expects no answer to.
    pub fn handle_silent<P: Request>(
        &mut self,
        handler: fn(&mut World, SessionId, P),
        phases: Phases,
    ) {
        self.add::<P>(move |world, session, body| {
            let request = read(world, session, body, phases);
            let handled = request.map(|request| handler(world, session, request));
            Outcome {
                answer: None,
                rejected: handled.err(),
            }
        });
    }

    /// A request that locks its group in the original client until the answer
    /// arrives: talking to an NPC (0x7046) and leaving a stall (0x70B5)
    /// [V original handler]. The handler returns the answer, so there is
    /// exactly one; when it is not called, the answer is `refusal`.
    pub fn handle_locked<P: Request, A: S2c + Into<Packet> + 'static>(
        &mut self,
        handler: fn(&mut World, SessionId, P) -> A,
        refusal: fn() -> A,
        phases: Phases,
    ) {
        self.add::<P>(move |world, session, body| {
            let request = read(world, session, body, phases);
            let (answer, rejected) = match request {
                Ok(request) => (handler(world, session, request), None),
                Err(reason) => (refusal(), Some(reason)),
            };
            Outcome {
                answer: Some(answer.into()),
                rejected,
            }
        });
    }

    fn add<P: Request>(
        &mut self,
        run: impl Fn(&mut World, SessionId, &[u8]) -> Outcome + Send + Sync + 'static,
    ) {
        let earlier = self.handlers.insert(P::OP, Box::new(run));
        assert!(earlier.is_none(), "{:#06X} has two handlers", P::OP);
    }

    /// Acts on one frame of `session`.
    pub(crate) fn run(
        &self,
        world: &mut World,
        session: SessionId,
        opcode: u16,
        body: &[u8],
    ) -> Outcome {
        if let Some(run) = self.handlers.get(&opcode) {
            return run(world, session, body);
        }
        // Read all the same: the report tells what the server does not handle
        // from what it does not know.
        let read = decode_exact(opcode, body);
        Outcome {
            answer: None,
            rejected: Some(read.map_or_else(reason_of, |_| Reason::NotHandled)),
        }
    }
}

/// `body` as the request of a session in one of `phases`.
fn read<P: Request>(
    world: &World,
    session: SessionId,
    body: &[u8],
    phases: Phases,
) -> Result<P, Reason> {
    let request = decode_exact_as(body).map_err(reason_of)?;
    let phase = world.phase(session);
    match phase.is_some_and(|phase| phases.contain(phase)) {
        true => Ok(request),
        false => Err(Reason::NotHandled),
    }
}
