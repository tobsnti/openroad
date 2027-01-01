# ADR 0027: One reader for every table, and a line that does not read is an error

Date: 2027-01-01
Status: Accepted

This ADR writes down what the code does; it decides nothing new.

## Context

The tables of the game are text: a line for each row, and tabs between the columns. At first each
place that needed one took its lines apart by itself. There were 37 such places when we began to
count, and the server had its own. A column was a number in the code. A wrong number reads another
column, which is often a number too, so nobody notices. And a line that did not fit was skipped: a
thing was missing in the game, and nothing said why.

## Decision

1. **A table has a type for its row** in [`sro_textdata`](../../sro_textdata/src), with
   `#[derive(Row)]`. The type names the files, and its fields are the columns in their order.
2. **Only `Table` takes a line apart** ([`table.rs`](../../sro_textdata/src/table.rs)). What is a
   comment, a section or a broken-off line is known there and nowhere else.
3. **A line that does not read is an error** with the file, the line and the column. In the server
   it ends the start. In the client the table stays empty and the log says why, for a player is
   better off with a gap than without a game.
4. **One test reads all tables** of a folder and compares the number of their columns
   ([`data_run.rs`](../../sro_textdata/tests/data_run.rs)). It needs the player's files.
5. **Ratchets keep the old ways out:** they count hand-made readers in the client, and the count is
   zero ([quality](../architecture/07-quality.md)).

## Consequences

- A new table costs a type and a line in the test. A type that reads more columns than it says the
  table has does not compile.
- One bad line costs the whole table. This is meant: it is found at the next start and not by a
  player weeks later.
- The ratchet for lines taken apart by hand does not look at the server. There the review has to
  hold the rule.

## Alternatives

- **Skip the line and write a warning.** Nobody reads the hundredth warning, and the gap shows
  somewhere else.
- **A library for CSV.** The tables are none: they have comments and sections, a comma where others
  have the point, and quotes that run on over several lines.
- **Convert them once into a format of our own.** It is one more step, and a second copy that can
  be older than the first.
