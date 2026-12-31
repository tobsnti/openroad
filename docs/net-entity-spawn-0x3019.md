# Entity spawn / despawn (0x3017 begin / 0x3019 data / 0x3018 end, 0x3015 / 0x3016)

Status: layout decoded from the client parser and its byte-array unit tests
(`packets/src/agent/entity_spawn.rs`), calibrated against live vSRO 1.188 captures.
The item, monster, NPC and player records are read as the original client reads
them [V original handler], the end of a player in a job suit after OpenVSRO
[F OpenVSRO, e404152d5], with one named exception: the width of a buff entry (see
Open questions). The COS owner tail rests on xBot and the captures, not on the
original's handler, the end of a gate on OpenVSRO; character rows outside player,
monster, NPC, COS and fortress structure are read as NPCs. Every record is kept whole; fields nothing
interprets are named by their place in the record and marked [U]. An opt-in
census reads every captured 0x3015 and 0x3019 to its last byte (see Open
questions).

All five opcodes are **S→C** (`0x3xxx`). Direction is confirmed by the macro's
section comment and the range convention in `docs/protocol/opcodes.md`.

The framing structs live in `packets/src/agent/ingame.rs`
(`GroupEntitySpawnBegin`/`Data`/`End`, `SingleEntitySpawn`,
`SingleEntityDespawn`); the shared wire blocks (`SpawnPosition`,
`EntityMovement`, `EntityState`, `ActiveBuff`) live in
`packets/src/agent/character_data.rs`. The record payload is carried **unparsed**
at dispatch and decoded in `packets/src/agent/entity_spawn.rs`
(`parse_group_spawn`, `parse_single_spawn` for 0x3015) with the bounds-checked reader in
`packets/src/agent/spawn_reader.rs`, because a record's shape depends on the client's
itemdata/characterdata tables (the same reason `CharacterDataBody` (0x3013) is a
raw passthrough — see [`net-character-data-0x3013.md`](net-character-data-0x3013.md)).
The batch consumer is `on_group_spawn` / `on_single_spawn` in
`client/src/scenes/game_scene.rs`.

## Sources

- **Repo code (ground truth):** `packets/src/agent/entity_spawn.rs` (the parser +
  its inline `#[cfg(test)]` byte fixtures), `packets/src/agent/spawn_reader.rs` (the
  position / movement / character-state block readers),
  `packets/src/agent/ingame.rs` (framing structs and their round-trip tests),
  `packets/src/agent/character_data.rs` (`SpawnPosition`, `EntityMovement`,
  `EntityState`, `ActiveBuff`), `client/src/plugins/net/entities.rs`
  (`MonsterRarity` class map).
- **Public cross-references**: skrillax
  `silkroad-protocol` (kumpelblase2) — `GroupSpawn`, `ItemSpawnData`,
  `EntityRarity` — and the SilkroadDoc wiki *Agent packets* page. These target
  vSRO 1.188, our version. Non-repo layouts are reference only; the byte offsets
  below are authoritative for the openroad parser.

All integers are little-endian. Strings are `u16` length + bytes.

## Batch framing (0x3017 / 0x3019 / 0x3018) and single spawn/despawn (0x3015 / 0x3016)

After the self-spawn stream, the agent server streams every *other* nearby
entity (remote players, NPCs, monsters, item drops) as a batch:

```text
0x3017  begin   kind:u8, count:u16          spawn vs despawn + record count
0x3019  data    <count records>             carried unparsed; decoded client-side
0x3018  end     (empty)                     the batch is complete
```

> **0x3018 is the empty End marker and 0x3019 carries the data** — the opposite
> of what some server docs list, confirmed against a live capture (see the macro
> comment in `packets/src/lib.rs`).

| Opcode | Name | Body | Notes |
|---|---|---|---|
| `0x3017` | GroupEntitySpawnBegin | `kind:u8, count:u16` | `kind` = `GROUP_SPAWN` (1) or `GROUP_DESPAWN` (2). Trailing bytes after `count` are ignored on decode (some servers append unknown fields). |
| `0x3019` | GroupEntitySpawnData | `count` × record | Spawn → one full entity record per entity (layout below). Despawn → `count` × bare `u32` unique id. |
| `0x3018` | GroupEntitySpawnEnd | *(empty)* | Resets the client's pending-batch state. |
| `0x3015` | SingleEntitySpawn | one **spawn** record and its tail | A single entity entering view outside a batch (monster respawn, a player walking into range). The tail behind an item is the drop source and, for a source of 5 or 6, the dropper's uid. Behind everything else it is a byte: 1 when it was put into the world there, 4 when it was in the world and moved into view [F OpenVSRO, e404152d5], as behind the monsters a vSRO server spawned alone (878 of 878 that stood, 446 of 446 that walked [V capture, peer vSRO]). The client plays `SYSTEM_PET_APPEAR` and `SND_COS_SUMMON` on an attack or pickup pet that comes with 1. `parse_single_spawn` reads both. |
| `0x3016` | SingleEntityDespawn | `unique_id:u32` | A single entity leaving view. |

The client resolves `count`/`kind` from the preceding `GroupEntitySpawnBegin`
(stored in a `batch` local); a `GroupEntitySpawnData` with no preceding begin is
logged and dropped.

## Record dispatch — the leading `ref_id`

Every spawn record begins with a `ref_id:u32`. Its type is **not** on the wire —
it is resolved from the id against the loaded tables (`RefResolver::resolve`),
and the resolved type selects the per-record parser:

| Resolves via | Type | Record parser |
|---|---|---|
| the id `0xFFFFFFFF`, in no table | Skill object | `parse_skill` |
| itemdata, `is_equipment()` | Item (equipment) | `parse_item` (opt level) |
| itemdata, TypeID 3/3/8 or 3/3/9 | Item (named) | `parse_item` (name) |
| itemdata, `is_gold()` | Item (gold) | `parse_item` (amount) |
| itemdata, other | Item (other drop) | `parse_item` (plain) |
| characterdata, `is_player()` | Player | `parse_player` |
| characterdata, `is_monster()` | Monster | `parse_character(monster: Some(extra))`, `extra` for TypeID4 2 or 3 |
| characterdata, `cos_kind()` | COS | `parse_cos` |
| characterdata, TypeID 1/2/5 | Fortress structure | `parse_siege_structure` |
| characterdata, other | NPC | `parse_character(monster: None)` |
| no characterdata loaded | Character (NPC or monster) | `parse_character(monster: None)`, settled by the batch |
| teleportbuilding.txt gate ref | Structure | `parse_structure` |
| teleportbuilding.txt, `STORE_EVENTZONE_DEFAULT` | Door | `parse_door` |
| not found anywhere | Unknown | skip that record if its width is derivable, else **stop the batch** |

Because records are variable-length and back-to-back, a mis-parse cannot recover
the next record boundary. On an unknown ref id or a short read the parser stops
the batch and returns the records decoded so far (fail-safe, mirroring
`character_data.rs`), logging the offending ref id, its resolved type, the record
start/stop offsets, and a hexdump of the remaining bytes so a live capture pins
the divergence.

**#426 — an unclassifiable ref no longer costs the whole batch.** A live server
sends refs this client's tables do not have (9251, 9252, 36030 appear in
`npcpos.txt` but in no `characterdata_*.txt` of either of the user's Media.pk2 —
the ids jump 8984 -> 9264 and 34067 -> 36031), and every entity behind such a
record was lost with it. The record's *layout* is still unknown, but its *width*
is decidable from the payload: assume an `n`-byte body, parse the records that
must follow, and keep `n` only if they all parse and land exactly on the payload's
last byte — a group-spawn body holds whole records and nothing else (verified over
all 265 payloads in `packet_dump/0x3019.log`: each is consumed to its last byte by
its begin count). Accepted only when exactly one `n` does; otherwise the batch
aborts as before. The skipped ref is reported in `GroupSpawnParse::unresolved`
and warned about — it has no model in this client either way, so it is skipped,
never guessed into an entity. Fixture: the 98-byte 2026-08-11 09:43:45.339Z
payload (`01 02 00` begin), records `9252` (unknown, 49 B) + `3861`
NPC_CH_EVENT_KISAENG1 (49 B).

## Shared wire blocks

These three blocks recur inside the character-bearing records and are read by
`Reader` in `packets/src/agent/spawn_reader.rs`.

**Position** (16 bytes, `SpawnPosition`):

| Offset | Field | Type |
|---|---|---|
| +0x00 | region | u16 |
| +0x02 | x | f32 |
| +0x06 | y | f32 |
| +0x0A | z | f32 |
| +0x0E | heading | u16 |

**Movement** (variable, `EntityMovement`; the reader keeps it in
`SpawnedEntity::movement`, the client does not drive remote motion from it yet):

```text
has_dest:u8, move_type:u8
  has_dest != 0 : dest_region:u16, 3 × u16 (dest_region bit 15 clear) or 3 × i32 (bit 15 set)
  has_dest == 0 : source:u8, angle:u16
```

As the original client reads it [V original handler]: the destination region's
bit 15 selects the width, and three coordinates follow every destination, a
region of 0 included. One reader, `EntityMovement::read`, serves the spawn
records and CHARACTER_DATA (0x3013). No captured record has a destination
region of 0 or one that differs from the entity's own in bit 15, so the
captures read the same under the earlier rule (the entity's own region, no
coordinates for a destination region of 0).

**Character-state** (variable, `EntityState`): life/motion/body states, the three
movement speeds, and a buff list.

```text
life_state:u8, unk:u8, motion_state:u8, body_state:u8,
walk_speed:f32, run_speed:f32, hwan_speed:f32,
buff_count:u8, buff_count × { ref_skill_id:u32, instance:u32, [holder:u8] }
```

`instance` is the one 0xB0BD gave the buff. `holder` is there only if the skill is an
aura (its skilldata row has `efta`): 1 on its caster, 2 on who has it from them
[F OpenVSRO, e404152d5]. No capture has one: all 138 captured buffs are 8 bytes, all of
skill 39110.

## Spawn records by kind

Offsets are from the record's own start. A record is fixed-width only up to its
first variable block (marked ► below); everything after runs sequentially.

### Player (`parse_player`)

```text
ref_id:u32
scale:u8, berserk_level:u8, pvp_cape:u8, name_flags:u8, inventory_size:u8
► inventory (equipped gear):  count:u8, count × { ref_id:u32, [item is equipment: opt_level:u8] }
between_lists:u8
► avatar items:               count:u8, count × { ref_id:u32, [item is equipment: opt_level:u8] }
mask:u8, [mask != 0: mask_ref:u32, [mask_ref is a player model: u8, count:u8, count × u32]]
unique_id:u32
position (16 B)
movement (variable)
character-state (variable)
name:string
job:u8, job_level:u8, u8, riding:u8, fighting:u8, [riding == 1: riding_uid:u32], u8, interact_mode:u8, u8   (meanings of the plain u8 [U])
guild: name:string, guild_id:u32, nick:string, crest:u32, union_id:u32, union_crest:u32, at_peace:u8, fortress_position:u8
[interact_mode == 4: stall_title:string, u32]
outfit_seconds:u8, u8
```

**The captured players are all guildless.** The captures hold 199 player
records (117 single, 82 in groups); the census reads each to its last byte, and
none of them names a guild. What the block holds for a guilded player is from
OpenVSRO [F OpenVSRO, 3fd41c714]: the guild's number, the nick its master gave
the player, the numbers of the guild's crest, its union and the union's crest,
a byte that is 1 where the guild fights no other, and the player's part in a
siege. 0x30FF carries the same with the last two the other way round.

The block is **not** conditional on guild membership: a guildless player sends a
zero-length name plus the same zeroed tail.

**A player in a job suit** has the alias of its job for a name, and nothing of the
block but the guild's name. The client tells it by the equipment: an item of the
types 3/1/7/1 to 3, the suit of a trader, a thief or a hunter
[F OpenVSRO, e404152d5]. No captured record has one.

The original client reads the mask block, the stall at interact mode 4 and the
riding uid for a riding byte of 1 exactly as above [V original handler]. The
reader keeps every byte: the two item lists apart (`equipment`, `avatar`), the
mask, the riding byte, the interact mode and the stall, the guild block's u32
and its 14-byte tail, and the bytes nothing interprets by position
(`PlayerBytes`).

The two item lists are kept apart (`SpawnKind::Player { equipment, avatar }`); the
client attaches both for the visible gear. An item's per-entry width depends on
itemdata: an *equipment* item carries a trailing `opt_level:u8`, a
non-equipment item does not. For the avatar list the original reads the byte for
TypeID 3/1/13 and 3/1/14 only; every captured avatar item is 3/1/13. This itemdata dependency is why
the whole payload is decoded client-side rather than in the `packets` crate.

### NPC (`parse_character`, `monster: None`)

| Offset | Field | Type | Notes |
|---|---|---|---|
| +0x00 | ref_id | u32 | characterdata NPC ref |
| +0x04 | unique_id | u32 | server entity id |
| +0x08 | position | 16 B | region +0x08 … heading +0x16 |
| +0x18 | movement | variable | ► |
| — | character-state | variable | |
| — | interaction flags | u8 | bits 1, 2, 4 select the parts below |
| — | [bit 1] text | string | meaning [U] |
| — | [bit 2] option_count, option_count × option_id | u8, u8 each | talk/store/storage/teleport dialog entries |
| — | [bit 4] type, value | u8, u32 | type 1 or 2; meanings [U] |

The interaction block is read by its flag bits as the original client reads it
[V original handler]; the option list (bit 2) is also capture-verified (flags = 2,
count = 4, then 4 option bytes). `talk_options` keeps the list,
`SpawnedEntity::interaction` the flags and the other two parts. Its length **must** be
consumed exactly or the following record desyncs. The client stores the ids on
`NpcTalkOptions` but treats them as advisory only — playtests showed they are not
a reliable dialog-option list (city guards advertise trade-ish bits), so the
dialog derives its real options from the shop/teleport/speech tables.

### Monster (`parse_character`, `monster: Some(extra)`)

Identical to the NPC record, plus a trailing per-instance rarity byte, and for a
thief or hunter monster (characterdata TypeID4 2 or 3) one byte more
[V original handler]:

| Offset | Field | Type | Notes |
|---|---|---|---|
| … | *(NPC record layout above)* | | |
| — | spawn_rarity | u8 | per-instance rarity class (see below) |
| — | [TypeID4 2 or 3] extra | u8 | by it a client chooses the body, see below |

The rows of the thief and hunter monsters name no model. Each looks like one of the bodies
that a player may choose, the one at `extra` modulo their number, with a weapon, clothes and
a suit by its level, its first skill and its side [F OpenVSRO, e404152d5]. In the user's
data that is always one of China's 26 (`client/src/scenes/robber.rs`).

### Item drop (`parse_item`)

```text
ref_id:u32
[equipment item: opt_level:u8]  |  [TypeID 3/3/8 or 3/3/9: name:string]  |  [gold item: amount:u32]  |  [other: nothing]
unique_id:u32
position (16 B)
owner_flag:u8, [owner_flag != 0: owner:u32]
rarity:u8
[0x3015 only: drop_source:u8, [drop_source 5 or 6: dropper_uid:u32]]
```

| Offset | Field | Type | Notes |
|---|---|---|---|
| +0x00 | ref_id | u32 | itemdata ref |
| +0x04 | opt_level **or** name **or** amount | u8 / string / u32 | present only for equipment (`u8`), TypeID 3/3/8 or 3/3/9 (`string`) or gold (`u32`); absent otherwise. ► |
| — | unique_id | u32 | |
| — | position | 16 B | no movement/state block for a drop |
| — | owner_flag | u8 | 0 = free-for-all pickup |
| — | [owner_flag ≠ 0] owner | u32 | meaning [U] |
| — | rarity | u8 | item rarity |
| — | [0x3015 only] drop_source | u8 | meaning [U] |
| — | [0x3015 only, source 5 or 6] dropper_uid | u32 | |

The name of a good that goes from town to town (3/3/8) is who bought it, by the alias
of its job; empty is nobody. The client writes it behind the item's name, as `(*Fox)`,
and that of a 3/3/9 as `(Fox)` [F OpenVSRO, e404152d5].

The record ends at the rarity byte [V original handler]; a single spawn
(0x3015) follows it with the drop source and, for a source of 5 or 6 only, the
dropper's uid, which `parse_single_spawn` reads (`SingleTail::Item`). The
reader keeps the amount, the name, the opt level and the owner
(`SpawnKind::Item`).

### Structure — a gate (`parse_structure`)

A gate building (teleportbuilding.txt ref, e.g. the Jangan dimensional gate ref
2094), or the hole that an item opened. It has no characterdata row and would
otherwise abort the batch as `Unknown`. A building's record has 36 bytes
[V capture, peer vSRO]; what the last twelve say is from the original
[F OpenVSRO, e404152d5].

| Offset | Field | Type | Notes |
|---|---|---|---|
| +0x00 | ref_id | u32 | teleportbuilding.txt gate ref |
| +0x04 | unique_id | u32 | |
| +0x08 | position | 16 B | matches the teleportbuilding.txt row exactly |
| +0x18 | state | 2 × u8 | its life and motion states |
| +0x1A | unknown | u8 | of the item that opened it [U], 0 with a building |
| +0x1B | pass | u8 | who may go through: 1 everybody, 6 one character, another number a group, as a party (7) or a guild (8) |
| +0x1C | of | u32, or string for 6 | the number of the group, 0 for everybody; the name of the character |
| end | opened_with | u32 | the item that opened it, 0 with a building |

### Door (`parse_door`)

A door that bars the way in a world until somebody has earned it: the record of
a gate, and five bytes more [F OpenVSRO, e404152d5]; no capture has one yet. All
doors have the same `ref_id`, 36513. Its motion state is 0 while it is shut and 1
while it is open, and `0x351E` tells of the change.

| Offset | Field | Type | Notes |
|---|---|---|---|
| +0x00 | the record of a gate, open to everybody | 36 B | |
| +0x24 | zone | u32 | the number of its place in `eventzonedata.txt`, whose row names what it looks like |
| +0x28 | state | u8 | 1 shut, 2 open: the motion state once more |

### Fortress structure (`parse_siege_structure`)

A heart, tower, gate, defence, command post or barricade of a fortress
(characterdata 1/2/5, TypeID4 1 to 6): the NPC record with three values between the
`ref_id` and the `unique_id` [F OpenVSRO, e404152d5]; no capture has one yet.

| Offset | Field | Type | Notes |
|---|---|---|---|
| +0x00 | ref_id | u32 | characterdata id; a structure of another level has another one |
| +0x04 | hp | u32 | what it has left |
| +0x08 | place | u32 | the number of its place in `eventzonedata.txt` |
| +0x0C | state | u16 | bit 0 destroyed, bit 1 an open gate |
| +0x0E | the NPC record from `unique_id` on | | |
| end | guild | u32 | command post (TypeID4 5) only: whose it is, 0 for a free place |
| | guild name | string | if the guild is not 0 |

### Skill object — a trap or a healing circle (`parse_skill`)

What a skill leaves on the ground: no table row, no model, only the effect of
its skill. 30 bytes [F OpenVSRO, e404152d5]; no capture has one yet.

| Offset | Field | Type | Notes |
|---|---|---|---|
| +0x00 | ref_id | u32 | `0xFFFFFFFF` (`NO_MODEL`) |
| +0x04 | unknown | u16 | 0x54, meaning [U] |
| +0x06 | skill_id | u32 | skilldata id; the effect is "Skill Object" in `skilleffect.txt` |
| +0x0A | unique_id | u32 | |
| +0x0E | position | 16 B | |

## Despawn payload

For a `GROUP_DESPAWN` batch the 0x3019 body is simply `count` × `u32` unique id;
the client despawns each (never the local player). A `SingleEntityDespawn`
(0x3016) is the single-record form: one `unique_id:u32`.

## Rarity / champion classes

The monster `spawn_rarity` byte (and characterdata's rarity column as fallback)
maps to `MonsterRarity` in `client/src/plugins/net/entities.rs`, per skrillax's
`EntityRarity`. The factor of the class [F OpenVSRO, e404152d5] comes on top of the size that
the row itself gives in percent, which pets have as well:

| Value | Class | Client effect |
|---|---|---|
| 0 | normal | — |
| 1 | champion | ×1.5 scale, material set 2 unless its row names set 3 or 4 |
| 3 | unique | world-boss marker (`UniqueMonster`), dedicated characterdata row |
| 4 | giant | ×3.0 scale |
| 5 | titan | — |
| 6 | elite | ×1.7 scale |
| 7 | strong | — |
| 8 | unique2 | — |

Bit `0x10` (masked off before the class lookup) marks a **party mob**. The spawn
system logs a mismatch when the packet byte and the characterdata column disagree
but keys the badge off characterdata.

## PvP / state flags

- **Player `pk_flag`** — the trailing `0xFF` byte closing the player record;
  observed constant.
- **Player `job`, `job_level`** — the guild the player is in, 0 for none and else
  1 to 3 (`Job`), and how far it came there, 1 without one [F OpenVSRO, e404152d5].
- **Player `pk_state`** — the byte after them; the name is inferred, not decoded
  (see open questions).
- **Player `pvp_cape`** — the cape the player wears in free battle, 0 for none
  (`Cape`), and `outfit_seconds`, how long the change of it still takes, 0 for no
  change [F OpenVSRO, e404152d5].
- **Item `owner_flag` / `owner`** — a u32 behind a set flag, meaning [U].

## Open questions

- **Player fields without a meaning.** The byte between the item lists, the one
  after the job, the bytes around the interact mode and the last byte are kept by
  their place in the record (`PlayerBytes`); their meanings are [U].
- **Player mount/transport.** `parse_player` now models the conditional: a set
  riding flag inserts `riding_uid:u32` before the scroll byte, mirroring
  CHARACTER_DATA's (0x3013) `transport_flag`/`transport_id` pair. [S] from
  xBot (`PacketParser.cs:744-747`, corroborating anapse over skrillax's plain
  bool) — no mounted-remote-player capture yet; F7 promotes it to [V]. The old
  flat 8-byte skip desynced the batch by 4 bytes for any mounted player.
- **COS records.** COS refs (characterdata `1/2/3/tid4`) now parse with their
  own record: the shared NPC head plus a tid4-selected owner tail (horses none;
  pets `Name`; all non-horse `OwnerName, job, [pvp unless pick pet],
  [owner_obj_id for guild guards], owner_uid`). [S] from xBot
  (`PacketParser.cs:791-807`); promoted by a COS-spawn capture (F2/F8).
  Previously these fell through to the plain NPC parse, leaving the tail
  unconsumed and desyncing every later record in the batch.
- **Structure tail.** Every capture has `01 00 00 01 00 00 00 00 00 00 00 00`
  there, a building that everybody may use. The other values are the original's
  alone, and what the byte at +0x1A means is [U].
- **Interaction flags.** The reader follows the original's three flag bits;
  the captures show only flags 0 and 2. The text (bit 1), the typed value
  (bit 4) and the meaning of the individual option ids are [U]. The client
  already treats the option ids as advisory.
- **Buff entries.** Read as 8 bytes; the original's width depends on skilldata
  [U].
- **Flags kept as yes or no.** The mask flag, the owner flag and `has_dest` are
  kept as yes or no, an empty guild name drops the nick, and strings are read
  as UTF-8 with replacement. Every captured flag is 0 or 1 and every captured
  name is ASCII, so the captures read and write back unchanged.
- **Census.** `cargo test -p sro_textdata --test spawn_census -- --ignored`
  reads every captured 0x3015 and 0x3019 under `OPENROAD_PACKET_DUMP_DIR` with
  the tables under `OPENROAD_TEXTDATA_DIR` and asserts that each reads to its
  last byte.
- **Monster rarity tail vs status note.** `parse_item`'s own comment records a
  2026-07-24 capture verification of the drop tail, while the module-header
  comment still lists the monster rarity tail and dropped-item branch as
  "pending a capture" — the header note is likely stale relative to the function.
  Worth reconciling on the next capture pass.

## Sample hex (synthetic / redacted)

Drawn from the in-repo unit-test fixtures and world constants only — no account
or session data.

```text
0x3017  01 03 00                              begin: kind=SPAWN(1), count=3
0x3018  (empty)                               end marker
0x3016  28 62 05 00                           single despawn: unique_id 352808

0x3019  (one Structure record — Jangan dimensional gate, ref 2094, captured
         40× as its own count-1 batch; a fixed world object, safe to quote)
        2e 08 00 00                           ref_id 2094
        0c 00 00 00                           unique_id 12
        a8 61                                 region 25000
        00 c0 9c 44                           x 1254.0
        00 00 c0 c0                           y -6.0
        00 c0 ab 44                           z 1374.0
        00 00                                 heading 0
        01 00 00 01 00 00 00 00 00 00 00 00   everybody's, opened by no item
```

Player, NPC, monster and item-drop record bytes are exercised in
`packets/src/agent/entity_spawn.rs`'s `#[cfg(test)]` module via a little-endian
`Body` builder (`parses_player_with_mixed_equipment`, `parses_npc_and_monster`,
`parses_talkable_npc_with_options`, `parses_gold_drop`, `parses_despawn_list`);
see that module for full synthetic record bytes.
