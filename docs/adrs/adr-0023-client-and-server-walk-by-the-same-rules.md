# ADR 0023: Client and server walk by the same rules

Date: 2027-01-01
Status: Accepted

This ADR writes down what client and server do; it decides nothing new.

## Context

On a click the client lets the player's character walk at once. It does not wait for an answer,
or every step would lag behind the mouse. The server walks the same character through its own
world, and its word counts for everybody else. Where the two judge a wall differently, the
player stands in one place on his screen and in another for all others.

Monsters have no client. Without walls in the server they come through houses.

## Decision

1. **The rules of walking are one crate, [`sro_nav`](../../sro_nav/src/lib.rs):** which surface
   somebody is on, what stops a step, how high they stand
   ([ADR 0007](adr-0007-stateful-nav-location.md)).
2. **The crate has no data.** It asks for them through the trait `NavMeshes`. The client
   answers from the assets that it has loaded
   ([`raycast.rs`](../../client/src/plugins/nav/raycast.rs)), the server from the player's
   `Data.pk2` ([`ground.rs`](../../server/src/ground.rs)).
3. **The client tests the walls for its own character only.** All others go where the server
   says, and the client gives them only the height of the ground.
4. **The server ends a walk at the first wall** and tells everyone who sees it
   ([`walking.rs`](../../server/src/features/movement/walking.rs)). It asks the same rules for a
   monster, for a shot, and for where a leap or a push ends.

## Consequences

- A change of a rule holds for both sides at once, and its tests need neither a window nor a
  server.
- The server keeps the ground of its regions in memory. Without `SRO_PK2_PATH` its world is
  flat and has no walls.
- The crate does without Bevy, so that the server can use it
  ([ADR 0025](adr-0025-crates-have-levels.md)).

## Alternatives

- **The server believes the client.** Then a changed client walks through every wall, and the
  monsters still have none.
- **Rules of its own for the server.** They would be the same on the first day only.
- **A coarse map of free squares for the server.** It is small and quick, but its edges lie
  elsewhere than the walls on the screen.
