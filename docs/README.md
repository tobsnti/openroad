# Documentation

New here? Begin with [`architecture/`](architecture/README.md): what the parts are, how they fit
together and where to change something. What is new in each merge is in
[`../CHANGELOG.md`](../CHANGELOG.md), and what the game can do now is at the top of
[`../README.md`](../README.md).

The documentation openroad publishes is deliberately small: what a user needs to
run a build, what a contributor needs to work on the code, the decisions that
shaped the architecture, and the file/wire formats our own parsers implement.

Working notes — session reports, roadmaps, dashboards and reverse-engineering
evidence — are not published; see [`../CONTRIBUTING.md`](../CONTRIBUTING.md)
§ "What this repository does not publish" for why.

## Architecture
- [`architecture/README.md`](architecture/README.md) — the way in for somebody who sees the
  repository for the first time, and how these pages are kept
- [`architecture/08-glossary.md`](architecture/08-glossary.md) — the words in the code, those of
  the game and the German ones too
- [`architecture/01-context.md`](architecture/01-context.md) — what the project is, what stands
  around it, what it needs from the player and what it does not do
- [`architecture/02-building-blocks.md`](architecture/02-building-blocks.md) — the crates, their
  levels, and where something new goes
- [`architecture/03-runtime.md`](architecture/03-runtime.md) — what happens between client and
  server at a login, a blow, a purchase and a teleport
- [`architecture/04-server.md`](architecture/04-server.md) — the inside of the server: its
  threads, a step of the world, how a feature hangs in, what is stored
- [`architecture/05-client.md`](architecture/05-client.md) — how the client is built: its
  crates, the start, the scenes, the way of a packet
- [`architecture/05b-client-windows.md`](architecture/05b-client-windows.md) — how a window, a
  key press and a setting travel through the client
- [`architecture/05c-client-rendering.md`](architecture/05c-client-rendering.md) — how the
  client draws the world: the way of a frame, light, shadows, effects, shaders
- [`architecture/06-data.md`](architecture/06-data.md) — what is in which file of the game, and
  who reads it
- [`architecture/07-quality.md`](architecture/07-quality.md) — how we know that it works: the
  gate, the tests, what they need and what they cannot see
- [`architecture/09-process.md`](architecture/09-process.md) — the way of a change, from the idea
  to `main`, and how it is taken back

## Running and tooling
- [`RUNNING.md`](RUNNING.md) — running a downloaded build: unblocking the unsigned
  binary, the Linux runtime libraries, where your PK2 files and the archive key go,
  and a symptom/cause troubleshooting table
- [`pk2-structure.md`](pk2-structure.md) — PK2 archive structure overview
- [`bsr2glb.md`](bsr2glb.md) — BSR → glTF/FBX exporter (`make bsr2glb`)
- [`shard-export.md`](shard-export.md) — writes the tables of monsters and their
  drops from your own vSRO database backup (`cargo run -p shard_export`)
- [`cutscene-convert.md`](cutscene-convert.md) — how the intro cutscene is chosen and
  converted from your own `Media.pk2` at startup (`make cutscene convert`)
- [`launcher-film.md`](launcher-film.md) — recording the launcher frame by frame for a
  film (`OPENROAD_FILM`)
- [`perf-remote.md`](perf-remote.md) — remote perf inspection over the Bevy Remote
  Protocol (`make perf ...`), the GPU feature/limit switches, and worked examples of
  every measured lever

## Client architecture
- [`client-features.md`](client-features.md) — how a client feature hangs itself in:
  its folder, `FeaturePlugins`, the extension points in `client/src/core/`, the rules
  and the checks
- [`settings-live-apply.md`](settings-live-apply.md) — how a changed setting reaches
  its consumer without a restart, and the audit of every `ClientConfig` group
- [`options.md`](options.md) — the options window: its tabs, the edit session behind
  its four buttons, where a row keeps its value, keys, window positions, the import of
  the original's settings, and adding a row
- [`ui-windows.md`](ui-windows.md) — how a window is built from the original's layout
  data: adding one with `add_window`, `WindowSpec` and `Bind`, opening it, where it
  stands, the building blocks and the tests behind them
- [`audio.md`](audio.md) — how the client plays sound: the channels and the sound pane,
  where each sound comes from (`effectsound.txt`, animations, zones), sound in the room,
  and the deviations from the original

## Server architecture
- [`server-features.md`](server-features.md) — how a server module registers the client
  requests it acts on, its state and its timers
- [`server-database.md`](server-database.md) — the PostgreSQL database that keeps the
  accounts: making it, starting on it, backing it up and restoring it
- [`capacity.md`](capacity.md) — how many players one server carries, what costs the most
  in a step, and the connection limits

## Network protocol
- [`protocol/client-send-sites.md`](protocol/client-send-sites.md) — the 157 opcodes
  `sro_client.exe` can send, found by the gate/build/send shape in `.text`; gives the
  c2s side a denominator that does not come from our own ledger
- [`protocol/opcodes.md`](protocol/opcodes.md) — the opcode coverage ledger; `make ci`
  fails if it and the `packets!` macro in `packets/src/lib.rs` disagree
- [`net-framing.md`](net-framing.md) — the `SilkroadFrame` codec (6-byte header,
  `0x8000` encryption mask, padding), the inbound accumulator and `0x600D`
  massive-packet reassembly
- [`net-entity-spawn-0x3019.md`](net-entity-spawn-0x3019.md) — the group-spawn record,
  the one wire layout complex enough to warrant its own page

Every other payload layout is documented next to its type in `packets/src/**`.

## File formats
- [`original-vertex-shaders.md`](original-vertex-shaders.md) — the v1.188 client ships
  its vertex shaders as D3D **assembly source**, not compiled blobs: the constant
  register ABI, the technique/body split and the two-weight skinning path, read
  straight out of the user's install
- [`formats/README.md`](formats/README.md) — index of the format notes; each page
  describes what openroad's own parser reads and what was verified against a PK2
  corpus the user supplied

## Architecture decisions
ADRs live in [`adrs/`](adrs/) and are numbered:

| ADR | Subject |
|---|---|
| 0001 | Rust and Bevy |
| 0002 | PK2 access and the v1.188 basis |
| 0003 | Networking on public protocol knowledge |
| 0004 | User-supplied assets and install location |
| 0005 | Launcher GUI framework (iced) |
| 0006 | Floating world origin |
| 0007 | Stateful nav location |
| 0008 | Dungeon pipeline |
| 0009 | Clone, not replica — the reference doctrine |
| 0010 | Revert rationale |
| 0011 | GPU capability baseline |
| 0012 | Graphics presets and the configurable view range |
| 0013 | Where the server work lives |
| 0014 | One window renderer for all windows |
| 0015 | Server runtime: one writer, typed registrar |
| 0016 | Feature modules, cross-feature rules, extension points |
| 0017 | Wire identity: direction types, strict decoding, collection limits |
| 0018 | Persistence: one transaction per action, fail-closed |
| 0019 | Layers: worlds that lie over each other |
| 0020 | Connections are tasks on a few threads, tokio at the sockets only |
| 0021 | Positional sound and the distance curve |
| 0022 | The server reads the player's game files at its start |
| 0023 | Client and server walk by the same rules |
| 0024 | No request of a client may end the server |
| 0025 | Crates have levels, and the shared ones do without Bevy |
| 0026 | The client reads the archives directly, and a gap in them stops nothing |
| 0027 | One reader for every table, and a line that does not read is an error |
| 0028 | What no game file has comes from the owner's own database backup |
| 0029 | Sight is a square and the eight around it |
| 0030 | Quests come from the client's texts, and our own lists say what they leave out |
| 0031 | A known deviation of the server has a switch |
| 0032 | The gate runs on the developer's machine |
| 0033 | Old ways shrink by a ratchet |
| 0034 | The cost of a step is counted, and load comes from bots that speak the protocol |
| 0035 | The server guards itself: nothing may hold it up for long |
| 0040 | Scenes are states, and leaving one cleans up |
| 0041 | Packets become messages |
| 0042 | Net systems run without the HUD |
| 0043 | Keys are actions |
| 0044 | Texts and sounds come from the player's data |
