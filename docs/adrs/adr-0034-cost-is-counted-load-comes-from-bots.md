# ADR 0034: The cost of a step is counted, and load comes from bots that speak the protocol

Date: 2027-01-01
Status: Accepted

This ADR writes down how the server is measured; it decides nothing new.

## Context

The server moves its world 30 times a second, on one thread. A step that takes too long holds up
every player. A change can make the step dearer, and no ordinary test notices.

A limit on its time looks like the right test. But a developer's machine does other things too:
there the slowest steps of one and the same build differed by a tenth to a fifth from run to run.
And the step is not all. Sockets, the cipher and the threads around the world cost something only
when somebody is really connected.

## Decision

1. **The test counts work, not time:** how often a step asks for memory, and how many packets it
   sends. With the same seed both are the same in every run. The limit is the measured count and a
   fifth more ([`step_budget.rs`](../../server/tests/step_budget.rs)). The test prints the time and
   warns, but time never makes it red.
2. **Time is measured on purpose,** with an example that plays thousands without a network
   ([`step_times`](../../server/examples/step_times/main.rs)). A result is written down with its
   date, its commit and its machine ([`capacity.md`](../capacity.md)).
3. **Load over the network comes from bots** ([`tools/swarm`](../../tools/swarm/README.md)). They
   log in as the client does, with the same crates for handshake, frames and packets, and then act
   by a scene.
4. **The bots connect only to a server on the same machine.** They are a tool for our own server.

## Consequences

- The gate says the same on a slow machine and on a fast one, and beside other work.
- A step can get slower with the same counts, by comparing more pairs for example. The test does
  not see this. The measurement does, and somebody has to run it.
- Who makes the step dearer on purpose raises the limit in the same change, and the review sees it.
- Bots and server read a packet with the same code. If that is wrong, both agree and nothing fails.
  Only a recording of the original shows it ([quality](../architecture/07-quality.md)).
- How many players do what at the same time is our estimate.

## Alternatives

- **A limit on the time.** It would be red by chance now and then, and people would learn to run it
  again until it is green.
- **Many real clients.** Each wants a window, a graphics card and much memory. One machine holds a
  few of them, not a thousand.
- **Only the example without a network.** It is good for the step, and blind for everything around
  it.
