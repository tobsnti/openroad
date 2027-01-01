# ADR 0018: Persistence: one transaction per action, ordered prefix, fail-closed, feature-owned tables

Date: 2026-12-22, revised 2026-12-24 (decisions 2, 3 and 5 as built)
Status: Accepted

## Context

The server keeps characters, items, and per-feature data in Postgres with a clean
relational schema (ADR 0009: PostgreSQL from the start). The world is a single
writer (ADR 0015), so writes can be ordered. Two questions remain: when is a reply
sent relative to the write, and what happens when a write fails.

The original server writes value-bearing actions to the database first and replies
afterwards. That is simple to reason about, but with a single writer it needs an
outgoing hold per action and a way to keep later frames waiting.

## Decision

1. **Schema ownership.** The core owns accounts, characters and items. An item is
   one row with a global serial number, its place, its owner and its slot, and no
   two items may share these three: the database itself refuses an item that is
   doubled. The world numbers a new item when the action that made it ends; from
   then on it keeps its number wherever it goes. Each feature owns its tables and
   migrations and announces them through the registrar. Column names are constants
   per table; a database test checks every operation against the schema. `jsonb`
   only for feature data without queries or integrity constraints (window
   positions, hotbar).
2. **One transaction per action, found by comparison.** An action is a request's
   handler, a step with all its timers, or the end of a session. When it ends, the
   world compares each character and storage the action touched with what the store
   has of it. The rows that differ, of all of these together, are one change set and
   one transaction (`server/src/persist/`). No module asks for anything to be
   stored, and none can forget it: a character is changed through
   `World::player_mut` alone, which marks it, and a storage through
   `World::storage_mut`. Transactions run in action order
   (FIFO), on one storage thread with a bounded queue (10,000 orders). The thread
   takes the store out of the world, so nothing else can reach it.
   Each change names the whole row it expects to find; one that finds another
   undoes its transaction. Each change set also moves a number in the database on
   by one. So a missing change set, a change by hand or a second server on the same
   database is found out by the next write.
3. **Consistent prefix.** After a crash the database holds a consistent prefix of
   the world's history: if a later action is there, so is every earlier one. This
   is what prevents duplicated items. Loads (login) go through the same queue, so a
   read sees every write queued before it; the result returns to the world as a
   message and the session waits in `Phase::Loading` meanwhile. An account is in
   the world once: it is held from that phase until its session has ended and its
   character is written, and another login gets the original's code for an account
   that is connected already.
4. **Deliberate deviation from the original: no reply hold.** The server replies
   without waiting for the commit. Reason: the prefix gives the same safety against
   duplication with less machinery. On the wire this is only visible in timing.
5. **Fail-closed.** If a transaction fails, the world accepts no further action,
   the process says why and exits with code 3, a supervisor restarts it, and state
   is read from the database. Disconnecting only the affected session is not enough,
   because later transactions may build on the failed one. A full queue stops
   intake; full for more than 5 s is a failure. A panic of the world or of the
   storage thread ends the process as well. One of a connection takes only that
   connection with it.
6. **Snapshots of values** (position, HP/MP) are written every 60 s and on
   disconnect, through the same order. They change all the time and are no reason
   to write; any other change of the character takes them along.
7. **A test store.** A store interface with an in-memory implementation stays for
   tests and the test bench. Both implementations keep the same rows and pass the
   same tests (`server/tests/pg_store.rs`). The server runs on the one in memory
   when `DATABASE_URL` is not set, which replaces the `--ephemeral` of ADR 0013, and
   warns at the start that nothing will outlive it.
8. **Item log.** What passes from one character to another (a trade, a sale at a stall)
   gets a line for each side in `item_log`, in the same transaction as the action. An
   item thrown away, picked up, given by the server or handed in for a quest gets one,
   too, with 0 for the other side. What a member puts into the storage of its guild or
   takes out gets one with the guild's number. Lines are only added, and they outlive
   the characters, guilds and items they name. What becomes of a character in its job
   stands in `job_log` in the same way.
9. **One server per database.** A server holds a lock on its database as long as it
   is connected. The next one waits for it, 5 s at most, before it reads anything:
   one that was killed may have left its last transaction running there.

## Alternatives

- **Each module says what to store** (`trait Persist` per feature, the first version
  of decision 2). Every place that changes a character would need a second line,
  and one that is forgotten shows up as a duplicated item, not as an error.
- **Whole characters written on every change.** Simpler than comparing rows, but a
  purchase would rewrite some hundred rows.

## Consequences

- Cost: migrations per feature, and a comparison for each character an action
  touches. With 64 stacks and 60 skills it takes less than 0.4 µs for one that did
  not change and less than 4 µs for one that did; the step budget stays as it was.
  Postgres in a container did 450 to 1,050 change sets a second.
- What a feature keeps (a party, a countdown) ends with the process. One that needs
  it longer gives it tables and has it compared the same way (`Registrar::persist`).
  All of it is read when the server starts and stays in memory.
- After a crash, actions from the last moments can be missing that the player had
  already seen confirmed. Position loses at most the snapshot interval; valuable
  items are never duplicated.
- Reverting: a per-action reply hold (a registrar kind "after commit") can be added
  if recordings show the original client depends on database-error replies.
- Check: `make gate db` kills a server in the middle of its work (`kill -9`), five
  times over, and finds whole actions only and none missing.

## Amendment (2027-01-01): what was built

All of it is there as decided, but for two details:

- **No table uses `jsonb`** (decision 1). The quickslots are rows as well
  (`server/src/features/settings/migrations/`).
- **The supervisor is not a part of the repo** (decision 5). Whoever runs a server brings one
  ([the server's database](../server-database.md)).
