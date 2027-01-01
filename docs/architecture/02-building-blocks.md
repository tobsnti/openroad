# Building blocks

Which crates the workspace is made of, what each is for, and which may use which. Read
[the context](01-context.md) first if you do not know the programs yet.

## The picture

Client and server never use each other. What both must know alike is in libraries that both
use: the packets, the wire, the walking, the tables and the files.

```mermaid
flowchart LR
    client["client"]
    server["server"]
    own["sro_ui<br/>sro_layout<br/>bevy_pk2"]
    both["packets<br/>sro_net<br/>sro_nav<br/>sro_textdata<br/>sro_formats"]
    client -- "windows, assets" --> own
    client -- "same rules, same data" --> both
    server -- "same rules, same data" --> both
```

## The programs

| Crate | What it is | Uses |
|---|---|---|
| `client` | The game's client on Bevy: scenes, windows, sound, the network | `packets`, `sro_net`, `sro_nav`, `sro_textdata`, `sro_formats`, `sro_layout`, `sro_ui`, `bevy_pk2` |
| `server` | The game server, the program `openroad-server` | `packets`, `sro_net`, `sro_nav`, `sro_textdata`, `sro_formats`, `sro_macro` |
| `launcher` | A window with the news and a start button, on `iced` ([ADR 0005](../adrs/adr-0005-launcher-gui-framework-iced.md)). It starts the client as a program of its own | `bevy_pk2` |
| `tools` | Command-line tools, one file or folder each in `tools/src/bin/`: unpack an archive, count a field over all files, convert a model | `packets`, `sro_textdata`, `sro_formats`, `bevy_pk2` |
| `tools/shard_export` | Writes tables out of a server's database backup ([`shard-export.md`](../shard-export.md)) | `sro_textdata` |
| `tools/swarm` | Bots that log in over the network, to fill the world | `packets`, `sro_net` |
| `xtask` | Checks of the repository itself, `cargo xtask layers` and `cargo xtask features` | nothing |

## The libraries

An arrow means "uses".

```mermaid
flowchart TB
    subgraph l2 ["Level 2: with Bevy"]
        sro_ui["sro_ui"]
        bevy_pk2["bevy_pk2"]
    end
    subgraph l1 ["Level 1: the game's data, without Bevy"]
        sro_layout["sro_layout"]
        sro_nav["sro_nav"]
        sro_formats["sro_formats"]
        sro_textdata["sro_textdata"]
    end
    subgraph l0 ["Level 0: the wire, without Bevy"]
        packets["packets"]
        sro_net["sro_net"]
        sro_macro["sro_macro"]
        sro_macro_derive["sro_macro_derive"]
    end
    sro_ui --> sro_layout
    sro_ui --> sro_textdata
    bevy_pk2 --> sro_formats
    sro_nav --> sro_formats
    sro_formats --> sro_textdata
    sro_layout --> sro_textdata
    sro_textdata --> packets
    sro_textdata --> sro_macro_derive
    packets --> sro_macro
    packets --> sro_macro_derive
```

| Crate | What it is | Read first |
|---|---|---|
| `packets` | Every packet as a type, and one table that gives each its opcode, its direction, its server and its rate class | the table `packets!` in `packets/src/lib.rs`, the columns in `packets/src/identity.rs` |
| `sro_net` | The wire below the packets: frames, checksums, encryption, the handshake of both sides. It opens no socket itself | `sro_net/src/frame.rs`, [`net-framing.md`](../net-framing.md) |
| `sro_macro`, `sro_macro_derive` | The traits that turn a type into bytes and back, and their derive macros. `Row`, the derive for a table's row, is here too | `sro_macro_derive/src/lib.rs` |
| `sro_textdata` | The rows of the game's tables, each column named in one place, and the one reader and decoder for them | `Table` in `sro_textdata/src/table.rs` |
| `sro_formats` | Parsers of the game's binary files: archives, models, animations, ground, dungeons | `sro_formats/src/lib.rs`, [`formats/`](../formats/README.md) |
| `sro_nav` | The rules of walking: which surface somebody is on, what stops a step, how high he stands | `Walk` and `NavMeshes` in `sro_nav/src/lib.rs`, [ADR 0007](../adrs/adr-0007-stateful-nav-location.md) |
| `sro_layout` | The game's window layouts of both kinds, read into one tree | `sro_layout/src/tree.rs` |
| `sro_ui` | Windows on Bevy UI, built from that tree | `sro_ui/src/windows.rs`, [`ui-windows.md`](../ui-windows.md) |
| `bevy_pk2` | An archive as a source of assets for Bevy | `bevy_pk2/src/reader.rs` |

## Who may use whom

The levels are data, in `xtask/layers.toml`
([ADR 0025](../adrs/adr-0025-crates-have-levels.md)). `make layers` compares them with what cargo
knows about the crates (`xtask/src/layers.rs`) and fails if one of these rules is broken:

1. **Down or sideways, never up.** A library uses crates of its own level or a lower one.
2. **A program uses no other program.** Programs are level 3. What two of them need is a
   library.
3. **What is marked `bevy_frei` builds without Bevy**, with everything it depends on. These are
   all crates of level 0 and 1, and `server`, `tools/shard_export`, `tools/swarm` and `xtask`.
4. **Every crate has an entry.** A new one without a level fails the check.

An exception is an entry `[[erlaubt]]` with its reason, and one that is no longer needed fails
the check as well.

Two libraries offer Bevy as an option, the Cargo feature `bevy`: `packets` and `sro_textdata`.
Only the client turns it on. Every packet is then a message of Bevy, and the tables of
characters, items and skills can be loaded as its assets. The server gets the same types
without the engine: it builds a small part of the crates that the client needs
([ADR 0013](../adrs/adr-0013-server-crate.md)).

Inside a program the unit is the feature, a folder for one thing that a player can name
([ADR 0016](../adrs/adr-0016-feature-modules.md)): [`server-features.md`](../server-features.md),
[`client-features.md`](../client-features.md).

## Where does it go?

| You want to add | Where |
|---|---|
| a packet | its type in `packets/src/`, by its area, and a row in `packets!` (`packets/src/lib.rs`); then the ledger [`opcodes.md`](../protocol/opcodes.md), or `make opcodes` fails |
| a table of the game | a module in `sro_textdata/src/` with `#[derive(Row)]` |
| a binary format of the game | a parser in `sro_formats/src/`; the client wraps the result in an asset of its own under `client/src/assets/` |
| a rule that client and server must compute alike | a crate of level 1, as `sro_nav` does it ([ADR 0023](../adrs/adr-0023-client-and-server-walk-by-the-same-rules.md)) |
| something a player can name | a folder in `server/src/features/` and one in `client/src/features/` |
| a widget that several windows need | `sro_ui/src/` |
| a command-line tool | a file in `tools/src/bin/` |
| a crate | the folder, the list of members in `Cargo.toml` and its level in `xtask/layers.toml` |
