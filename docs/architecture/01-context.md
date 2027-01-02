# Context

What OpenRoad is, what stands around it, what it needs from the player and what it does not
do. How it is built inside begins with [the building blocks](02-building-blocks.md).

## What it is

OpenRoad is two programs: a client for the online game Silkroad Online v1.188, written in Rust
with the engine Bevy, and a game server. Both are written from scratch. The client draws the
game out of the player's own files. The server holds the world: who stands where, who hits
whom, who owns what.

It is a clone and not a replica. The original and its data decide what we cannot know
otherwise, and a deliberate improvement is welcome if the reason is stated
([ADR 0009](../adrs/adr-0009-clone-not-replica.md)).

## What stands around it

```mermaid
flowchart TB
    player(["Player"])
    operator(["Operator"])
    subgraph openroad ["OpenRoad"]
        launcher["Launcher"]
        client["Client"]
        server["Server"]
        export["shard_export"]
    end
    other["Another v1.188 server"]
    archives[("PK2 archives<br/>of the player")]
    tables[("Folder of tables")]
    db[("PostgreSQL")]
    backup[("Backup of a<br/>server's database")]

    player --> launcher
    player --> client
    operator -- "settings, commands" --> server
    launcher -- "starts" --> client
    client <-- "packets of v1.188" --> server
    client <-. "the same packets" .-> other
    archives --> launcher
    archives --> client
    archives -- "ground, walls" --> server
    tables --> server
    server <--> db
    backup --> export
    export --> tables
```

An arrow shows where data goes.

- **Client and server meet only on the network.** What goes over the wire is the format of
  v1.188, so the client can also log in to another v1.188 server that you may use.
- **PK2 archives** are the game's files, from the player's own installation.
- **The folder of tables** has the game's tables (`textdata`) as plain files, taken out of the
  player's `Media.pk2`. `shard_export` adds tables that only a server's database has: where
  monsters come from and what they drop ([`shard-export.md`](../shard-export.md)).
- **PostgreSQL** is optional. Without it the server keeps everything in memory and forgets it
  at the end ([`server-database.md`](../server-database.md)).
- **The operator** is whoever runs the server. He sets it up with environment variables and
  gives commands over a local socket or in the console. All are listed at the top of
  `server/src/main.rs`.

## What it needs

Nothing of the game is in this repository, not even the key that opens the archives
([ADR 0004](../adrs/adr-0004-user-supplied-assets-and-install-location.md)).

| Program | Needs | Told by | Without it |
|---|---|---|---|
| Client | `Media.pk2`, `Map.pk2`, `Data.pk2`, `Music.pk2`, `Particles.pk2` | `SRO_PK2_PATH`, else `SRO_PATH`, else the folder `assets/` (`pk2_dir` in `client/src/plugins/assets/sro.rs`) | ends before the window opens |
| Client | the key of the archives and its salt | `SRO_PK2_KEY` and `SRO_PK2_SALT`, else `pk2:` in `config.yaml` (`sro_formats/src/pk2/key.rs`) | ends before the window opens |
| Client | `config.yaml` in the folder it is started from | a copy of `config.example.yaml` | ends and says so |
| Client | the address of a server | `network_settings.gateway_address`, else the one in the player's `Media.pk2` (`resolve_gateway` in `client/src/plugins/config/network.rs`) | cannot log in; the offline scenes still run |
| Server | the folder of tables | `OPENROAD_TEXTDATA_DIR` | does not start |
| Server | the first accounts, the place where a new character stands, a file for events, a socket or the console for commands | `BENCH_FIXTURE`, `BENCH_START_POS`, `BENCH_EVENTS`, `BENCH_ADMIN` | does not start |
| Server | `Data.pk2` and the key | `SRO_PK2_PATH` | runs, but the world is flat and has no walls |
| Server | a database | `DATABASE_URL` | runs, and warns that nothing outlives it |

How to set up the client is in [`RUNNING.md`](../RUNNING.md), what becomes of the files in
[`formats/`](../formats/README.md).

## What it does not do

- **It brings no game content.** Art, texts, tables and the key come from the player's own
  installation.
- **It is made for a server of your own.** Nothing here is tested against a live official one
  ([ADR 0003](../adrs/adr-0003-public-protocol-knowledge.md)).
- **It speaks one version of the game, v1.188**
  ([ADR 0002](../adrs/adr-0002-pk2-access-and-v1188-basis.md)).
- **One process serves one world.** Gateway, agent and world run together, and a world is not
  spread over machines ([ADR 0015](../adrs/adr-0015-server-runtime.md)).
- **The server compiles for Windows, but nobody has run it there yet.** Its commands are typed
  into the console there (`BENCH_ADMIN=-`), because its socket is for Unix alone. The client runs
  on Linux, macOS and Windows.
- **Its connections are not secret.** The client sends the password in clear text unless
  `network_settings.outbound_encryption` is on, and the server reaches its database without
  encryption. Use both in a network you trust.
- **It is not finished.** What is missing is under "What works today" in the
  [README](../../README.md#what-works-today).

## What it must be good at

What the decisions so far aim at, and what holds it.

| Goal | What it means | Decided in | Held by |
|---|---|---|---|
| The wire fits byte for byte | A packet has the length and the order of v1.188, for the original client ends itself on a body that is too long or too short | [0009](../adrs/adr-0009-clone-not-replica.md), [0017](../adrs/adr-0017-wire-identity.md) | one table of packets for both sides, `decode_exact` in `packets/src/judge.rs`, `make opcodes` |
| No value without a source | A number comes from the player's data or a measurement, or the code says why it was chosen | [0009](../adrs/adr-0009-clone-not-replica.md) | review, and the counts in `scripts/ratchets.toml` |
| Nothing is doubled or lost | An action is stored whole or not at all, also when the server dies | [0018](../adrs/adr-0018-persistence.md) | random trades in `server/src/features/exchange/properties.rs`, `make gate db` |
| A change stays in one place | A feature is a folder, and what several need has one shared way | [0016](../adrs/adr-0016-feature-modules.md) | `make layers`, `make features`, `make ratchets` |
| Many players on one server | One thread steps the world 30 times a second, whoever is in it | [0015](../adrs/adr-0015-server-runtime.md), [0020](../adrs/adr-0020-connections-without-threads.md) | [`capacity.md`](../capacity.md), the bots of `tools/swarm` |
| It runs on old computers | No drawing path needs more than a GPU of about 2014 offers | [0011](../adrs/adr-0011-gpu-capability-baseline.md), [0012](../adrs/adr-0012-graphics-presets-and-view-range.md) | a start with `OPENROAD_GPU_BASELINE=1`, the presets |
