# ADR 0020: Connections are tasks on a few threads; tokio at the sockets only

Date: 2026-12-30
Status: Accepted

## Context

The server gave an agent connection two threads, one that read and one that wrote,
and a gateway connection one (ADR 0015). That was chosen for up to 1,000 sessions:
the world and the gateway are synchronous, and an async runtime would have been a
new dependency. macOS allows a process 4,096 threads (`kern.num_taskthreads`), so
the server ended at about 2,040 sessions, whatever a world step cost. After every
command it also looked through all connections for frames to send.

The aim is now 10,000 sessions and more. And tokio has come into the tree with
`postgres` (ADR 0018).

## Decision

1. **A connection is one task** on tokio's threads, one for each core. The task does
   the handshake, which has one deadline as a whole, and then reads and writes side
   by side until one of the two ends. The place it takes and its session in the
   world go with it, however it ends, by a panic too.
2. **Only `runtime.rs` is async.** The world, the gateway and the storage thread
   stay synchronous, on ordinary threads (ADR 0015, 0018).
3. **A task never holds its thread.** The one request that has to wait, the login at
   the gateway (store, hash of the password, world), is answered on a thread for
   blocking work. There are four, and further logins wait in line; everything else
   on the title screen goes on.
4. **The world says who has something to send.** It keeps the sessions whose queue is
   not empty, and the loop looks at those only. The number of characters for the
   shard list is left where the gateway can read it, after each step.
5. **A client harms only itself, in both directions.** 256 frames of a connection may
   wait for the world. Towards the client a connection has what it is writing and
   one batch more; the rest stays in the session's queue of 4,096 frames. Beyond
   either limit it is cut off.

## What spoke against it

- A task that waits without `await` holds up every connection on its core, and the
  compiler does not say so. So there is little async code, in one file, and two
  tests with more waiting clients than there are threads.
- The operating system no longer shares the time out among the connections. tokio
  does, and only where a task awaits.
- A panic or a profile names the thread `network`, not the connection.

## Considered

- **Threads with small stacks:** less memory, the same limit.
- **`mio` or `polling`:** both are in the tree, and neither needs async. But what a
  connection does would be a state machine, and the deadlines, the waking from the
  world and the end by a panic would be ours to write. With tokio a connection stays
  a program that reads from top to bottom.
- **The original** has two threads for each processor on one completion port, for all
  connections [F OpenVSRO, e404152d5], and one thread for the world. This is the same
  shape.

## Consequences

- `tokio` is a direct dependency of the server. `Cargo.lock` gets one line and no new
  crate.
- The number of threads is fixed when the server starts. Every connection still takes
  a file descriptor: raise `ulimit -n` for many.
- Reverting is local to `runtime.rs`; the world does not know how its frames travel.
- Check: `a_hundred_clients_run_on_the_threads_of_none`,
  `clients_that_do_not_read_hold_nobody_up` and
  `logins_that_wait_hold_no_other_gateway_client_up` in `server/tests/runtime.rs`;
  `cargo run --release -p server --example idle_connections` prints what a connection
  costs.

## Amendment (2027-01-01): what was built

All of it is there as decided. [`runtime.rs`](../../server/src/runtime.rs) has more limits than
decision 5 names, among them how many connections one address may have on a listener
(`PER_ADDRESS`), and after how long a silent connection ends (`GATEWAY_IDLE`, `AGENT_IDLE`).
