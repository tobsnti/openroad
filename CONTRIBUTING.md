# Contributing to OpenRoad

OpenRoad is a cross-platform Rust/Bevy **clone** of the Silkroad Online v1.188 client.
Every crate is **GPL-3.0-or-later** (`LICENSE`); a crate with ported AGPL code adds
AGPL-3.0 (see below). That licence is why the table below
is a merge gate rather than tribal knowledge: one copy-paste from a source without a
licence puts the whole tree at risk, and ported code has to say where it came from.

Third-party material carries its own obligations regardless — record it in
`THIRD-PARTY.md`, keep the upstream notice with the code, and put the licence text in
`licenses/`.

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
- **No SRO assets.** Never add, link, commit or redistribute game data; users supply
  their own PK2 files. `packet_dump/` stays gitignored, and credentials/session tokens
  are redacted before a dump is quoted.
- **Never execute an SRO-scene binary.** Clients, server files and tools from the scene
  are treated as trojaned: static analysis only, inside the quarantine sandbox
  (`scripts/re/safe-analyze.sh`). Never download binaries or archives during research —
  catalog the link instead.
- **Network testing only against your own local stub or private server**, never against
  a live official server.

## External sources and their licence classes (merge gate)

If a change was informed by anything outside this repository, **cite the source and its
class in the PR**. The class decides what you are allowed to do with it:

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

This table is the source of truth for source classes; the same table appears in
`AGENTS.md` for agent sessions.

**Ported code says where it came from.** A file that takes code from another project
opens with a header line naming the repository, the commit, the file and the licence, and
the source is recorded in `THIRD-PARTY.md` as above.
The line reads `// Herkunft: <repository>, <commit>, <file>; Lizenz: <licence>`
(`#` in scripts); `scripts/check_provenance.py` fails a file that says it is
ported without it, and AGPL text outside `server/` and `tools/`. Ported code follows "What this
repository does not publish" like our own: the original's addresses, hooks and decompiled
text do not come along with it, SRO_DevKit's included (`make addresses` counts the
addresses). A header line that names a class of the original, as SRO_DevKit's file names
do, takes a deliberate line in `FOREIGN_SOURCES` of `scripts/check_re_addresses.py`.

**AGPL code changes its crate's licence.** A file with ported AGPL-3.0 code starts with
`// SPDX-License-Identifier: AGPL-3.0-only` (or the source's version), its crate declares
`license = "GPL-3.0-or-later AND AGPL-3.0-only"`, and `deny.toml` allows that licence.
Every other crate stays GPL-3.0-or-later.

**A fact from outside is a basis, not proof.** Opcodes, field orders, enums, constants,
formulas and behaviour may be taken from any source, one without a licence included. Mark
such a fact `[F <source>, <version>]` until a capture or the original client confirms it:
sources written for 1.150 are often off for 1.188.

**One limit stays: code that no licence allows in a GPL-3.0 work is never copied** — code
from a source **without a licence**, under **GPL-2.0-only**, or decompiled from the
original. Its facts may be used; its text may not, and the public repository would
otherwise risk a takedown.

## What this repository does not publish

OpenRoad is written for **interoperability**: an independently written client that
speaks the same file formats and wire protocol, so that data a user already owns stays
usable. Studying the original client for that purpose is one thing; republishing what
was found is another, and we keep the two apart.

Out of the repository, by policy:

- **Decompiler output and everything derived from its form** — pseudocode, function
  addresses, and the internal source-file names and assert strings the original binary
  happens to embed. A wire layout, an opcode number or a field order is a fact and may
  be written down; the decompiled evidence behind it may not. `make ci` counts the
  decompiler names, addresses and source-file names the tree still carries from before
  this rule, per directory, and the counts may only go down
  (`scripts/check_re_addresses.py`; another project's source file is listed there with
  its licence class).
- **Verbatim copies of the original's data files** — `resinfo` UI trees, `textdata`
  strings, 2DT tables. Cite the handful of values a change actually needs, do not
  transcribe the file.
- **Circumvention detail** — key material, key-derivation walkthroughs, anti-cheat
  challenge internals, second-password/passcode mechanics. openroad implements the
  handshake it needs to talk to a server the user owns (ADR 0003) and documents its own
  code; it does not publish a guide to defeating a protection measure.
- **Third-party proprietary data**, including extracts from or comparisons against the
  "Silkroad Origin" mobile remake.
- **Working process** — roadmaps, dashboards, backlogs, session reports and
  reverse-engineering worklogs. They age badly, they are noise for a reader, and the
  issue tracker already carries what is actually planned.

If you need such material to justify a change, keep it locally and summarise the
*conclusion* in the PR — that is what a reviewer can act on anyway.

## Documentation

Update `README.md` and `docs/*.md` when behaviour or workflows change. Architecture
decisions go to `docs/adrs/adr-xxxx-*.md` with Date and Status.

Every merge to `main` that changes the game also renews what a visitor sees first:

- "What works today" and "Not there yet" in `README.md`, and an entry in `CHANGELOG.md`.
- The films and the pictures. They are recorded in play from the merged commit. The
  pictures are pushed to the branch `media` as its only commit, the films are uploaded as
  the files of the releases `scenes` and `tour`, and neither goes to the source: they show
  the player's own PK2 art, and what has no history can be deleted. The `README.md` of the
  branch names the commit and the date.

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
