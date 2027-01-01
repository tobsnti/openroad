# ADR 0024: No request of a client may end the server

Date: 2027-01-01
Status: Accepted

This ADR writes down what the server does; it decides nothing new.

## Context

One thread has the whole world ([ADR 0015](adr-0015-server-runtime.md)). When it panics in the
middle of a change, half of the change may be done: an item has left one bag and is not yet in
the other. Nobody can say what else is wrong, and the next save would keep it. So the server
ends, and everybody is out of the game.

This makes every panic that a request can cause a switch with which one client turns off the
server. A client can be broken or changed, and it can send anything.

## Decision

1. **A panic of the world or of the store ends the process.** A panic in a connection ends this
   connection only (`end_on_panic` in [`runtime.rs`](../../server/src/runtime.rs)).
2. **Nothing in a request is taken for true.** It has to read as its packet to the last byte,
   and the state of the character has to allow it ([ADR 0016](adr-0016-feature-modules.md)). A
   number in it that names a thing is looked up, and the handler deals with the case that
   nothing is there.
3. **A refused request changes nothing, and its client stays connected.** If it was refused
   before it reached its handler, the event `c2s.rejected` says what came and why.
4. **An `expect` is for what the server itself made true,** and its text says what that is.
5. **A test sends whatever comes to mind.** In [`monkey.rs`](../../server/tests/monkey.rs) four
   clients send requests with likely and unlikely values to a server with all its modules. The
   gate runs it in a small world. With the player's files it is run by hand.

## Consequences

- A handler has lines for cases that no honest client brings about.
- A run of the test repeats by its seed, and a failure prints the last requests.
- The test finds faults, but it cannot prove that there are none. If the server does end, what
  was stored is whole ([ADR 0018](adr-0018-persistence.md)).

## Alternatives

- **Catch the panic and go on.** The game would run on with a world that may be half changed,
  and the next save would keep that.
- **End only the connection that sent the request.** The damage is in the world and not in the
  connection, so it would stay.
