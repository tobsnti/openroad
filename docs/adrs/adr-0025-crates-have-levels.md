# ADR 0025: Crates have levels, and the shared ones do without Bevy

Date: 2027-01-01
Status: Accepted

This ADR writes down how the workspace is built; it decides nothing new.

## Context

Client, server and tools share the packets, the file formats, the tables and the rules of
walking. The client runs on Bevy, a whole engine with a window, a renderer and sound. The
server needs none of it. But one line in a shared crate is enough to bring the engine into the
server, and no error of the compiler says so. It shows only as a build that got slower.

## Decision

1. **Each crate has a level:** 0 for the wire and the macros, 1 for formats, tables and rules, 2
   for libraries on top of Bevy, 3 for programs. A crate may use its own level and those below.
   A program never uses another program.
2. **Levels 0 and 1 and the server have no Bevy in their tree.**
3. **What the client wants from Bevy on a shared type stands behind the feature `bevy`** of that
   crate, and only the client switches it on. With it a packet is a message
   ([ADR 0041](adr-0041-packets-become-messages.md)).
4. **[`xtask/layers.toml`](../../xtask/layers.toml) is the list of the levels,** and
   `cargo xtask layers` holds the workspace against it in `make ci`. An exception is an entry
   with its reason. It has to go as soon as nothing needs it any more.

## Consequences

- A new crate needs its line in the list, or the check fails. So somebody has to say what it is.
- The server builds without the engine, and a test of a rule or a format does too.
- The shared crates use `glam` in the version that Bevy's math uses, so nothing has to be
  converted. When Bevy goes up, they go along.
- The same type can look different in two programs: with the feature it has more. The check
  therefore looks at each crate as if it were built alone.

## Alternatives

- **Leave it to the review.** The line that brings Bevy in looks harmless, and its effect is in
  another crate.
- **Only the small crates of Bevy in the shared ones.** The server would still have to follow
  every release of an engine that it does not use.
- **Two repositories.** A change of a packet would need two pull requests that fit together.
