# ADR 0029: Sight is a square and the eight around it

Date: 2027-01-01
Status: Accepted

This ADR writes down what the server does; it decides nothing new.

## Context

A client should be told only of what its player can see. Otherwise everybody hears of everybody,
and a full town is too much for the line.

The original client is strict about it. It takes it for an error to be shown a thing that it knows
already, and also to be told something about a thing that it does not know. So the server has to
remember for each client what it was shown.

## Decision

1. **The world is cut into squares of 320 units. One sees the square that one is in and the eight
   around it** ([`sight.rs`](../../server/src/sight.rs)). The original does the same: in our
   recordings nearly every monster that it showed was in these nine.
2. **Sight changes only when somebody comes, goes, or crosses into another square.** In between,
   nothing is worked out.
3. **The server keeps what each client was shown** ([`shown.rs`](../../server/src/shown.rs)). A
   thing is shown once, and it is taken back when it leaves the nine squares.
4. **A square belongs to a layer.** Who is in another copy of a dungeon is not seen ([ADR
   0019](adr-0019-world-layers.md)).

## Consequences

- The cost goes by who crosses a line and how many stand in the nine squares. A crowd in one place
  is the expensive case, and not a large world ([`capacity.md`](../capacity.md)).
- Something comes into sight 320 to 640 units away, by where in its square the player stands.
- Who walks to and fro on a line sees the things at the far edge come and go.
- A feature that wants to tell something to those who see it asks the world for them and works out
  no distance.

## Alternatives

- **A circle around each player.** It is rounder, but it needs the distance of every pair at every
  step, and a second, larger circle so that nothing flickers at its edge.
- **All in the same region.** This was the first version. A region is as large as 36 squares, and
  nobody saw past its border.
- **Send everything and let the client choose.** The line would carry the whole town, and a changed
  client would see everybody.
