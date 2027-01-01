# ADR 0049: One question at a time

Date: 2026-12-31
Status: Accepted

## Context

Several features ask the player for a yes or no in the same box. Some questions come from
the player's own click, such as a sale. Others come from outside, such as the call of a
party leader. There was room for one question, and a new one took the place of the old one
without an answer. The call of a leader could remove the question of a sale. The sale then
waited for good, and every later quick sale did nothing.

## Decision

1. **Questions wait in a row** (`YesNo` in
   [`yes_no.rs`](../../client/src/plugins/hud/yes_no.rs)). One box is up, the next one follows
   when it is answered or taken back.
2. **Each feature that asks has a name, its `Asker`,** and at most one question in the row.
   If it asks again, the new question takes the place of its old one.
3. **The answer is a message with that name.** What a yes does stays with the feature. The
   box knows nothing about sales or parties.
4. **A question can be taken back** (`withdraw`), also while it waits. A call that is over
   is never shown.
5. **Every question has a number, and its box carries it.** A box that still fades out can
   not answer the question after it.

## Consequences

- A feature that asked gets an answer, unless it takes the question back, asks again or the
  player leaves the world.
- A question can appear late, when what it is about is over. The feature that asked has to
  withdraw it then.
- A new question costs a variant of `Asker` and a reader of `Answered`.
- Invitations and friend requests do not use this row. The server keeps one of them open
  at a time, so they have one slot of their own
  ([`petition.rs`](../../client/src/plugins/hud/petition.rs)).

## Alternatives

- **Show all boxes at once.** Enter and Escape would answer whichever is on top, and a box
  that appears from outside could take a key press meant for another.
- **Turn a question down while another is up.** The party leader's call would be lost
  without the player seeing it.
