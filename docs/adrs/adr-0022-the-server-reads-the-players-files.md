# ADR 0022: The server reads the player's game files at its start

Date: 2027-01-01
Status: Accepted

This ADR writes down what the server does; it decides nothing new.

## Context

The server needs the numbers of the game: how much a monster can take, how fast a character
walks, what a shop sells. The player's files have them in tables. A value typed into the code
is right for one set of files only, and nobody can check it.

Client and server must also agree. How long the record of a thing in a packet is depends on the
row of this thing. Where the two have different rows, the client reads the packet wrong.

## Decision

1. **The server reads its tables once, at the start,** from the folder in
   `OPENROAD_TEXTDATA_DIR`, into `RefData` ([`refdata.rs`](../../server/src/refdata.rs)). The
   folder is made from the player's `Media.pk2`. The ground and the walls come from `Data.pk2`,
   if `SRO_PK2_PATH` is set.
2. **The rows have the types that the client uses,** from the crate
   [`sro_textdata`](../../sro_textdata/src). So a column has its name in one place.
3. **The files are checked.** A `manifest.json` next to the folder has the size and the hash of
   each file. A listed file that is missing or changed ends the start. Without a manifest there
   is a warning ([`manifest.rs`](../../sro_textdata/src/manifest.rs)).
4. **What the files do not have stands in [`server/data/`](../../server/data).** The head of
   such a table says where its values come from.

## Consequences

- Other files make another game, without a change of the code.
- Nobody can run the server without the files of the game. Most tests can: they bring the few
  rows that they need.
- A changed table needs a restart.
- The server needs the files that its players have. Who changes a table on one side has to
  change it on the other.
- There is one step before the first start: unpack the tables
  ([how](../architecture/06-data.md#the-folder-of-the-server)).

## Alternatives

- **The numbers in the code.** Quick to write, but a wrong one is found only by playing, and
  the next one who reads it cannot tell where it came from.
- **All tables in a database.** They would have to be imported first, and there would be a
  second copy that can differ from what the clients have.
- **Read the archives, as the client does.** It saves the unpacking. But some tables are in no
  archive ([`shard-export.md`](../shard-export.md)) and have to lie next to the others.
