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

1. **A feature is a folder per program.**
   - `server/src/features/<g>/`: handlers, state, persistence, migrations.
   - `client/src/features/<g>/`: network receive, model, window descriptions.
   - Its packets live in `packets/src/<area>/<g>.rs`.
   - One registration line per program (`Feature::register(&mut Registrar)` or a
     plugin).
   - No dynamic plugins, no crate per feature (a folder can become a crate later),
     no Cargo feature per feature (changed 2026-12-24, see below).
   - What a user may want done the original's way (ADR 0009) is a switch in
     `server/data/original_fehler.toml`, read at the start.
2. **Edges.** A feature uses another only through that feature's `api` module, and
   the uses do not go round in a circle. The foundation is `combat`, `inventory`,
   `movement`, `progress` and `travel`: every feature may use these. Uses of any
   other feature are counted, and their number only goes down; so does that of the
   foundation's own among them. Everything else goes through
   extension points. `cargo xtask features` checks all of it for the server. Only a
   decision of the project lead, recorded here, changes the foundation.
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
   event kinds, and the state-filter data files. Anything else that every feature
   must know is a finding in review.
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
- Check: `make features`, a part of `make ci`.
- Feature crates stay possible for a large group if turning it off or build time
  demands it; the folder layout makes that a move.

## Change 2026-12-24

The first version asked for a static Cargo feature per feature, with the edges as
Cargo dependencies. That was measured on the server before it was built (18 features,
commit cebae47e):

- All 23 edges are direct calls, so a feature does not compile without those it uses.
  17 go to the foundation. The other six are combat -> buff, guild -> npc,
  party -> guild, loot -> party, progress -> party and travel -> berserk.
- Of the 12 features that a game can do without, only 7 could be switched off alone.
  Without `guild`, party, loot and progress went too; without `berserk`, 12 more.
- 16 of 18 builds with one feature off warned about unused code.

What the switches were for is that features stay apart. The count of the six does that,
in a check that runs anyway. The number of all edges would not: one ordinary feature,
sitting and walking, brought five, all to the foundation.

## Change 2026-12-25

`progress` joins the foundation. Kills, quests, items and the academy all give
experience, and they do it through one function, `progress::api::grant_exp`. A hook of
the core for experience alone would be more code for the same.

What everyone uses should not need a feature that few use. Three such uses are left, and
`cargo xtask features` lets their number only go down: combat -> buff, progress -> party
and travel -> berserk. The next to go is progress -> party: `party` is to register with
`progress` how a party shares experience, instead of `progress` asking `party`.
