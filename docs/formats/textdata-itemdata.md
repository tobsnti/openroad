# textdata: itemdata_*.txt (RefObjCommon + RefObjItem) & magicoption.txt

Location: `Media.pk2/server_dep/silkroad/textdata/itemdata_<base>.txt` (split by
ID range; `itemdata.txt` lists the split files). UTF-16LE, tab-separated, one
row per item; column 0 (`Service`) is `1` when live. Keyed by column 1 (`ID`,
the item `ref_id`). Columns verified against real v1.188 data (0-based indices,
as used by `ItemdataFields` / `StatRange` in
`sro_textdata/src/itemdata.rs`).

**Field count: 160, not "~161" (round 2, gamedata.md G13).** The server's `ItemData_*.txt` has
**160** fields and no trailing tab; the client's `itemdata_*.txt` has the same 160 fields **plus a
trailing tab**, which naive tab-splitting reports as 161. Split to 160 and ignore the empty tail.
(The same trailing-tab artefact inflates characterdata to 105 and skilldata to 119; the real widths
are 104 and 118.)

**Two shipping columns this doc does not list.** `PhyAbsorb`/`MagAbsorb` at cols **71/72** and
**79/80** *are* parsed (`sro_textdata/src/itemdata.rs:118-119,140-141`) and rendered — re-grepped
at HEAD, still absent from the table below. A doc gap on a live path.

## Scalar columns

| col | field | notes |
|-----|-------|-------|
| 0 | Service | 1 = active row |
| 1 | ID | key (`ref_id`) |
| 2 | CodeName | `ITEM_CH_SWORD_01_A`; `*_RARE` suffix = Seal-grade ("rare") item |
| 5 | NameStrID | `SN_*` key → textdataname (localized display name) |
| 9–12 | TypeID1–4 | `3/1/tid3/tid4` = equipment. tid3: 1/2/3 armor, 4 shield, 5 accessory, 6 weapon. `3/3/tid3/tid4` = expendable, of which `3/3/4/*` is **ammunition** (tid4 1 = arrow, 2 = bolt) — the one expendable that is also equipped, wearing the same secondary slot as the shield. Corpus-verified: the `3/3/4/*` bucket is exactly 8 rows across all 10 `itemdata*.txt`, all ammo |
| 14 | Country | 0 = Chinese, 1 = European |
| 17 | CanSell | 1 = sellable to NPCs (0 on mall/quest items) — gates the sell modal |
| 24 | CanUse | 0 = nobody can use the item (0x704C); set on 695 of 12,061 rows, and not on two of the ten fireworks |
| 26 | Price | NPC **buy** price; `refpricepolicyofitem` mirrors it for shop packages (sword 890) |
| 27/28 | CostRepair / CostRevive | documented, not parsed (revive = 1.5× repair on every sampled row) |
| 31 | SellPrice | authored per-unit NPC **sell** value (sword 890→427, HP potion 60→21; ratio floors at 0.35 by degree) |
| 32–39 | Req1–4 | four pairs of a kind and the least level of it, `-1` in an unused kind. Kind 1 is the character's level (33 is what `ItemDataRow::required_level()` reads), 0x201 to 0x206 are the European masteries, and 2, 3 and 4 the level of a trader, a thief and a hunter. Those stand on 76 job suits and on nothing else, also on all that the masters sell (`ITEM_CH_M_TRADE_TRADER_04`: 20, and level 1 of the job). `ItemDataRow::requirements()`, `job_level()` |
| 52/53/54 | Resource / Drop / Icon path | `.bsr` / `.bsr` / `.ddj`. The 88 pieces of the armor sets of degree 11 have two of 52, joined by a comma: the second while the whole set is worn `[V PK2]` |
| 57 | MaxStack | 1 for unstackables |
| 58 | **Sex** | **0 = Woman, 1 = Man, 2 = Universal** (weapons & shields are always 2) |
| 61 | ItemClass | degree = `ceil(class/3)`. **`[BIN]`**, no longer an inherited label: the client asserts a class above 0, and the corpus is 11,923 / 11,923 in `{1..12}`. Of what is no equipment (TypeID2 3) the class **is** the grade: 903 of the 909 stones and tablets of the market's kinds 35 to 38 (`fmntidgroupmapdata.txt`) carry it at the end of their code names, `ITEM_ETC_ARCHEMY_MAGICSTONE_STR_07` in class 7. `ItemDataRow::grade()` has both |
| 62 | **SetID** | 0 = not a set item; else 1…42 → `refsetitemgroup` col 1 (set-bonus ladder). Corpus-verified across all 10 `itemdata*.txt` (12 079 rows): nonzero values are exactly 1–42, none out of range. **Not parsed today** |
| 94 | Range | weapon attack reach in **world units**, measured past the bodies rather than centre-to-centre. Corpus-verified, one value per TypeID4: dagger 3; sword/blade/axe/rod/staff/**harp** 6; spear/glaive/2h-sword 18; **bow and crossbow 180**. `ItemDataRow::attack_reach` returns it verbatim (what combat's approach consumes, floored by `EquippedWeapon::engagement_reach`); `attack_distance` divides by 10 for the tooltip's "m" (a display unit is 10 world units, `worldmap.md`) |
| 158 | how many blue values the item can have | 9 on 7928 of the 8650 equipment rows, 0 on 140, otherwise 1, 2 or 4; 0 on everything else |
| 159 | ChildItemCount | 1 on the 182 of 184 avatar dresses (`3/1/13/2`) that take an attachment, and on 16 of the 131 attachments (`3/1/13/3`); 0 on everything else |

## White-stat columns (variance-rolled ranges)

Each stat is a `(lower, upper)` pair; the concrete value on an instance is
`lower + (upper-lower) * bits/31`, where `bits` is a 5-bit slot of the item's
`variance` field (0x3013). `bits/31` is also the tooltip's `(+NN%)` enhancement
(+100% = max roll). **The stat columns differ by category** — armor/shield leave
the weapon columns zero and vice-versa:

| stat | weapon cols | armor/shield cols |
|------|-------------|-------------------|
| Durability | 63/64 | 63/64 |
| Physical defense (PD) | — | 65/66 |
| Block rate (shield) | — | 74/75 |
| Physical attack | 95/96 … 97/98 (min…max range) | — |
| Magical attack | 100/101 … 102/103 | — |
| Attack rate | 113/114 | — |
| Critical | 116/117 | — |
| Physical reinforce (÷10 = %) | 105/106 … 107/108 (range) | 82/83 (single) |
| Magical reinforce (÷10 = %) | 109/110 … 111/112 (range) | 84/85 (single) |

Verification: `ITEM_CH_M_HEAVY_01` has the highest phys-reinforce (82/83) and
`ITEM_CH_M_CLOTHES_01` the highest mag-reinforce (84/85) among garment types —
the defining signature of the two reinforcement columns. `ITEM_CH_SHIELD_01`
carries block rate 10~20 at 74/75.

The order of these 5-bit slots differs by category too, the first the lowest
bits [F OpenVSRO, e404152d5]. `ItemDataRow::white_values` has it for the server,
which reckons with it, and for the client, which shows it:

| category | slots 0, 1, 2, … |
|---|---|
| weapon | durability, phys. reinforce, mag. reinforce, attack rate, phys. attack, mag. attack, critical |
| armor | durability, phys. reinforce, mag. reinforce, phys. defense, mag. defense, parry rate |
| shield | durability, phys. reinforce, mag. reinforce, block rate, phys. defense, mag. defense |
| accessory | phys. absorption, mag. absorption |

There is no per-item rarity/Seal field in the 0x3013 stream; Seal-of-X items are
separate itemdata entries distinguished by the `_RARE` code-name suffix.

## magicoption.txt (item "blue" options)

Single file (no split), UTF-16LE, tab-separated, keyed by column 1 (`ID`). An
equipment item's `MagicParam.kind` (0x3013) is this ID; its `value` is the
rolled magnitude.

| col | field | notes |
|-----|-------|-------|
| 1 | ID | referenced by `MagicParam.kind` |
| 2 | CodeName | `MATTR_*` (e.g. `MATTR_STR`, `MATTR_DUR`, `MATTR_ATHANASIA`) |
| 3 | Operator | display sign: `+`, `-`, `-@` |
| 4 | Level | the degree of the equipment that a magic stone gives it to, 1 to 12 |
| 5 | chance | with which level equipment falls, whatever its degree: the first at which the chances of the levels so far add up to a draw between 0 and 1. `MATTR_STR` has 1 and always falls with level 1, `MATTR_ATHANASIA` has 0,3 and falls with one of the first four, `MATTR_REPAIR` has 0 and never falls. The comma is the decimal point |
| 7 | what it does | up to four letters as one number, the first letter highest, as in the skilldata parameters: `duru` = 1685418613 |
| 8–10 | amounts | two in each number, the upper 16 bits first; 0 is none. A magic stone gives one of them, each as often as the others |
| 29–48 | applicability | ten pairs of a kind and `1`: `weapon`, `shield`, `armor` or one piece of it (`helm`, `mail`, `pants`), `accessory` or one (`earring`, `necklace`, `ring`), a job suit, a piece of an avatar; `xxx` is none. The same in all rows of an option |

What columns 5, 7 to 10 and 29 to 48 stand for is the original's reading [F
OpenVSRO, e404152d5]. Of 32 items with blue values that characters of a vSRO
server have, up to the seventh degree, 31 have levels that fall that way [V
capture, peer vSRO]; the other, a shield, has two of level 5, as magic stones give
them. `MATTR_NOT_REPARABLE` has in column 9 by how many percent the item lasts
longer. `MATTR_DEC_MAXDUR`, `MATTR_REINFORCE_ITEM_SET` and the options of avatars
keep a least and a most amount in columns 9 and 10 instead, one in each.

The table has no localized `SN_*` key, so `MATTR_*` → English is mapped inline
in `sro_textdata/src/magicoption.rs` (`mattr_display`). The amount of an option that
helps in alchemy (`atha` = Immortal, `soli` = Steady, `luck` = Lucky, `astr` = Astral,
`ape` = Attribute Assimilation, `rep` = Available Number of Repair) is how often it
still does. The tooltip shows it as the original does, one less of the repairs
[F OpenVSRO, e404152d5]. The related
`magicoptionassign.txt` (item class → allowed `MATTR_*` list) **is** loaded, by
`client/src/assets/textdata/magicoptionassign.rs`: 74 rows keyed on the item's
`(TID3, TID4)`, covering 68 of the 70 pairs the player's 8650 equipment rows
use. It was called "server-side validation, not needed for display" here until
2026-10-26; it is both — the server still validates, and the client can say
*before* the round trip whether a stone belongs on an item. Our server draws the
blue values of fallen equipment from it. Its origin column (0/1/3) is not part
of the rule: the five pairs listed twice carry identical lists, and no pair
disagrees across origins.

A magic stone names its own option in its generic `Desc1` column
(`ItemDataRow::magic_stone_attribute`), measured over the player's 468 alchemy
stone rows: the 300 magic stones (176 of `3/3/11/1`, 124 of `3/3/11/7`) carry a
`MATTR_*` there, the 168 attribute stones (`3/3/11/2`) an elemental `NATTR_*`.

Consumers: `ItemDataRow::{gender, is_rare, stat_range}`,
`ClientMagicOptions`, and the inventory tooltip.
