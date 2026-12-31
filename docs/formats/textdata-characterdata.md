# textdata: characterdata_*.txt (RefObjCommon + RefObjChar)

Location: `Media.pk2/server_dep/silkroad/textdata/characterdata_<base>.txt`
(split by ID range: `_5000` covers 5000–9999, etc.; `characterdata.txt` lists
the split files). UTF-16LE, tab-separated, one row per character object; a row
is live when column 0 (`Service`) is `1`.

Each row is the RefObjCommon columns followed by the RefObjChar tail — the same
RefObjCommon schema itemdata uses (see `itemdata` handling in
`client/src/assets/textdata/`). Columns verified against real v1.188 data
(0-based indices, as used by `ChardataFields` in
`client/src/assets/textdata/characterdata.rs`):

| col | field | notes |
|-----|-------|-------|
| 0 | Service | 1 = active row |
| 1 | ID | key used by spawn packets (`ref_id`) |
| 2 | CodeName | `MOB_CH_MANGNYANG`, `NPC_CH_SMITH`, `CHAR_CH_MAN1`, … |
| 5 | NameStrID | `SN_*` key → textdataname (localized display name) |
| 9–12 | TypeID1–4 | 1/1/_/_ player, 1/2/1/_ monster, other 1/2/…: NPC/COS |
| 15 | Rarity | 0 normal, 1 champion, 3 unique, 4 giant; corpus also has 6, 7 (elite-type event/quest mobs), 8 (unique-type, e.g. `MOB_TQ_TOMBGENERAL`) |
| 52 | ResourcePath | `.bsr` path under `data://res/` |
| 57 | Lvl | RefObjChar tail; 0 for NPCs |
| 58 | CharGender | 2 on monsters (neutral) |
| 59 | MaxHP | 0 for NPCs |
| 71 | PD | physical defence; 7 on `MOB_CH_MANGNYANG` |
| 73 | PAR | physical absorption in percent; 1 |
| 75 | ER | parry ratio; 27 |
| 76 | BR | block ratio; 0 (939 of 7,261 monster rows have one) |
| 93 | TextureType | number of the [material set](bsr-jmxvres.md#sections) of its model: 1, 3 and 4 name one, any other value is the model's own set 0 [F OpenVSRO, e404152d5]. 216 monster rows have 1, 47 have 3 and 5 have 4; so do five pets, with 1. A champion wears set 2 unless its row names 3 or 4 |

Verification samples (Media.pk2, v1.188): `MOB_CH_MANGNYANG` id 1933, lvl 1,
MaxHP 54; `MOB_CH_TIGERWOMAN` id 1954, lvl 20, MaxHP 598720, rarity 3;
`NPC_CH_SMITH` id 2003, lvl 0, MaxHP 0. Higher ID ranges contain event
re-issues of the same code names with rescaled stats (e.g. a second
`MOB_CH_MANGNYANG` at id 9383, lvl 90), so lookups must go by ID, not name.

Rarity census across all `MOB_*` rows (all split files): 0 ×6924, 1 ×77,
3 ×627, 4 ×1, 6 ×105, 7 ×91, 8 ×86. The 6/7/8 → `tw_icon_*` badge mapping in
the target window is provisional; the spawn packet also carries a per-instance
rarity byte (see `packets/src/agent/entity_spawn.rs`), which go-sro fills from
this column. A monster's HP is MaxHP times `hp_factor` of that byte: ×2 for 1,
×20 for 4, ×100 for 5, ×4 for 6, ×30 for 7, the rest ×1, and ten times that
for a party monster (high half-byte 1).

Consumers: `CharacterDataRow::{name_key, type_ids, rarity, resource_path,
level, max_hp, physical_defence, physical_absorption, parry_ratio,
block_ratio}`. The last four are what a hit on a monster reckons with.
Level and MaxHP drive the target window's level-gap gem and monster HP bar
(`client/src/plugins/hud/target_window.rs`) — current HP then follows
`EntityBarsUpdate` (0x3057).

## European player rows

A PK2 may lack the `characterdata` rows of the 26 European player models (ids
14875..=14900) although its `usableresobjiddata.txt` (two columns: service, id) lists
them as creatable. The client then adds each missing row from the Chinese player row of
the same sex, changing id, code name (`CHAR_EU_<MAN|WOMAN>_<class>`, in id order, men
first), country (1) and model path (`char\europe\europe<man|woman>_<class>.bsr`)
[F go-sro-framework@aaac1e2, 1.188]. Rows the PK2 has are kept. The nine EU default
skills, the `CreepType` of 14893 and the last column are not filled; nothing reads them.
Switch: `fill_european_players` in `config.yaml`. Code:
`CharacterData::fill_european_players`.
