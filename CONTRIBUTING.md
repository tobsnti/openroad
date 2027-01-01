# Contributing to OpenRoad

OpenRoad is a cross-platform Rust/Bevy **clone** of the Silkroad Online v1.188 client, with a
server of its own.

> **Clone predating 2026-09-01?** The history was rewritten then — every commit
> hash changed. Re-clone and cherry-pick your work onto the new `main` before
> opening a PR.

## The gate

**There is no automatic CI gate.** This repository deliberately runs no GitHub Actions
build on a push or a pull request, and no status check is required to merge, so the gate
is local and it is `make ci`:

```
make ci   # check-target-dir + fmt-check + warnings (builds the workspace)
          # + opcodes + addresses + re-tools + reference-data + deny + test
```

Run it before opening a PR, on the toolchain `rust-toolchain.toml` pins (currently **stable**,
which has to be **1.97.1 or newer** — see `rust-version` in `Cargo.toml`).
The PR template's Definition-of-Done checklist is the same gate spelled out step by step.

The `.github/workflows/build-{linux,windows,macos}.yml` workflows cross-build the client
for the three supported targets and upload a zip per platform, but they run on
**manual dispatch only** (`gh workflow run build-macos.yml`) and are **not** a merge
gate. Use them to check a target you cannot build locally — not instead of `make ci`.

`release.yml` is the **only** workflow that writes to this repository: it pushes a
`chore(release): vX.Y.Z` commit to `main` touching `Cargo.toml` and `Cargo.lock` only,
then tags and publishes. It is still not a merge gate, and it does not run `make ci` —
its three builds are the only check. Never hand-edit `[workspace.package] version`; that
workflow owns it. See the README's *Releases* section.

## Ground rules

- **Smallest correct diff.** One issue, one PR, `Closes #NN` in the body.
- **Clone, not replica** (`docs/adrs/adr-0009-*`). The original client and your own PK2
  data are the default reference and the tie-breaker, but a *deliberate, stated*
  improvement is legitimate. The defect is the **unsourced, unexplained magic number** —
  state either a value's origin (which data file or measurement it came from) or its rationale. When a change
  departs from the original on purpose, say so in one line in the PR body.
- **Wire compatibility with a real vSRO server is non-negotiable.**
- **No game files in the repository.** The client reads everything of the game from the
  player's own PK2 files. `packet_dump/` stays gitignored, and credentials/session tokens
  are redacted before a dump is quoted.
- **Never execute an SRO-scene binary.** Clients, server files and tools from the scene
  are treated as trojaned: static analysis only, inside the quarantine sandbox
  (`scripts/re/safe-analyze.sh`). Never download binaries or archives during research —
  catalog the link instead.
- **Network testing only against your own local stub or private server.**

## External sources

If a change was informed by anything outside this repository, name the source in the PR.

**A fact from outside is a basis, not proof.** Opcodes, field orders, enums, constants,
formulas and behaviour may be taken from any source. Mark such a fact
`[F <source>, <version>]` until a capture or the original client confirms it: sources
written for 1.150 are often off for 1.188.

**Ported code says where it came from.** A file that takes code from another project opens
with the line `// Herkunft: <repository>, <commit>, <file>; Lizenz: <licence>` (`#` in
scripts) and has an entry in `THIRD-PARTY.md`, which also says what may be taken;
`scripts/check_provenance.py` checks the line. Ported code follows "What this repository
does not publish" like our own (`make addresses` counts the addresses). A header line that
names a class of the original takes a deliberate line in `FOREIGN_SOURCES` of
`scripts/check_re_addresses.py`.

## What this repository does not publish

The repository holds what somebody needs to run, understand and change OpenRoad. Out of it
stay:

- **Decompiler output and everything shaped by it**: pseudocode, function addresses, the
  original's internal source-file names and assert strings. A wire layout, an opcode number
  or a field order is a fact and may be written down. `make ci` counts the names and
  addresses the tree still carries, per directory, and the counts may only go down
  (`scripts/check_re_addresses.py`).
- **Copies of the game's data files**: `resinfo` UI trees, `textdata` strings, 2DT tables.
  Cite the handful of values a change actually needs, do not transcribe the file.
- **Keys and the inside of protections**: key material, anti-cheat internals, the mechanics
  of the second password. The handshake the client needs is documented with its code.
- **Data of other versions**, such as the "Silkroad Origin" mobile remake.
- **Pictures and films of the game.** They are kept locally.
- **Working process** — roadmaps, dashboards, backlogs, session reports and
  reverse-engineering worklogs. They age badly, they are noise for a reader, and the
  issue tracker already carries what is actually planned.

If you need such material to justify a change, keep it locally and summarise the
*conclusion* in the PR — that is what a reviewer can act on anyway.

## Documentation

Update `README.md` and `docs/*.md` when behaviour or workflows change. Architecture
decisions go to `docs/adrs/adr-xxxx-*.md` with Date and Status.

Every merge to `main` that changes the game also renews what a visitor sees first: "What works
today" and "Not there yet" in `README.md`, and an entry in `CHANGELOG.md`.

### Citations that point at documents this repository does not carry

Many comments cite `docs/re/…` or `docs/net-*.md`. **Those files are not here, and that is
deliberate**: the reverse-engineering knowledge base was taken out of publication by the
documentation cleanup (commit `dd4821019`), for the reasons the "Working process" bullet
above gives. If you cannot find such a file, you have not missed anything — it was never
published.

The scale, measured on 2026-10-26: the tree cites **189** distinct `docs/*.md` targets in
**590** places, and **157** of those targets are not in the repository. So a reader who
follows a `docs/` path in a comment is more likely to find nothing than something.

Two rules keep new code honest about this:

- **Cite the evidence, not a document.** A reader can act on `textuisystem.txt:917` or on a
  `packet_dump/<opcode>.log` line. A reading of the original binary is marked
  `[V original handler]` or `[V original builder]`; its address stays in the local RE
  store (see "What this repository does not publish" above). A bare path into an
  unpublished document is not evidence for anyone outside this machine. Where the long form
  really lives in the local RE store, say so in the sentence ("kept in the local RE store,
  not in this repo") rather than leaving a path that reads like a file next door.
- **A citation of another repository carries that repository's name in the path.**
  `silkroad-docs/docs/client_startup.md:223` is unambiguous; a bare `docs/messages/…` reads
  like ours and sends readers and tools hunting in the wrong tree.
