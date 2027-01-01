# ADR 0031: A known deviation of the server has a switch

Date: 2027-01-01
Status: Accepted

This ADR writes down what the server does; it decides nothing new.

## Context

OpenRoad is a clone and not a replica ([ADR 0009](adr-0009-clone-not-replica.md)). Now and then the
original disagrees with itself: its stores pay another price than the one that the client shows.
Our server then takes the way that fits the client. Some may still want the way of the original,
because they are used to it or because they compare the two servers. A comment in the code does not
help them.

## Decision

1. **Such a place is an entry in
   [`original_fehler.toml`](../../server/data/original_fehler.toml):** its name, what it changes,
   what shows the way of the original, and which way the server goes unless told.
2. **`OPENROAD_ORIGINAL` names the entries that go the way of the original,** and it is read at the
   start. A name that the file does not have ends the start
   ([`original.rs`](../../server/src/original.rs)).
3. **The code asks for the switch in one place,** and both ways stand there next to each other
   ([`price.rs`](../../server/src/features/npc/price.rs)).
4. **What nobody wants back gets no switch.** Where the reason is not plain from the code, a
   comment there gives it.

## Consequences

- The file shows in one place what can be switched, for those who run the server and for those who
  test it.
- Both ways have to work, and a test goes both.
- A switch holds for the whole server and until the next start.
- For the look of the client there is the same idea, with a key of the style
  ([ADR 0046](adr-0046-style-keys-for-deviations.md)).

## Alternatives

- **One switch for everything.** Who wants the old prices would also get every other fault back.
- **A Cargo feature for each place.** One would need two builds to compare them.
- **Always do what the original does.** Then the server would pay another price than the client
  shows, and we would know it.
