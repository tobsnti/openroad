# Tables from the server database

The original server keeps some game data only in its shard database; the
client's `textdata` does not have it. `shard_export` writes the tables our
server uses from the user's own backup of that database to text files. The
server reads them with the same reader as the `textdata` tables.

```sh
cargo run -p shard_export -- "<folder>/SRO_VT_SHARD.bak" "<textdata folder>"
```

The textdata folder is the one `OPENROAD_TEXTDATA_DIR` names. The files are the
user's game data, like the rest of that folder: they never go into this
repository. A data manifest of the folder has to be written anew afterwards
(`data_manifest`).

| File | Table | Row type (`sro_textdata::nest`) | Holds |
|---|---|---|---|
| `refnest.tsv` | `Tab_RefNest` | `RefNest` | where monsters and NPCs come from: place, radius, number, time to the next one |
| `refhive.tsv` | `Tab_RefHive` | `RefHive` | nests that count together, such as the places of a unique monster |
| `reftactics.tsv` | `Tab_RefTactics` | `RefTactics` | which monster a nest makes, how far it sees and follows, whether it attacks first |
| `refaiskill.tsv` | `Tab_RefAISkill` | `RefAiSkill` | skills a monster casts at a share of its HP or at an interval |

Each file holds every column of its table, tab-separated, in UTF-16 like the
`textdata` tables, with the column names in a first line that starts with `//`.
A row of `refnest.tsv` is a row of `npcpos.txt`, with the numbers that file
lacks.

All four are optional. With the first three, each nest keeps as many monsters as
its row says, and a dead one is replaced after the row's delay
(`server/src/features/monster/life.rs`). How far its monsters stray, see and
follow, and whether they attack of themselves, is in the rows too
(`server/src/nest.rs`). A server without them runs on `npcpos.txt`: it has one
monster for each of its rows, and none attacks of itself. The server does not
read `refaiskill.tsv` yet.

## What the tool reads

It opens the backup as a plain file. It needs no database server, starts no
other program and opens no connection, and a ratchet
(`shard_export_netz_prozess`) keeps it so. The backup has to be uncompressed,
as the vSRO ones are. `tools/shard_export/src/backup.rs` explains how the
tables are found.

A page that the database gave back keeps its old rows in the backup. The tool
goes by the database's own map of the pages in use and leaves such pages out.

A table that is missing, or whose rows do not match its columns, is an error;
nothing is guessed. The tool reads every file back before it reports it.

## How it was checked

On the backup of a vSRO 1.188 server (2026-12-24), each table against a second
source:

- `refnest.tsv`: 16,563 rows. All 12,367 rows of `npcpos.txt` have exactly one
  nest with the same model, region and position. The headings of 8 NPCs are
  those in the captures, to within 1 of 65,536.
- `refhive.tsv`: 985 rows. The kind of all 14,141 nests that name a known
  monster or NPC agrees with `characterdata`.
- `reftactics.tsv`: 1,533 rows. The 15 tactics that OpenVSRO (e404152d5) knows
  by number as those of summoning monsters all belong to monsters of rarity 3
  (unique) or 8 in `characterdata`.
- `refaiskill.tsv`: 198 rows. `skilldata` has every skill, and `characterdata`
  gives 192 of them to the monster in question.
