# ADR 0017: Wire identity: one opcode table with direction types, strict decoding, collection limits

Date: 2026-12-22
Status: Accepted

## Context

The `packets` crate holds one opcode table (`packets!`) and decodes strictly:
the handler must consume the whole body (`decode_exact`). That matches the
original client, which checks after every frame that the handler consumed the whole
body and terminates otherwise (see ADR 0013). But the table carries no identity:
direction is "documentation, not code" (a comment in `packets/src/lib.rs`), and
the inbound and outbound sections show the client's view only. A server handler
for a shared opcode such as `0x3091` would read the wrong body. Rate limits,
bulk-frame (massive) handling and state filtering would each need their own list
of opcodes.

Reading is also unbounded: a length field in a hostile frame can drive an
allocation of that size.

## Decision

1. **One table, one identity per row.** Each row carries: direction (c2s or s2c),
   service (gateway or game server), massive yes/no and, for c2s rows, a rate
   class and the link to the state filter (ADR 0016).
2. **Direction is a type.** The table implements the trait `C2s` or
   `S2c` for the packet type of each row. The server decodes only `C2s` and encodes only `S2c`; the client the reverse. A
   wrong direction is a compile error. The registrar and the client's single send
   path (`NetOut::send<P: C2s>`) take these bounds.
3. **Strict decoding stays.** `decode_exact` is required for every type. A packet
   that leaves bytes over is a decode error, not a warning.
4. **Every collection has a limit.** The derive macro refuses a collection field
   without a bound or an explicit `none` with a reason. A list the client sends
   takes the rule that limits it, because a server reads it from anyone. A list
   only the server builds says `none`: a number there would shut out a server
   that allows more than the original. Total size of a massive receive is capped
   (largest seen in recorded traffic times four, at least 1 MiB); above it the
   session is dropped. The rate budget is checked before decoding, so decoding is
   protected.
5. **Gold bytes name their witness.** Each packet's test bytes say whether they come
   from a recording of the original or from a public reconstruction, facts only.
   Only recorded bytes count as proof.
6. **One recording format.** One line per frame (timestamp, hex, direction,
   session id), written by the client's `packet_dump` and by the server's wire log.
   A table of opcodes for tools is generated from the opcode table, not kept by hand.
7. **Byte-exact toward the original.** The original client does not tolerate
   a body that is too long or too short, so the wire is not a place for
   modernisation (ADR 0009).

## Consequences

- One-time work: about 270 table rows get a direction; most follow from the
  opcode prefix, the rest by hand.
- The opcode table remains the single central list for the wire; each feature adds
  one line per opcode.
- Identity columns are additive. The direction types can be relaxed to a run-time
  check if they get in the way.
- Check: a ratchet counts packet tests with fixed bytes and no `Witness:` line
  (`bytes_ohne_zeuge`, may only fall; existing tests are not marked in bulk).
- Check: a ratchet counts rows without direction (must be 0); a round trip over
  the recorded frames must be byte-identical; compile-fail tests cover wrong
  direction and a missing collection bound.

## Amendment (2027-01-01): what was built

The table, the two types for the direction, the limits of the lists and the strict decoding are
there as decided ([`identity.rs`](../../packets/src/identity.rs)). A massive packet may have 1 MiB
([`stream.rs`](../../sro_net/src/stream.rs)). These parts came out differently:

- **Nothing reads the rate class yet** (decisions 1 and 4). What protects the server is the number
  of frames of one connection that may wait for the world (`INBOUND` in
  [`runtime.rs`](../../server/src/runtime.rs)). The chat counts its lines by itself.
- **There are two formats of a recording** (decision 6). The client writes a file for each opcode,
  and the server one for each session, with both directions in their order
  ([what runs when](../architecture/03-runtime.md)).
- **The list for people, [`opcodes.md`](../protocol/opcodes.md), is written by hand** (decision 6).
  `make opcodes` is red when it and the table disagree.
