# Data: where everything comes from

The code has the rules. Models, sounds, windows, texts and most numbers come from the files of the
game, which the player has. This page shows what is in which file, who reads it, and where something
new belongs. What the bytes of a file mean is in [`formats/`](../formats/README.md).

One idea is behind all of it: **what the files have is read from them, and not written into the
code.** So it is right in the player's language and for the player's files, and everybody can check
it ([ADR 0044](../adrs/adr-0044-texts-and-sounds-from-the-players-data.md),
[ADR 0014](../adrs/adr-0014-one-window-renderer.md)).

## The picture

```mermaid
flowchart LR
    media[("Media.pk2")]
    rest[("Map.pk2<br/>Particles.pk2<br/>Music.pk2")]
    data[("Data.pk2")]
    backup[("backup of a<br/>server's database")]
    folder["folder of tables"]
    assets["assets/"]
    ours["server/data/"]
    client["client"]
    server["server"]
    rest -- "ground, effects, music" --> client
    assets -- "our shaders, cursors, fonts" --> client
    media -- "windows, tables, texts" --> client
    data -- "models, sounds" --> client
    data -- "ground, walls" --> server
    media -- "pk2_unpack" --> folder
    backup -- "shard_export" --> folder
    folder -- "tables" --> server
    ours -- "our tables, built in" --> server
```

The client opens the archives as they are. The server reads its tables from a folder, where those
that are in no archive lie next to the others.

## The archives

| Archive | Name in the client | What is in it |
|---|---|---|
| `Media.pk2` | `media://` | the tables and texts (`server_dep/silkroad/textdata/`), the layouts of the windows (`resinfo/`, `res_ui/`) and their pictures (`interface/`, `icon/`), maps, fonts |
| `Data.pk2` | `data://` | models and their sounds, where one can walk (`navmesh/`), dungeons (`dungeon/`) |
| `Map.pk2` | `map://` | the ground and what stands on it, region by region, and the sky |
| `Particles.pk2` | `particles://` | effects |
| `Music.pk2` | `music://` | music |

`sro_formats/src/pk2/` opens an archive with the player's key and finds a file in it, however its
name is written, large or small. `SroAssetPlugin` in `client/src/plugins/assets/sro.rs` gives each
archive to Bevy under its name. So `data://` and a path is an asset like any other, and nothing is
unpacked. A picture or a sound that the archive does not have becomes a placeholder, and the log
says which ([ADR 0026](../adrs/adr-0026-the-client-reads-the-archives-directly.md)).

## From a number to what one sees

A packet has no names and no files in it, only numbers. Such a number is a **ref id**, and a row of
a table says what it stands for.

```mermaid
flowchart LR
    id(["ref id in a packet"])
    region(["region that comes into sight"])
    row["its row in characterdata<br/>or itemdata"]
    o2[".o2: what stands there"]
    texts["table of names"]
    bsr[".bsr: a model"]
    bms[".bms: meshes"]
    bsk[".bsk: skeleton"]
    ban[".ban: animations"]
    bmt[".bmt: materials"]
    ddj[".ddj: pictures"]
    id --> row
    row -- "key" --> texts
    row -- "path" --> bsr
    row -- "path of the icon" --> ddj
    region --> o2
    o2 -- "number in object.ifo" --> bsr
    bsr --> bms
    bsr --> bsk
    bsr --> ban
    bsr --> bmt
    bmt --> ddj
```

- A `.cpd` stands in the place of a `.bsr` where a thing is made of several models.
- A file is loaded when something needs it. It stays for a short time after the last one that used
  it has gone (`client/src/plugins/asset_residency.rs`).
- The server needs no pictures. It reads the meshes for walking and the dungeons of `Data.pk2`
  (`server/src/ground.rs`), so that it knows the same walls as the client.

## The tables

Client and server share the readers of the tables, the crate `sro_textdata`. A table has a type for
its row there, and `#[derive(Row)]` reads the columns in the order of the fields. So a column has
its name in one place. A short example is `sro_textdata/src/quotation.rs`.

- **No row is skipped in silence.** A line that does not read is an error that names the file, the
  line and the column ([ADR 0027](../adrs/adr-0027-one-reader-for-every-table.md)).
- **No second way.** `make ratchets` counts where the client takes a line apart, decodes a text or
  puts a `media://` path together by itself, and lets no new place in.
- **The client** reads all its tables once, when the loading scene begins, into the resource
  `Tables` (`client/src/plugins/textdata.rs`). One that does not read stays empty, and the log says
  why.
- **The server** reads its tables at the start into `RefData` (`server/src/refdata.rs`). A line that
  does not read ends the start.
- **Both need the same tables.** How long the record of a thing in a packet is depends on its row
  (`SpawnTables` in `sro_textdata/src/spawn.rs`). Where the server has another row than the client,
  the client reads the packet wrong.

### The folder of the server

`OPENROAD_TEXTDATA_DIR` names it. It is made from the player's files
([ADR 0022](../adrs/adr-0022-the-server-reads-the-players-files.md)):

```sh
cargo run -p tools --bin pk2_unpack -- --pk2 <folder>/Media.pk2 --out <new folder> \
    --prefix server_dep/silkroad/textdata/
cargo run -p shard_export -- <backup> <textdata folder>        # if you have a backup
cargo run -p tools --bin data_manifest -- <textdata folder>
```

`shard_export` adds what only the database of a server has: where monsters come from and what they
drop ([ADR 0028](../adrs/adr-0028-tables-from-the-owners-backup.md)). What the server does without
these tables is in [`shard-export.md`](../shard-export.md).

`data_manifest` writes `manifest.json` next to the folder, with the size and the SHA-256 of every
file. The server compares them at each start. A listed file that is missing or changed ends the
start; without the manifest there is a warning. A missing file shows nowhere else: its table is
empty.

## What we write ourselves

| What | Where | Who writes it | In the repository |
|---|---|---|---|
| Which quests the server gives, when something opens, what the state of a character forbids, where the server differs from the original on purpose | `server/data/`, built into the program | we, by hand | yes |
| Shaders, cursors, grass, fonts, the layouts of our own windows | `assets/` | we, by hand or with a tool in `tools/src/bin/` | yes |
| The key of the archives, the address of a server, graphics | `config.yaml`, a copy of `config.example.yaml` | the player | no |
| What the player sets in the options window | `user_settings.yaml` | the client ([`options.md`](../options.md)) | no |
| Accounts, characters, items, guilds | PostgreSQL | the server ([`server-database.md`](../server-database.md)) | no |
| Each packet that came or went | `packet_dump/`, and the folder in `OPENROAD_WIRE_LOG` | the client, and the server | no |

A table in `server/data/` says in its head what its columns are and where its values come from. The
lists of the quests have only what the texts of the client leave out
([ADR 0030](../adrs/adr-0030-quests-come-from-the-clients-texts.md)).
`server/data/original_fehler.toml` has the places where the server differs on purpose, and
`OPENROAD_ORIGINAL` sets single ones back to the way of the original
([ADR 0031](../adrs/adr-0031-a-known-deviation-has-a-switch.md)).

## Which data was it?

A test with the files of the game proves something for the files that it ran with. So each set has a
stamp:

- The client writes `PK2 stamp:` at its start, and `data_manifest --pk2 <folder>` writes the same.
- The server writes the stamp of its `manifest.json`.
- `scripts/stamp.py` makes one line of both for the text of a pull request.

A test that needs these files is marked `#[ignore]`, with the variable that it reads, or skips
itself and says so. All others bring the few rows that they need, so `make test` runs without the
files of the game.

## Where does it go?

| You want to add | Where |
|---|---|
| a table of the game | its row type in `sro_textdata/src/`, a line in `sro_textdata/tests/data_run.rs`, which reads every table of the folder, and a field in `Tables` or `RefData` |
| a column that nobody has read so far | a field in the row type, where a `skip` stands now |
| a table that only a server's database has | `tools/shard_export/src/main.rs`, its row type in `sro_textdata/src/`, and a line in [`shard-export.md`](../shard-export.md) |
| a file format | a parser ([building blocks](02-building-blocks.md#where-does-it-go)) and a page in [`formats/`](../formats/README.md) |
| a text on the screen | its key in the game's tables ([ADR 0044](../adrs/adr-0044-texts-and-sounds-from-the-players-data.md)) |
| a window | its layout in the game's files ([`ui-windows.md`](../ui-windows.md)) |
| a number of the server that no file has | a table in `server/data/`, or a constant; either says where the number comes from |
| an option for the player | [`options.md`](../options.md) |
