# ADR 0016: Feature modules, cross-feature rules and extension points

Date: 2026-12-22
Status: Proposed

## Context

Features that players can name (party, trade, guild, pet, quest, ...) are added
one after another. Without a rule, each new feature edits central files: a change
enum over all features, one character document with a field per feature, a field
per feature in `World`. Existing code already has edges nobody declared
(guild reaches into party; the target menu reaches into party and exchange).
The most common hidden core change is a new occupation byte or a new invitation.

## Decision

1. **A feature is a folder per program plus one switch.**
   - `server/src/features/<g>/`: handlers, state, persistence, migrations.
   - `client/src/features/<g>/`: network receive, model, window descriptions.
   - Its packets live in `packets/src/<area>/<g>.rs`.
   - One static Cargo feature `<g>` per program (default on), one registration
     line per program (`Feature::register(&mut Registrar)` or a plugin).
   - No dynamic plugins, no crate per feature (a folder can become a crate later).
2. **Edges.** A feature imports another only through that feature's `api` module
   and only with a declared Cargo dependency (`guild = ["party"]`). The graph is
   acyclic. A checker in `xtask` verifies both. Everything else goes through
   extension points.
3. **Extension points in the core** (each has at least two users today):
   - occupations: the one exclusive per-session state (trade, stall, NPC talk,
     menu, market search); features add their own values.
   - events: typed game events (killed, item gained or given, trade done, party
     change); producers and consumers do not know each other;
   - invitation (one opcode shared by party, trade, guild, academy);
   - channels and broadcast (chat, party, guild, union);
   - error texts, by key from `textuisystem.txt`;
   - client: context-menu entries, chat commands, key bindings, window registry.
   An event kind is added only when it has a second consumer.
4. **Central lists are few and named.** Opcode table, feature list per program,
   Cargo features, event kinds, and the state-filter data files. Anything else
   that every feature must know is a finding in review.
5. **State filter as data.** `msgfilter.tsv` has one row per (dimension, value,
   mode, opcodes), mode being block list or allow list; a message passes if every
   dimension allows it. The reaction to a refused opcode is in a second file,
   `msgfilter_antwort.tsv`, per opcode (silent, a code, or the module's own answer).
   A dimension (life, movement, body mode, teleport, logout, occupation, party, quest
   lock, crafting, restraints) is a function that the module that owns the state
   registers; the filter keeps no state. The original also has a flag that a
   database job holds the player, checked before the filter; it comes with the first
   request that waits for the database. This models the original's rule set (rule list
   per state value, all dimensions combined, reaction by opcode); it replaces having no
   filter.
6. **Touch budget.** A new feature touches at most five places per program outside
   its folders. Every file or list counts once, however many lines change; the
   opcode table counts on the server side. A move of an existing feature states
   its foreign-reference count before and after.

## Consequences

- The core grows by extension points; a feature that needs more than three
  moves into the core in one change is a signal to revisit these rules.
- Check: `cargo build -p server --no-default-features --features <g>` builds
  for the core alone, all features, and each touched group per change; every leaf
  group is built weekly.
- Feature crates stay possible for a large group if turning it off or build time
  demands it; the folder layout makes that a move.
