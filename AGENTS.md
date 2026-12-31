# Agent Instructions

## Priorities
- Keep changes minimal and focused on the user request.
- Preserve existing architecture and coding style.
- Avoid adding dependencies unless necessary.
- Do not modify or delete user-owned assets or proprietary files.
- For a file or function implementing a non-trivial concept (a shader, an algorithm, a
  non-obvious system interaction), lead with a short comment stating the *idea* of the
  implementation — what it's built on top of and why, not what each line does. A reader should
  understand the approach before reading the code. Example: `water_hq_material.rs` and
  `water_hq.wesl` both open with why the water is a `StandardMaterial` extension rather than a
  standalone material, and what each of its three visual tricks is doing.

## Project Context
- **Clone, not replica (ADR 0009).** The original v1.188 client and the user's own PK2/vSRO
  data are the default reference and the tie-breaker. A deliberate, stated improvement
  (rendering, UX, accessibility, portability, testability, data structures) is wanted; the
  defect is an **unsourced, unexplained magic number**. Every value needs its origin (which
  data file or measurement) or its rationale, and a deliberate departure from the original
  gets one line in the PR body. Wire compatibility with a real vSRO server and the Safety
  rules below are non-negotiable.
- This is a Rust workspace; the toolchain is pinned by `rust-toolchain.toml` (currently stable),
  and the measured floor is `rust-version = "1.97.1"` in `Cargo.toml`.
- The primary client lives in `client/`.
- PK2 reading is implemented in `bevy_pk2/`.
- Tools and CLIs live in `tools/`.
- Every received network packet is dumped to `packet_dump/<opcode>.log` (one timestamped
  hex line per packet, gitignored). Use these dumps to analyze packet payloads offline
  instead of requiring a live server session. At 256 MiB the folder is closed as
  `packet_dump.<UTC time>/` and a new one begins; older frames are there. With a closed
  folder that has no `exported` file in it, the client stops dumping
  (`client/src/plugins/net/packet_dump.rs`, `docs/RUNNING.md`).
- The client sends a packet with `NetOut::send` (`client/src/net/out.rs`), from a system or an
  observer. The packet's row in `packets!` names the server it goes to.
- **Every system under `client/src/plugins/net/**` must run without the HUD.** The headless
  netcheck harness builds `MinimalPlugins + NetworkCorePlugin` and registers no HUD
  resources, and Bevy does not skip a system whose `Res`/`ResMut` is missing — it fails
  parameter validation and panics, which ends the netcheck and fails a test. The game
  itself logs the failure once and goes on (`client/src/error_handler.rs`). So a net
  system that wants a HUD resource takes it as `Option<Res<_>>` and degrades (log instead of
  chat line), or the reporting moves into a HUD system behind a message. Registering the HUD
  resource in the harness is the wrong fix: it drags HUD state into something that
  deliberately has none, and only postpones the failure to the next HUD access.
- `make ci` **starts the app headless, but without game data and without a login.** Its
  tests tick the client's plugins at the loading step (`app_start.rs`), open each HUD window
  in `GameWorld` (`window_smoke.rs`) and run the net core without the HUD; a system that runs
  there and wants a resource nobody registered fails the test, naming the system. A plugin or
  system tuple past Bevy's arity (`Plugins` stops at 15) breaks the build, with an error that
  names no type. No test logs the client in: before merging a change to the net layer or the
  login/join path, run the 40-second smoke against your local server:
  `NETCHECK=1 cargo run -p client` (add `NETCHECK_ACTIONS=1` for the action path).
  Game-world systems outside the HUD and the features run in neither; to run them, log in
  with `make run intro` against your local server (`make run world` is an offline sandbox,
  not `GameWorld`) and read the log, which names each failing system once.

## Build and test loop
A cold build of this workspace is long (about 20 min for `make ci` on 4 cores), and every
extra cargo invocation with different flags or features can mean another full Bevy build.
- While iterating, compile and test only what you touched: `cargo test -p <crate> <filter>`
  (client tests in `plugins/`, `net/` and `scenes/` live in the binary's harness:
  `cargo test -p client --bin client <filter>`). `cargo check` is fine for a quick type check,
  but its output is not reused by `cargo build`/`cargo test`, so do not alternate the two.
- `make gate small` is the gate for every commit (`cargo check --workspace`, ratchets,
  provenance, layers, features). Run `make gate full` **once**, before opening the PR: it is
  `make ci` plus the two live smokes, it quotes every part's output, and it adds a line to
  `stand.tsv`. It is a heavy run: start it inside the machine lock. `make gate db` runs the
  Postgres tests. `make ci` stays as it was. If a gate fails, re-run only the failing step
  (`make warnings`, `make test`, …) while fixing.
- Do not add `--release`, `--all-features` or extra feature flags to routine runs: each
  combination is a separate full build of Bevy.
- A dev-dependency must not add features to a crate Bevy also uses (see the `gltf`
  dev-dependency in `tools/Cargo.toml`): it makes `cargo test` and `cargo build` resolve
  different feature sets, and every switch between them rebuilds all of Bevy.

## Documentation
- Update `README.md` and `docs/*.md` when behavior or workflows change.
- ADRs go in `docs/adrs/adr-xxxx-*.md` and should include Date and Status.

## Commands
- Prefer `rg` for searching.
- Use `cargo run -p <crate>` for workspace binaries.
- New grouped Make commands must use space-separated subcommands, not hyphenated target names (for example `make pk2 list`, not `make pk2-list`).
- Avoid destructive git commands unless explicitly requested.
- Reverting a merged PR: state the reason in one sentence on the revert (defect /
  visual veto / collateral / precaution) and reopen the issue it closed
  (`docs/adrs/adr-0010-revert-rationale.md`).

## External sources and licence classes (merge gate)
- OpenRoad is **GPL-3.0**. If a change was informed by anything outside this repository,
  **cite the source and its class in the PR** — the class decides what may be used.

| Class | Sources | Allowed use |
|---|---|---|
| **MIT** | Veykril/pk2 crate, JMX-File-Editor (C# — structures portable), NVMTerrainExtractor, SRO-2DT-Editor, SR_Db2Media (skilldata cipher), JellyBitz/SilkroadLauncher (C# — launcher opcode names and download flow) | Depend on / port code and structures |
| **GPL-3.0 / GPL-3.0-or-later** | lobot (GitLab, vSRO 1.188 bot), Mgunbatti/xSilkroad-blender-plugin | Depend on / port code and structures; name the source and its licence in the PR |
| **GPL-2.0-only** | *(none catalogued yet)* | Treat as **No license** below: GPL-2.0-only cannot be combined into a GPL-3.0 work, so facts and field layouts only |
| **DBAD** | florian0/SRO_DevKit, go-sro, kahme247/AegisCore-SRO | Port code and structures, with the origin header line below |
| **No license** (all-rights-reserved by default) | SilkroadDoc wiki, sr_formats, Silkroad-Effect-Viewer, both Blender importers, NVMEditor, threejs-pyside6, srodevs-docs, devtekve Security.cs | Use its facts (opcodes, field orders, enums, constants, formulas, behaviour), marked as below; **never copy code or text** |
| **AGPL-3.0** | skrillax (server), RSBot, OasisBot | Port code and structures, with the origin header line below. GPL-3.0 §13 permits the combination; the AGPL's network clause then applies to it |
| **Same-owner workspace** | sibling `sro-rs-client` docs, scripts, stub server | Adopt freely (verify headers when porting code) |
| **Proprietary** | "Silkroad Origin" mobile remake data | Static inspection of a user-supplied install only; never redistribute, never commit; **not** v1.188 ground truth |

- `CONTRIBUTING.md` is the source of truth for this table; keep the two in step.
- Ported code opens with a header line `// Herkunft: <repository>, <commit>, <file>; Lizenz: <licence>`
  (checked by `scripts/check_provenance.py`), and
  still keeps out what "What must not enter the repository" lists (the original's
  addresses, hooks and decompiled text, SRO_DevKit's included). A header line naming a
  class of the original takes a deliberate line in `FOREIGN_SOURCES`
  (`scripts/check_re_addresses.py`).
- AGPL code: the file starts with `// SPDX-License-Identifier: AGPL-3.0-only` (or the
  source's version), its crate declares `license = "GPL-3.0-or-later AND AGPL-3.0-only"`,
  and `deny.toml` allows that licence; every other crate stays GPL-3.0-or-later.
- A fact from outside is a basis, not proof: mark it `[F <source>, <version>]` until a
  capture or the original client confirms it.
- One limit stays: code that no licence allows in a GPL-3.0 work (no licence,
  GPL-2.0-only, decompiled from the original) is never copied; only its facts are used.

## What must not enter the repository
- Decompiler output and everything shaped by it: pseudocode, function addresses, the
  original binary's internal source-file names and assert strings. Facts (wire layouts,
  opcode numbers, field orders) may be written down; the evidence behind them may not.
- Verbatim copies of the original's data files (`resinfo` trees, `textdata` strings, 2DT
  tables) — cite the values a change needs, do not transcribe the file.
- Circumvention detail: key material, key-derivation walkthroughs, anti-cheat internals,
  passcode mechanics.
- Third-party proprietary data, including "Silkroad Origin" mobile extracts.
- Process documents: roadmaps, dashboards, backlogs, session reports, RE worklogs. Keep
  them local; the issue tracker carries what is planned.
- Rationale and the full policy: `CONTRIBUTING.md` § "What this repository does not publish".

## Safety
- Do not add or distribute SRO assets. Users must supply their own.
- No links or downloads for SRO client data.
- SRO-scene downloads (clients, server files, tools) are frequently trojaned: never execute
  them and never download binaries/archives during research — catalog links only.
- PK2/data files are read as pure data via our own parsers only.
- Network testing only against the user's own local stubs — never against live official servers.
