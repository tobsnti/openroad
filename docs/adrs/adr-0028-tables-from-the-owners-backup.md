# ADR 0028: What no game file has comes from the owner's own database backup

Date: 2027-01-01
Status: Accepted

This ADR writes down what the code does; it decides nothing new.

## Context

Where monsters come from and how many, what they drop and how often, when it rains: no client needs
to know this, so no archive has it. The original server keeps it in its database. To play like the
original, our server needs these numbers, and there are many thousands of them.

## Decision

1. **The tool `shard_export` reads the tables from a backup of that database,** which the owner of
   the server has ([`tools/shard_export/`](../../tools/shard_export/src/main.rs)). It reads the
   bytes of the file. It needs no database program, starts none and opens no connection. A ratchet
   holds the last two.
2. **It writes them like tables of the game,** into the same folder. So the same reader takes them,
   with a type for each row ([ADR 0027](adr-0027-one-reader-for-every-table.md)).
3. **All of them are optional.** Without them the server runs on what the client's tables have and
   on what we measured. [`shard-export.md`](../shard-export.md) says for each table what changes.
4. **The repository has the types and no rows.**

## Consequences

- With a backup the server plays closer to the original than without one. Both ways have to work,
  and the tests bring rows of their own for both.
- A new table costs a type, a line in the tool, and a sentence about what happens without it.
- The tool reads an uncompressed backup, and only tables as old as those of this game. What it does
  not find, it says ([`backup.rs`](../../tools/shard_export/src/backup.rs)).

## Alternatives

- **Ask a running database.** The owner would have to install and start a large program, only to
  copy a few tables once.
- **Measure everything.** We do so where there is no table. But what drops once in ten thousand
  times takes very long to measure.
- **Choose numbers that feel right.** They would be ours, and nobody could check them.
