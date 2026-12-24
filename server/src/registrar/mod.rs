//! What a module adds to the world: the client requests it acts on, what it
//! keeps and what it does with time (ADR 0015).
//!
//! Idea: a handler takes its request as a type, and the type stands for the
//! opcode ([`C2s`]). So no handler gets the body of another packet, and a
//! packet that only servers send cannot have one. The registrar reads the
//! body strictly, checks the session's phase and calls the handler. What the
//! client is owed in return is the handler's signature, with a method for
//! each: [`Registrar::handle`], [`Registrar::handle_silent`] and
//! [`Registrar::handle_locked`]. Where several modules share an opcode, each
//! takes its own sub-kinds of it ([`Registrar::handle_sub`]).
//!
//! Each module registers its own, and [`crate::features`] lists the modules
//! (`docs/server-features.md` shows how).

mod phases;
mod state;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use bytes::Bytes;
use packets::judge::{decode_exact, decode_exact_as};
use packets::{C2s, Packet, S2c, SubKind};

pub use phases::Phases;
pub(crate) use state::States;

use crate::tick::Stage;
use crate::world::{reason_of, Reason, SessionId, World};

/// A body a handler can take: it can be read strictly ([`decode_exact_as`]).
pub trait Body: Clone + TryFrom<Bytes> + Into<Bytes> + 'static {}

impl<P: Clone + TryFrom<Bytes> + Into<Bytes> + 'static> Body for P {}

/// What the modules registered. Two handlers for one request are a mistake in
/// the wiring and panic when the server starts, as two states of one type do.
#[derive(Default)]
pub struct Registrar {
    /// By opcode, and by sub-kind where the modules share the opcode.
    handlers: BTreeMap<(u16, Option<u8>), Box<Run>>,
    timers: Vec<(Stage, Timer)>,
    enters: Vec<Hook>,
    leaves: Vec<Hook>,
    states: Vec<fn(&mut States)>,
}

type Run = dyn Fn(&mut World, SessionId, &[u8]) -> Outcome + Send + Sync;
type Timer = fn(&mut World);
type Hook = fn(&mut World, u32);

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
    pub fn handle<P: C2s + Body>(
        &mut self,
        handler: fn(&mut World, SessionId, P) -> Result<(), Reason>,
        phases: Phases,
    ) {
        self.add(P::OP, None, answering(handler, phases));
    }

    /// [`Registrar::handle`] for one sub-kind of a request that several modules
    /// share, as buying is one of 0x7034. A sub-kind nobody handles is reported
    /// like an opcode nobody handles.
    pub fn handle_sub<P: SubKind + Body>(
        &mut self,
        handler: fn(&mut World, SessionId, P) -> Result<(), Reason>,
        phases: Phases,
    ) {
        self.add(P::Whole::OP, Some(P::KIND), answering(handler, phases));
    }

    /// A request the client expects no answer to.
    pub fn handle_silent<P: C2s + Body>(
        &mut self,
        handler: fn(&mut World, SessionId, P),
        phases: Phases,
    ) {
        self.add(P::OP, None, move |world, session, body| {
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
    pub fn handle_locked<P: C2s + Body, A: S2c + Into<Packet> + 'static>(
        &mut self,
        handler: fn(&mut World, SessionId, P) -> A,
        refusal: fn() -> A,
        phases: Phases,
    ) {
        self.add(P::OP, None, move |world, session, body| {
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

    /// What the module has to remember, empty at first. Its handlers and timers
    /// reach it with [`World::state`] and [`World::state_mut`].
    pub fn state<S: Default + Send + 'static>(&mut self) {
        self.states.push(States::add::<S>);
    }

    /// Calls `timer` on every step, at `stage`. No order is promised between
    /// the timers of one stage.
    pub fn timer(&mut self, stage: Stage, timer: fn(&mut World)) {
        self.timers.push((stage, timer));
    }

    /// Calls `hook` with the unique id of a character that comes into the game,
    /// at its login and after every teleport. Its client has loaded the world
    /// (0x3012), was sent its values and what stands around it, and gets what
    /// the hook sends. No order is promised between the hooks.
    pub fn on_enter(&mut self, hook: fn(&mut World, uid: u32)) {
        self.enters.push(hook);
    }

    /// Calls `hook` with the unique id of a character that leaves the world,
    /// while [`World::player`] still has it. There are two ways to leave, and
    /// [`World::session_of`] tells them apart:
    /// - For another place, a teleport: it is the character's session. Its
    ///   client still gets what the hook sends, ahead of the 0x34B5. The
    ///   character comes back under another unique id and keeps its `id`.
    /// - For good, when its session ends by a disconnect, a logout or an
    ///   overflow: it is `None`, and nothing reaches the client any more. What
    ///   the hook changes of the character is stored with it.
    ///
    /// A session can also end while its character is on its way into the game,
    /// so a hook may get a unique id that never was in the game, or one that
    /// left for another place before.
    pub fn on_leave(&mut self, hook: fn(&mut World, uid: u32)) {
        self.leaves.push(hook);
    }

    fn add(
        &mut self,
        opcode: u16,
        kind: Option<u8>,
        run: impl Fn(&mut World, SessionId, &[u8]) -> Outcome + Send + Sync + 'static,
    ) {
        let clash = |(op, other): &(u16, Option<u8>)| {
            *op == opcode && (kind.is_none() || other.is_none() || *other == kind)
        };
        assert!(
            !self.handlers.keys().any(clash),
            "{opcode:#06X} has two handlers (sub-kind {kind:?})"
        );
        self.handlers.insert((opcode, kind), Box::new(run));
    }

    /// The state of every module, as a new world starts with it.
    pub(crate) fn states(&self) -> States {
        let mut states = States::default();
        for add in &self.states {
            add(&mut states);
        }
        states
    }

    pub(crate) fn run_timers(&self, world: &mut World, stage: Stage) {
        for (_, timer) in self.timers.iter().filter(|(at, _)| *at == stage) {
            timer(world);
        }
    }

    pub(crate) fn run_enters(&self, world: &mut World, uid: u32) {
        for hook in &self.enters {
            hook(world, uid);
        }
    }

    pub(crate) fn run_leaves(&self, world: &mut World, uid: u32) {
        for hook in &self.leaves {
            hook(world, uid);
        }
    }

    /// Acts on one frame of `session`.
    pub(crate) fn run(
        &self,
        world: &mut World,
        session: SessionId,
        opcode: u16,
        body: &[u8],
    ) -> Outcome {
        if let Some(run) = self.handlers.get(&(opcode, None)) {
            return run(world, session, body);
        }
        if let Some((kind, rest)) = body.split_first() {
            if let Some(run) = self.handlers.get(&(opcode, Some(*kind))) {
                return run(world, session, rest);
            }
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

fn answering<P: Body>(
    handler: fn(&mut World, SessionId, P) -> Result<(), Reason>,
    phases: Phases,
) -> impl Fn(&mut World, SessionId, &[u8]) -> Outcome {
    move |world, session, body| {
        let request = read(world, session, body, phases);
        let handled = request.and_then(|request| handler(world, session, request));
        Outcome {
            answer: None,
            rejected: handled.err(),
        }
    }
}

/// `body` as the request of a session in one of `phases`.
fn read<P: Body>(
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
