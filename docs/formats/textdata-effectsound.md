# `effectsound.txt` — the SFX registry

_Measured in the user's own `Media.pk2`, 2026-08-16. Parser:
`client/src/assets/textdata/effectsound.rs`. Issue #773 (EP-22.2)._

`media://server_dep/silkroad/textdata/effectsound.txt` is the client's
sound-effect index: it answers "what does *this situation* sound like".
CP949, no BOM, tab separated, 6,583 lines.

## Columns

Line 1 is the file's own legend:

```
//	object	handle	skill_ID	event1	event2	event3	blank	folder	filename	volume	description1
	ITEM	SND_EQUIP	-	SWORD	-	-	0	ui\	itSword.wav	80	한손검 장착음(중국, 유럽)
```

| # | column | meaning |
|---|---|---|
| 0 | *(marker)* | empty on a data row, `//` on the legend and the section comments |
| 1 | `object` | who makes the sound: `PLAYER`, `UI`, `ITEM`, `MOB_*`, `COS_*`, `PCM_*`, `STRUCTURE_*` |
| 2 | `handle` | what happens: `SND_DMG`, `SND_SWING1`, `VOC_SHOUT1`, `SND_BUTTON_CLICK`, … |
| 3 | `skill_ID` | the skill this row belongs to, or `-` |
| 4-6 | `event1..3` | sub-qualifiers: weapon type (`SWORD`), ground (`FIELD`/`DIRT`), variant |
| 7 | `blank` | how many times the row then stays silent, 0-23 (below) |
| 8 | `folder` | subfolder under `Data.pk2:prim/snd/`, back-slashed, sometimes without the trailing `\` |
| 9 | `filename` | the `.wav`, or `-` for a deliberately silent row |
| 10 | `volume` | 0-100, per row; `-` where unstated |
| 11 | `description1` | Korean editor comment |

A sound is therefore addressed by the **tuple** `(object, handle, skill_ID,
event1..3)`, not by an id, and `-` is the wildcard/none marker in every column.

Of several rows at one address the original picks one at random. A row with a number in
column 7 plays, and then stays silent that many times it is picked, whoever asks for it:
so a crowd that stands about does not growl at once. 110 rows have one, up to 23
[F OpenVSRO, e404152d5].

## Shape of the shipped v1.188 table

| measure | value |
|---|---|
| lines / data rows | 6,583 / 5,674 |
| distinct `object` values | 292 (`PLAYER` alone has 733 rows) |
| registered addresses | 5,083 sounding — 390 carry more than one row (`PCF_KANGSI/VOC_AVOID`: 7) |
| rows with no `filename` (`-`) | 27 |
| rows with no `volume` (`-`) | 17 |
| distinct `.wav` paths | 1,861, of which **38 are not in the archive** |
| `volume` distribution | 100 (4,108), 80 (1,509), 60 (21), 70/90/50/40/30/99 (rest) |

A row whose file is missing from the archive is *data*, not a defect: the row is
kept and the asset load simply fails for it.

## Where the files live

`folder` + `filename` are rooted at `prim/snd/` inside **Data.pk2**, e.g.
`ui\` + `uibutton_a.wav` → `data://prim/snd/ui/uibutton_a.wav` — the path the
client hard-coded before this table was parsed. Paths are lowercased on the way
in; `bevy_pk2` normalizes archive lookups the same way
(`sro_formats/src/pk2/archive.rs:68`), which matters because the table mixes
`Player\` with `player\`.

## The `UI` block (32 rows)

The UI rows are the ones a client can use before any game world exists:

| handle | file | volume |
|---|---|---|
| `SND_BUTTON_CLICK` | `uibutton_a.wav`, `uibutton_b.wav` | 80 |
| `SND_WINDOW_OPEN` / `SND_WINDOW_CLOSE` | `uiwinopen.wav` / `uiwinclose.wav` | 80 |
| `SND_ERROR` | `Error.wav` | 80 |
| `SND_ELIXIR_USE` | `Elixir_Use.wav` | 50 |
| `SND_ELIXIR_SUCCESS/_FAILURE/_DESTROY` | `Elixir_Suc/Fail/Des.wav` | 100 |
| `SND_REPAIR` / `SND_REVIVE` | `itRepair_a/b/c.wav` / `itRevive.wav` | 80 |
| `SND_EQDANGER` / `SND_EQBREAK` | `itembreak.wav` / `Itemdanger.wav` | 80 |

The per-row `volume` is the number a call site cannot invent, and it is why the
table has to be loaded rather than hard-coding paths where sounds are played.

## What a hit sounds like

`client/src/plugins/combat/hit_sounds.rs`, 100 ms after the hit, at who strikes. The
skill is its `basic_group`, or its codename where it has none (monsters). A copy is heard
as its original.

| who | address |
|---|---|
| player | `PLAYER / SND_DMG / <skill>`; the power on the weapon goes before the skill |
| player, critical | `PLAYER / SND_CRIDMG` |
| player in berserk | `PLAYER / SND_DMG / - / HWAN`, critical `SND_CRIDMG` |
| monster | `<class> / SND_DMG / <skill>`, critical `SND_CRIDMG` where there is one; the class is col 1 of `characterInfo` in `skilleffect.txt` |

Two are heard at who is hit: `PLAYER / SND_BLOCKING / - / - / NORMAL` when a shield
blocks, and `PLAYER / SND_DDMG / <wall>` instead of the blow while a wall stands.

## What an animation sounds like

`client/src/plugins/animation_sounds/tracks.rs`. A sound track of a model names a handle
([`bsr-jmxvres.md`](bsr-jmxvres.md)), and who plays the animation gives the rest of the
address [F OpenVSRO, e404152d5]. The class is col 1 of `characterInfo`, the skill that of
the animation, as for a hit.

| handle | player | everybody else |
|---|---|---|
| `SND_WALK1..3`, `SND_RUN1..3` | `PLAYER / <handle> / - / FIELD / <ground>` | `<class> / <handle>` |
| `SND_SWING1..4` | `PLAYER / <handle> / - / <weapon>`, `PUNCH` without one | `<class> / <handle> / <skill>` |
| the same in berserk | `PLAYER / SND_SWING3 / - / HWAN / <weapon>` | |
| `SND_SWING_S1..4` | `PLAYER / <handle> / <skill>` | `<class> / <handle> / <skill>` |
| `VOC_SHOUT1..2` | `<class> / <handle>` | `<class> / <handle> / <skill>` |
| `VOC_MOAN` | `<class> / <handle> / - / NORMAL`, `CRITYCAL` when the last hit was one | the same |
| `SND_BLOCKING` | `PLAYER / <handle> / - / - / NORMAL`, or `CRITYCAL` | silent |
| `SND_STAND`, `SND_STAND1..4`, `SND_DEATH`, `SND_DEATH1..2`, `VOC_DEATH` | `<class> / <handle>` | the same |
| `SND_PICKUP` | `ITEM / <handle>` | the same |

Every other handle is silent, among them two that many models have: `SND_RUN` and
`SND_WALK` without a number. So is an address without a row: a glaive has none for
`SND_SWING1`, and its plain blow makes no sound.

The ground is that of the tile the player stands on
([`nvm-jmxvnvm.md`](nvm-jmxvnvm.md#tilemap)), and `DIRT` on what is not the terrain, such
as a bridge. All 14 grounds have their rows; `DEEPWATER`, `ASHFIELD`, `METAL`, `WOOD` and
`CLOUD` have no tile in this build.

## Verified against the running client

`SCENE=intro_v2` boot, 2026-08-16:
`INFO client::plugins::textdata: loaded 5674 effect sound rows (5083 addresses, 27 mute)`.
