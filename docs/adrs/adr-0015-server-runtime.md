# ADR 0015: Server runtime: one writer, typed registrar, no ECS and no async in the world

Date: 2026-12-22
Status: Accepted

## Context

ADR 0013 puts the server work in this repo. Its runtime model needs a decision
before features are added. The earlier stub server shows what to avoid: one hub
struct with 86 shared fields, 43 of them behind a `Mutex`, 333 lock calls
(ADR 0013). And in this repo's server today, 18 handlers match an opcode to a
packet type at run time and end in `unreachable!`.

The original server is a tick-driven single simulation (tick of 1/30 s, monster
AI and movement every 9 ticks, ADR 0013). Many actions change several entities
at once and must do so in a fixed order (a trade moves items between two
characters). One opcode, `0x7034`, is shared by several features (buy, sell,
trade, stall, storage) and is told apart by a sub-kind byte.

## Decision

1. **One simulation thread owns the world** (single writer). The sockets have
   threads of their own (ADR 0020) and talk to the world through bounded channels
   (256 frames per connection; overflow disconnects that session). No async runtime
   and no ECS in the world.
2. **One registrar** is the only way to attach behaviour:
   - `handle`, `handle_silent` and `handle_locked` take a handler and the session
     phases it acts in. The handler's packet type (`P: C2s`) fixes the opcode, so
     the handler cannot read a wrong body.
   - The method follows from what the client is owed, and the handler's signature
     says it: any number of frames or a reported reason, nothing, or the one
     answer it returns. A value beside the handler could contradict the signature,
     so there is none.
   - `handle_sub` takes one sub-kind of an opcode several features share, as a type
     of its own.
   - A timer runs on every step, in one of the named stages of
     `server/src/tick.rs`; the order of the stages is a contract.
   - Feature state, persistence and disconnect hooks register here as well.
3. **Feature state lives in a type-keyed store that the feature owns.** The type is
   private to the feature, so nothing else can reach it. `World` holds only core
   concepts (sessions, entities, blocks and layers, occupations) and does not list
   features. Reading another feature's state goes through its `api` module (ADR 0016).
4. **State filter and rate limits are data, not part of a registration.** The state
   filter is in `server/data/msgfilter.tsv`; the rate class is in the opcode table
   (ADR 0017). So each fact has one place.
5. **One program, two listeners.** Gateway and game-server listeners run in one process
   per shard. The hand-over uses a single-use ticket bound to the peer address
   and an expiry. The `Shard` trait and the ticket are the seam for a later split.
   The server starts without arguments, with defaults; `--config <file>` (TOML) is
   optional. Test helpers are admin commands behind the static feature `test-hooks`.
6. **Panics end the process.** A panic hook logs and aborts. A watchdog thread
   ends the process if the tick does not advance for 5 s. A supervisor restarts it
   (see ADR 0018).

## Consequences

- The world model stays hand-written. Cross-feature queries go through `api`.
- A single writer makes multi-entity changes atomic and ordered by construction,
  which a trade needs.
- No independent scaling of the gateway; large deployments need a later split
  along the `Shard` seam.
- Reverting: `bevy_ecs` as world storage, if the measured step time exceeds its
  limit twice, or if more than three features need the same query over foreign
  state. The registrar stays the interface in that case.
- Check: no `unreachable!` in handlers; a feature registers with one call; the
  structs in `world.rs` get no more fields (both counted in `scripts/ratchets.toml`);
  step time is measured before a limit is set.

## Amendment (2027-01-01): what was built

One thread steps the world, and the registrar is the only way in. These parts came out differently:

- **There are two limits for the frames of a connection** (decision 1): 256 may wait for the world
  ([`runtime.rs`](../../server/src/runtime.rs)), and 4,096 for the client
  ([`outbox.rs`](../../server/src/outbox.rs)), because a single step can send very many. Who passes
  one of them is cut off.
- **The ticket is bound to no address** (decision 5), only to the name of the account. It can be used
  once and runs out after 30 s ([`ticket.rs`](../../server/src/ticket.rs)).
- **The settings come from the environment** (decision 5). One that is needed and missing ends the
  start with a message. There is no `--config`. The head of [`main.rs`](../../server/src/main.rs)
  lists them.
- **The test helpers are commands on a Unix socket** (decision 5), which `BENCH_ADMIN` names, or
  in the console, and not a Cargo feature.
- **A panic of the world or of the store ends the process** (decision 6). One in the thread of a
  connection takes only that connection with it (`end_on_panic` in `runtime.rs`).
- **The watchdog waits longer** (decision 6). After 10 s without a step it says what the world is
  doing, because the world waits up to 5 s for its store. After 60 s it aborts, so that the system can
  keep the stacks of all threads. Time in which the machine slept does not count
  ([`watchdog.rs`](../../server/src/watchdog.rs)).

[ADR 0035](adr-0035-the-server-guards-itself.md) has the reasons for the times of the ticket and of
the watchdog.
