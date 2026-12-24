# ADR 0018: Persistence: one transaction per action, ordered prefix, fail-closed, feature-owned tables

Date: 2026-12-22
Status: Proposed

## Context

The server keeps characters, items, and per-feature data in Postgres with a clean
relational schema (ADR 0009: PostgreSQL from the start). The world is a single
writer (ADR 0015), so writes can be ordered. Two questions remain: when is a reply
sent relative to the write, and what happens when a write fails.

The original server writes value-bearing actions to the database first and replies
afterwards. That is simple to reason about, but with a single writer it needs an
outgoing hold per action and a way to keep later frames waiting.

## Decision

1. **Schema ownership.** The core owns accounts, characters, items (global serial
   number) and inventory slots. Each feature owns its tables and migrations and
   announces them through the registrar. Column names are constants per table; a
   database test checks every operation against the schema. `jsonb` only for
   feature data without queries or integrity constraints (window positions, hotbar).
2. **One transaction per action.** Each handled action yields one change set
   (`trait Persist`, per feature, collected in `World::persist`). It is written
   as one transaction. Transactions run in action order (FIFO), on one storage
   thread with a bounded queue (10,000 transactions). Every state change in the
   server goes through `World::persist`; a ratchet counts direct store calls (must be 0).
3. **Consistent prefix.** After a crash the database holds a consistent prefix of
   the world's history: if a later action is there, so is every earlier one. This
   is what prevents duplicated items. Loads (login) go through the same queue, so a
   read sees every write queued before it; the result returns to the world as a
   message and the session waits in a `loading` phase meanwhile.
4. **Deliberate deviation from the original: no reply hold.** The server replies
   without waiting for the commit. Reason: the prefix gives the same safety against
   duplication with less machinery. On the wire this is only visible in timing.
5. **Fail-closed.** If a transaction fails, the world accepts no further action,
   the process logs and exits, a supervisor restarts it, and state is read from
   the database. Disconnecting only the affected session is not enough, because
   later transactions may build on the failed one. A full queue stops intake;
   full for more than 5 s is a failure.
6. **Snapshots of values** (position, HP/MP) are written every 60 s and on
   disconnect, through the same order.
7. **A test store.** A store interface with an in-memory implementation stays for
   tests; `--ephemeral` is for the test bench only.
8. **Item log.** Item movements that cross characters (a trade) are appended to
   an append-only table in the same transaction as the action.

## Consequences

- Cost: migrations per feature; the prefix guarantee fails if one state change
  bypasses `World::persist`.
- After a crash, actions from the last moments can be missing that the player had
  already seen confirmed. Position loses at most the snapshot interval; valuable
  items are never duplicated.
- Reverting: a per-action reply hold (a registrar kind "after commit") can be added
  if recordings show the original client depends on database-error replies.
- Check: a database test run (local container, loopback only) with a crash test
  (`kill -9` during a trade) that finds a consistent prefix.
