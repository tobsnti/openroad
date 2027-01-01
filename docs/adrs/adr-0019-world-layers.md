# ADR 0019: Layers: worlds that lie over each other

Date: 2026-12-28
Status: Accepted

## Context

The original gives a group a dungeon of its own, a fortress war its own battlefield, and
a match its own arena: 94 worlds in the user's `gameworlddata.txt`, 81 of them with up to
400 copies at a time. The copies of a world have the same regions and coordinates, and
some worlds share theirs with the open world. Up to now the server had one world, and a
place in it was a region and three coordinates.

Forgotten World, the arenas, the fortresses and the rooms of some quests all need it. If
each of them kept its groups apart by itself, every rule that asks "who is near?" would
have to ask each of them.

## Decision

1. **A place names its layer.** `store::Position` has one more field, `layer`
   (`server/src/layer.rs`). Its default, `Layer::SHARED`, is the world everybody shared so
   far. Any other layer is one copy of one world of `gameworlddata.txt`.
2. **Two things alone know what a layer means.** `walk::distance` is infinite between two
   layers (with it `air_distance`, and `on_one_floor` is false), and the squares of the
   sight (`sight::Square`) belong to a layer. Sight, reach, attacks, loot, chat nearby and
   the monsters' senses all ask one of these two. No module compares layers itself. Whoever
   measures between two bodies does it from place to place, not between two points in
   world coordinates, for a `Point` has no layer.
3. **Nobody names the shared world.** A place from the user's data is `Position::at(..)`,
   one that follows from another is `Position { x, ..other }` and stays in that one's
   layer. Only who puts something into a copy writes `in_layer(..)`.
4. **No layer is stored.** A character keeps in memory where it was when it went into one
   (`Character::outside`), and that is its place for the store
   (`Character::lasting_place`). After a restart, a crash or a logout it stands there
   again. The places a character may go back to, where it died and where it used a return
   scroll, are taken from the same place. The original does both [F OpenVSRO, e404152d5].
5. **Clients are told the layer they always were:** 0x00010001, world 1 and its one layer,
   in the character's record and behind the place of a member of a party or an academy. In
   a copy these say its world and its number, and a map leaves out who is elsewhere.

In the shared world nothing changes, neither a frame nor the course of anything.

## Limits

- A layer has the ground of its regions. A copy whose walls differ from the open world's
  needs more than this.
- The original also stores a place in the worlds that have one layer only, such as the
  fortresses. Here who logs out in a fortress comes back in front of it. If that is not
  wanted, those worlds need a column in the store.
- Nothing here opens or closes a copy, fills it with monsters or takes characters home.
  That comes with the first feature that needs it.

## Alternatives

- **One `World` per copy.** Clean at first sight, but chat, parties, guilds, trades and the
  store span all copies, so half of the world would have to be taken out of it again.
- **Copies as regions of their own**, numbered above the real ones. Then no rule changes at
  all. But the region is on the wire and picks the ground, the names and the music, so every
  frame and every look into the data would have to translate it, and one that is forgotten
  crashes a client.
- **Copies far apart in world coordinates**, as the dungeons lie beyond the land. An `f32` is
  too coarse there: the 32 dungeons already use the room there is.
- **Each feature keeps its groups apart.** See above: every rule about "near" would have to
  know every such feature.

## Consequences

- A `Position` is 4 bytes larger, and a square 8.
- A test puts a character into a copy with `place.in_layer(Layer::copy(63, 1))`.
- Reverting: the field and the two checks go, and with them whatever uses a copy. The store
  has nothing of it.

## Amendment (2027-01-01): what was built

The layers are there as decided. Copies are opened and closed now
([`copies.rs`](../../server/src/features/travel/copies.rs)): who opens one says how long it is
there, and when its time is up, everybody in it goes back to their lasting place. One part came out
differently:

- **Some modules do look at the layer** (decision 2), for two questions that are not about distance:
  who is in this copy, and is this the shared world at all. A reverse return scroll, for one, does
  not work in a copy.
