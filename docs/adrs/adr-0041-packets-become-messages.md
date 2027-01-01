# ADR 0041: A received packet becomes a message of its type

Date: 2026-10-05 (one dispatcher), 2026-12-07 (unread packets), 2026-12-24 (one way out)
Status: Accepted

This ADR writes down what the client does; it decides nothing new.

## Context

The server sends well over a hundred kinds of packets, and one packet can matter to
several parts of the client: a chat line goes to the chat window, to the speech bubble
and to the sound. The network code should know none of them.

Two kinds of loss were silent. A packet could be decoded and read by nobody. And each of
82 places that sent a packet found the connection and built the frame on its own.

## Decision

1. **The table `packets!` in [`packets/src/lib.rs`](../../packets/src/lib.rs) is the one
   place that binds an opcode to a type**, with its direction.
2. **Every received packet is sent on as a Bevy message of its own type.** One system,
   `dispatch_net_events`, does it for all types. A feature reads
   `MessageReader<ItsPacket>`, and any number of systems may read the same type.
3. **A reader changes state, and the window is painted from the state.** The window does
   not need the packet.
4. **A packet nobody reads is on a list.** `DECODED_UNREAD` in
   [`unread.rs`](../../client/src/plugins/net/unread.rs) names it, and the log warns at
   the first one. A test fails when a type without a reader is missing from the list, or
   when a type on the list has gained a reader.
5. **There is one way out**, `NetOut::send(packet)` in
   [`net/out.rs`](../../client/src/net/out.rs). Opcode and server come from the table. A
   type that only a server sends does not compile there.

## Consequences

- A new packet costs a type, a row in the table and a reader. The network loop does not
  change.
- A handler is tested by writing its message into an app; no connection is needed.
- Without a connection a packet is dropped with a line in the log. State that says a
  request is under way changes only once the packet is queued.
- `send_raw` stays for an opcode known only at run time. The ratchet `roher_rahmen` in
  [`scripts/ratchets.toml`](../../scripts/ratchets.toml) counts its uses.

## Alternatives

- **One dispatching system for each opcode**, as before 2026-10-05: about 250 systems
  read the whole packet stream in every frame, about 0.4 ms of mostly idle work.
