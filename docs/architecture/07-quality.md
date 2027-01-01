# Quality: how we know that it works

Who changes something has two questions. Did I break it? And is it as in the original? This page
shows what answers them, what each answer needs, and what no check can see.

No service checks a push. The checks run on the machine of whoever makes the change. `make ci` is
all that needs nothing but the repository, and it has to be green before a pull request
([`CONTRIBUTING.md`](../../CONTRIBUTING.md#the-gate)). Why it is so says
[ADR 0032](../adrs/adr-0032-the-gate-runs-locally.md), and when each check has its turn is in
[the way of a change](09-process.md).

## The picture

```mermaid
flowchart TB
    subgraph repo["make ci: needs only the repository"]
        rules["the rules<br/>warnings, crate levels,<br/>counts that only go down"]
        tests["the tests<br/>packets, world, sockets,<br/>windows, start of the client"]
        rules --> tests
    end
    files["tests with game files<br/>every table and layout,<br/>models"]
    db["make gate db<br/>what is stored,<br/>on PostgreSQL"]
    live["make netcheck<br/>login to world,<br/>without a window"]
    look["somebody plays<br/>how it looks,<br/>sounds and feels"]
    tests -- "your files" --> files
    tests -- "a container" --> db
    tests -- "your own server" --> live
    files --> look
    db --> look
    live --> look
```

Each step down costs more time and shows something that the step above cannot.

## What `make ci` asks

It runs these steps in this order and stops at the first that is red.

| Step | It is red when |
|---|---|
| `check-target-dir` | another worktree has built into the same target folder; Cargo could then test the wrong program |
| `fmt-check` | the code is not formatted; `make fmt` does it |
| `warnings` | the compiler warns, except about code that nothing uses yet; this step is also the build |
| `opcodes` | the table `packets!` in `packets/src/lib.rs` and the list in [`opcodes.md`](../protocol/opcodes.md) say different things |
| `addresses` | more addresses of the original program stand in the tree than before |
| `doc-references` | a file names a document under `docs/` that is not in the repository |
| `ratchets` | an old way has a new place ([below](#a-count-that-only-goes-down)) |
| `provenance` | a file that is ported from another project does not say from where |
| `layers` | a crate uses one of a higher level, or a library that does without Bevy pulls it in ([building blocks](02-building-blocks.md)) |
| `features` | a feature of the server uses another past its `api`, or the uses go round in a circle ([ADR 0016](../adrs/adr-0016-feature-modules.md)) |
| `re-tools` | a script under `scripts/` fails its own tests |
| `reference-data` | the number of a column differs from a second list of the columns; skipped where that list is not there |
| `deny` | a crate that we use has a known hole, was withdrawn, or comes from an unknown place; skipped without `cargo-deny` |
| `test` | a test fails |

After a repair, run the red step alone, for example `make ratchets`. Then there are two more gates:

- **`make gate small`**, for each commit: a type check of everything and five of the rules
  (`doc-references`, `ratchets`, `provenance`, `layers`, `features`).
- **`make gate full`**, for a pull request: `make ci` and two runs of a client against a server. It
  needs a test bench that is not in this repository. Without it, run `make ci` and `make netcheck`.

`make clippy` gives hints. It is no gate.

## A count that only goes down

An old way can have hundreds of places, and nobody can change them all at once. But no new one has
to come. So a **ratchet** counts them and holds the count
([ADR 0033](../adrs/adr-0033-old-ways-shrink-by-a-ratchet.md)):

```mermaid
flowchart LR
    count["count the places"] --> more{"more than<br/>the limit?"}
    more -- "yes" --> new["red:<br/>take the new way"]
    more -- "no" --> fewer{"fewer?"}
    fewer -- "yes" --> lower["red: lower the limit<br/>in the same change"]
    fewer -- "no" --> green["green"]
```

A place that is gone cannot come back, and the change that removes it says so in one line.
`scripts/ratchets.toml` has an entry for each pattern: what is counted and in which files, the limit
of today (`grenze`), the goal (`ziel`), and an example that the pattern has to find (`pflanze`), so
that a pattern that finds nothing does not look like success. A limit of zero is a ban.

What they count, for example: places of a window written as numbers
([ADR 0014](../adrs/adr-0014-one-window-renderer.md)), systems that read the keyboard by themselves
([ADR 0043](../adrs/adr-0043-keys-are-actions.md)), a table read by hand
([data](06-data.md#the-tables)), and `unreachable!` in the server, where a packet of a client could
end it. The exceptions of `layers` and `features` work the same way: their lists only get shorter.

## The tests

A test stands next to what it tests: at the end of the file, or in a folder `tests/`.

| What is tested | How | Where |
|---|---|---|
| A packet | it reads and writes the same bytes, a list that is too long is refused, and a packet in the wrong direction does not compile | `packets/tests/` |
| A feature of the server | a frame goes into the world, steps pass, and the test looks at the frames that come out; there is no socket | `server/src/features/login/tests/` for example; helpers in `server/src/features/testing.rs` |
| Every trade | whatever the two do and whenever one of them goes, no item and no gold is made or lost | `server/src/features/exchange/properties.rs` |
| Every request | four clients send whatever comes to mind to the whole server, and it must not end | `server/tests/monkey.rs` |
| The server on sockets | a client goes through the gateway into the world, and the limits of a connection hold | `server/tests/runtime.rs` |
| The cost of a step | the memory requests and the frames of a busy step are counted; a time would change with the load of the machine, a count does not | `server/tests/step_budget.rs` |
| The start of the client | all its plugins run, without a window and without a graphics card | `client/src/app_start.rs` |
| Every window | it opens and closes | `client/src/plugins/hud/window_smoke.rs` |

The last two find a system that wants a resource nobody registered. The compiler does not see that,
and the player would.

While you work, run only what is near: `cargo test -p server <word>` runs the tests of the server
with that word in their name, and `cargo test -p client --bin client <word>` most of those of the
client.

### Those that need something from you

`make test` leaves these out, or they skip themselves and say so.

| It needs | It shows | Run it |
|---|---|---|
| the server's folder of tables | every table reads, to the last row | `OPENROAD_TEXTDATA_DIR=<folder> cargo test -p sro_textdata --test data_run -- --nocapture` |
| other files of the game | what the mark `#[ignore = "needs …"]` of the test says, with the variable it reads | `cargo test -p <crate> <word> -- --ignored` |
| a PostgreSQL image for containers | the store in memory and the one on PostgreSQL do the same | `make gate db` |
| recordings of the original client | our reader takes each request that it sent | `server/tests/c2s_corpus.rs` has the command |
| a graphics card | the materials draw a compressed picture as they should | `cargo test -p client --features gpu-tests --bin client bc1_gpu -- --ignored` |

A run with files of the game counts for those files only. So a pull request names them with the
[data stamp](06-data.md#which-data-was-it).

## What no test sees

- **Nothing in `make ci` logs a client in.** After a change to the network layer, the login or the
  way into the world, run `make netcheck` against your own server. It uses the account in
  `dev_fast_login` of `config.yaml` and goes on until Ctrl-C. Its log must not have
  `unhandled opcode` or `failed to deserialize packet`; `NETCHECK_ACTIONS=1` lets it also walk,
  chat and fight.
- **No test says whether it looks or sounds right.** Look at the change in the game.
  `make run ui_testing`, `make run animations`, `make run skills` and `make run dungeons` show
  single parts without a server ([client](05-client.md)).
- **No test knows the original.** A test holds what somebody wrote down. Whether that is right is a
  question of where it comes from.

## How sure is a fact?

Where a number or a rule is taken from the original, a mark in the comment says how sure it is:

| Mark | Meaning |
|---|---|
| `[V …]` | seen in the original, and where: `[V capture, …]` in recorded packets, `[V PK2, …]` in the files of the game, `[V original handler]` in the program itself |
| `[F <source>, <version>]` | a source outside this repository says so; a basis, not a proof |
| `[U]` | not known; the code takes the best guess and says that it is one |

A capture or the original client turns an `[F …]` into a `[V …]`. Where the two disagree, what the
original does is right. Where we do something else on purpose, the code or a
[decision record](../adrs/) says why ([ADR 0009](../adrs/adr-0009-clone-not-replica.md)).

## Measure, do not guess

| Question | With what |
|---|---|
| How long do the steps of a running server take? | `BENCH_STEP_TIMES=<seconds>`: it prints a line every so many seconds (`server/src/busy.rs`) |
| What does a step cost with many players? | the example `server/examples/step_times/`; results are in [`capacity.md`](../capacity.md) |
| What does an idle connection cost? | the example `server/examples/idle_connections.rs` |
| Does a full server hold? | [`tools/swarm`](../../tools/swarm/README.md): bots that log in over the network and follow a scene |
| What does a frame of the client cost? | `make perf`, with `diagnostics: true` in `config.yaml` ([`perf-remote.md`](../perf-remote.md)) |

A measured number has its date, its commit and its way with it. Without them nobody can measure it
again. Why a test counts what a step does and not how long it takes says
[ADR 0034](../adrs/adr-0034-cost-is-counted-load-comes-from-bots.md).

## Where does it go?

| You want to | Where |
|---|---|
| test a feature of the server | its folder `tests/`, with the world of `server/src/features/testing.rs` ([`server-features.md`](../server-features.md#tests)) |
| test a window | its `bind`, without an app ([`ui-windows.md`](../ui-windows.md#tests)) |
| test a new packet | its bytes, next to the type, and a row in [`opcodes.md`](../protocol/opcodes.md) |
| test a new table | a line in `sro_textdata/tests/data_run.rs` |
| stop an old way from spreading | an entry in `scripts/ratchets.toml` |
| add a crate | its level in `xtask/layers.toml` |
