# textdata: skilleffect.txt (characterInfo + skillaniset2 + skilleffectset)

Location: `Media.pk2/server_dep/silkroad/textdata/skilleffect.txt`. UTF-16LE,
tab-separated, split into three `#section` blocks: `characterInfo` (one row per
character), `skillaniset2` (one row per skill: animations + the aniset effect
slots) and `skilleffectset` (zero or more emission rows per skill, joined by
codename).
Parser: `parse_skilleffect` in `client/src/assets/textdata/skilleffect.rs`;
consumed by the cast pipeline (`client/src/plugins/skills/cast.rs`), by what a hit
shows and sounds like (`client/src/plugins/combat/hit_{effects,sounds}.rs`), by what a
unique rides on (`client/src/plugins/player/ride.rs`) and by what is left of who dies
(`client/src/plugins/player/death_model.rs`).

Headers recovered from real v1.188 data (0-based indices; ✔ = parsed).

## #section characterInfo (16 cols)

| col | field | notes |
|-----|-------|-------|
| 0 | ResourceFileID | ✔ codename of a character, or of a run of them: `COS_P_WOLF_001~039` (26 rows) |
| 1 | ResourceTypeName | ✔ the `object` of its rows in `effectsound.txt`; 353 of them for 1,296 rows. A character without a row has that of the one it is a copy of (`characterdata` col 4), and one with neither the first of the file, a player's |
| 2 | Size | ✔ how tall it is, where a man is 2: 8 for the White Snake, 20 for Seth |
| 3 | Ride Type | ✔ how the character and its ride go together. `none`: the character sits on the bone `saddle` of its ride (Tiger Girl, Uruchi). `RT_FIXED`: the ride does not turn with it (Ishade's ice). `RT_DUMMY`: the ride turns with it (Demon Shaitan's devil) |
| 4 | ride | ✔ the model of the ride, a `.bsr` inside Data.pk2, on 10 rows; `none` on the others. It has clips under the animation types of its rider, and plays them along with it |
| 5 | Die Bsr | ✔ the model that takes the place of its body when it dies on its feet, such as the shards of a tomb stone: a `.bsr` inside Data.pk2 with a fall (animation type 4) and what follows it (36) and no stand. 20 models on 50 rows, `none` on the others |
| 6 | Die Effect | |
| 7 | DamageBone | `none` in all rows |
| 8 | DamagePos | ✔ where a hit on it shows, `x,height,-reach`: above its feet, and from its middle towards who strikes (`0,13,-2` for players) |
| 9 | BloodType | ✔ what it gives off, an `.efp` in `hiteffect` by its bare name: blood on 805 rows, stone 114, wood 63, ice 26, metal 25; `none` on 256 |
| 10–15 | Dead Effect, … | |

## #section skillaniset2 (27 cols)

| col | field | notes |
|-----|-------|-------|
| 0 | Service | ✔ 1 = active row |
| 1 | (korean name) | e.g. `005__항마궁술 탄` |
| 2 | SkillID | ✔ codename join key = skilldata `basic_group`, e.g. `SKILL_CH_BOW_CRITICAL_A`. A skill without a group is here under its codename, a copy (skilldata col 6) as its original: it has no row of its own |
| 3 | Priority | ✔ which of the skills that run at an attacker its hits look and sound like: the highest with a `DamageEfp`. 0, 2 on the powers that lie on a weapon (`…_GIGONGTA_…`), 10 on the berserk |
| 4 | AniTRUE | |
| 5 | Hide Weapon | ✔ not 0: the weapon is out of sight while the skill runs, and leaves no streak |
| 6 | AniGroup | ✔ lowercased to match `.bsr` animation group names (`BOW`, …) |
| 7 | AniReady | ✔ charge/wind-up clip slot (`ANI_READY01`) |
| 8 | AniWait | ✔ |
| 9 | AniShot | ✔ shot clip slot (`ANI_SKILL_40`, mapped by `slot_to_anim_type`). Where 7 and 8 are `none` the wind-up is in this clip, which starts at once: most have a hit on the casting time (skilldata col 12) |
| 10–12 | Ani play Timing, Act W, Act S | |
| 13 | DefenseEfp | ✔ of a skill that guards: its `.efp` at who is hit, instead of the `DamageEfp`. 71 rows |
| 14 | DamageEfp | ✔ `.efp` of every hit on every target (`hiteffect\hit_3_critical.efp`), 1,250 rows |
| 15 | Length | ✔ of the streak behind the blade: milliseconds a point of it lasts, 0 to 240; with 0 (29 rows) there is nothing to see |
| 16 | Color | ✔ of the streak, `a,r,g,b` |
| 17 | Op. | how the streak is laid over the picture: `ONE` (added) in every row that has one |
| 18 | Texture | ✔ of the streak, in `textures\` of Particles.pk2: one of eight `mirage_texture_*.ddj`, 221 rows |
| 19 | start timing | `none` in every row with a streak |
| 20 | 화살 꼬리 (arrow tail) | ✔ trail `.efp` riding the projectile (`skill\china\mirage_bow_critical.efp`) |
| 21 | 화살 포스 (arrow force) | ✔ force aura `.efp`: draw phase + riding the projectile |
| 22 | Light Effect | `LIGHT_4` (unparsed) |
| 23 | Skill Object | |
| 24 | 허리 돌리기 (waist turn) | `none`/`Roll`/`Yaw`/`Pitch` — torso aim mode (unparsed) |
| 25 | 공격스킬여부 (is attack) | |
| 26 | 피 나올래? (show blood) | 0 on 68 rows; counts for what flies alone (unparsed) |

### What a hit shows

At who is hit, in the place of `DamagePos`, turned like who strikes [F OpenVSRO, e404152d5]:

1. the `DefenseEfp` of the strongest guard that runs at who is hit, else the `DamageEfp` of
   the strongest skill that runs at who strikes, which can be the blow itself;
2. with either, the `BloodType` of who is hit, unless a wall took the whole hit.

The rows of `skilleffectset` play besides, once per cast.

Our client shows this for every hit the player has a part in, or that lands on the
player's target. Of the hits among others it shows some 32 in a second, the nearest first.

### The streak behind a blade

While a skill runs, from the wind-up to the end of its clip [F OpenVSRO, e404152d5]:

1. whose: the one of the strongest skill that runs at who strikes and has a `Texture`, the
   blow itself last among equals. So a power on the weapon (2) colours every blow, also
   the blows of a weapon that leaves none of its own, and the berserk (10) all of them;
2. where: between the bones `ai_start` (grip, v = 1) and `ai_end` (tip, v = 0) of what is
   worn, or of the body itself, which 18 monsters have. At most the 20 youngest pairs, on
   a Catmull-Rom spline with four steps each, u = 0 now and 1 at the oldest;
3. how: `Texture` × `Color` × 2, times its alpha, added to the picture, over everything
   that stands before it.

The one row with a `Length` of 800 lasts 32 there, as the number is kept in a byte.

## #section skilleffectset (28 cols)

| col | field | notes |
|-----|-------|-------|
| 0 | SkillName | korean display name |
| 1 | SkillEffectID | ✔ join key → aniset SkillID |
| 2 | AniType | ✔ phase: `READY` / `SHOT` (and numbered `SHOT` variants) |
| 3 | StartEvent | ✔ which combat-hit keytime fires the row |
| 4–5 | DMG Event, DamageType | |
| 6 | Scale | ✔ `none`, `CHAR_BASE` or `MOB_BASE`: see [the size of an effect](#the-size-of-an-effect) |
| 7–10 | ID, Attach, Trade, Kill | |
| 11 | CreateCnt | ✔(fireworks) how many times the object is made. A firework goes off that often, one time every two seconds: 8 on the tadpole and the chain bomb. Of a skill it is how many fly, 2 to 5 on `SKILL_CH_BOW_SPECIAL_A` to `_D` (unparsed) [F OpenVSRO, e404152d5: `CIParticleObj`, `CIDecoSkill`] |
| 12 | Fade | |
| 13 | ActType | ✔ `AT_LOOP`, `AT_MOV_1TAR`/`AT_MOV_*` (projectile), `AT_TARGET`, `AT_TARGET_F`, `AT_DMG_POS`, … |
| 14 | MovTypeSpeed | ✔(type) `MOV_<type>,<delay?>,<speed_start>,<speed_end>` — projectile motion. AT_MOV census: 479 `MOV_STRAIGHT`, 116 `MOV_UPR` (parabolic arc: Berserker Arrow `SKILL_CH_BOW_AREA_A`, the base bow shot, Arrow Combo, catapults; plus one `MOV_MOV_UPR` typo row), 6 `MOV_PIERCE`, 4 `MOV_ROUND`. Speeds unparsed; client hardcodes `PROJECTILE_FLIGHT_SECS` |
| 15 | Param | ✔(arc) first number = the `MOV_UPR` arc size (player bows 40–60, catapults/bosses 200–500; straight rows are all `0,0,0`, a few UPR rows author 0 → client derives from distance). Playtest-calibrated reading: an initial vertical **speed** (units/s), apex = `Param·T/4` over flight time T (≈5 units for bows at T = 0.35 s) — direct height and height/4 both read far too steep; exact exe semantics unverified |
| 16 | Act Option | |
| 17 | Obj Path | ✔ directory of the emitted object |
| 18 | ObjName | ✔ `.efp` particle or `.bsr` model (bow arrow: `cha_arrow_normal.bsr`). 26 buffs hang a balloon on their body and 2 a flag |
| 19 | StartBone | ✔ caster bone anchor (`Bip01 R Hand`): the effect is where the bone is and turns with it. After `@` or `#` it does not turn with it. `*` is no bone but the top of the character, in 191 rows [F OpenVSRO, e404152d5] |
| 20 | StartOffset | ✔ `x,y,z` in SRO units |
| 21 | TargetBone | ✔(`*`) the top of the target, in 6 rows; the names of bones in 171 rows are unparsed |
| 22 | TargetOffset | ✔ where at the target something lands or stands |
| 23 | ObjName2 | ✔ `.efp` that a flying object bursts into where it lands; one that stands has none |
| 24 | Rotate | ✔ degrees that an effect on its caster is turned by, in the frame of its bone: up to 360 from x towards z, the next 360 from y towards z, all after them from x towards y. So 810 is a quarter turn about the line ahead, and 990 the same the other way. In 262 rows: the cuts of swords and daggers, the smoke of guardians, balloons, the arrow in the hand. What flies or stands at the target is not turned, though 7 rows say so [F OpenVSRO, e404152d5] |
| 25 | Script | ✔ `SCT_SHAKECAM0` to `3` shake the view when the row begins, `SCT_SHAKECAM_MOV0` to `3` where its object lands: 0.5, 2, 3 or 4 units to either side [F OpenVSRO, e404152d5: `CGInterface`]; `SCT_MOVER` on the falcon; `SCT_EFFECT_SCALE` for [the size of an effect](#the-size-of-an-effect), in 75 rows. `SCT_MAT,64,16,0,140,32,0,1000`: as long as the state lasts, its body goes between two colours, red, green and blue, in so many ms from one to the other (16 rows: berserk, the Flame Master, who is turned to stone). `SCT_CHAR_SCALE,1.1,1000`: it grows to so many times its size in so many ms, and shrinks back afterwards (13 rows: berserk, the skills of the Devil's Spirit dresses). Unparsed: `SCT_ARROW` on the nocked arrow, `SCT_RUT` (a turn, in degrees) |
| 26 | SndBegin | ✔ sound of the beginning, below `Data.pk2:prim/snd/`; after the delay of col 14. 910 rows, 54 of them show nothing |
| 27 | SndEnd | ✔ sound of the arrival of what flies, 113 rows |

### The size of an effect

It does not change once the effect is there [F OpenVSRO, e404152d5: `CIDecoSkill`]:

| rows | size |
|------|------|
| of a cast (`READY`, `WAIT`, `SHOT`) | the scale of the caster × `SCT_EFFECT_SCALE` |
| of these, `AT_TARGET`, and what a flying object bursts into | 1 |
| of these, `AT_TARGET_F` and `AT_DMG_POS`; and what a state shows (`ACT_S`, `ACT_L`) | by `Scale`: 1 for `none`, half the `Size` of the body × its scale for `CHAR_BASE`, its scale × `SCT_EFFECT_SCALE` for `MOB_BASE` |

The scale of a body is that of `characterdata` × that of its rarity. The height that a player
chose does not count.

Our client gives what is on a body this size. What flies or stands beside a body has 1.

## Orientation conventions (why the parsed columns are enough)

Directional `.efp`s are authored along their own local **+Z** while `.bsr`
models face **−Z** like character bodies — see the authoring-convention note
in `efp-jmxveff.md` and the `shot_rotation`/`model_shot_rotation` helpers in
`client/src/plugins/skills/cast.rs`. Effect rows carry no per-row aim data;
the shot frame comes entirely from caster→target geometry.

Verification sample (`SKILL_CH_BOW_CRITICAL_A`, "Anti Devil Bow - Missile"):
aniset row carries `DamageEfp = hiteffect\hit_3_critical.efp`, arrow tail
`skill\china\mirage_bow_critical.efp`, arrow force
`skill\china\force_bow_critical_a.efp`; its two effectset rows are the READY
nocked arrow (`Rotate=90`, `SCT_ARROW`) and the SHOT flying arrow
(`AT_MOV_1TAR`, `MOV_STRAIGHT,0,500,500`), both `cha_arrow_normal.bsr` on
`Bip01 R Hand`. Pinned by the `--ignored` test `parses_real_skilleffect` in
`client/src/assets/textdata/skilleffect.rs`.

## What an `AT_TARGET` row shows falls or stands

With a speed (the third value of `MovTypeSpeed`) the object of an `AT_TARGET` row flies
from `StartOffset` to `TargetOffset`. Both count from the target, in the directions of the
world. Without a speed it stands at `TargetOffset`, and that offset turns with the target.
Either way it begins after the delay, the second value of `MovTypeSpeed`
[F OpenVSRO, e404152d5: `CIDecoSkill`, `CIDecoMoveObj`, `CIDecoStopObj`]. 207 rows fly and
138 stand.

- 106 of the rows that fly have a `.bsr` model, such as the rocks of Blindmon, Kerberos and
  Tahomet. A model that falls straight down stays upright and looks along the x axis.
- The others have an effect, such as the 20 icicles of Snow Storm
  (`SKILL_CH_COLD_GIGONGSUL_B` and `_D`): `MOV_STRAIGHT,<0 to 900>,200,300` from
  `(x,100,z)` to `(x,0,z)`. The `.efp` itself has no rotation, velocity or gravity. Its mesh
  is long along the z axis, and the trail is at −Z.
- `ObjName2` shows where a flying object lands. An object that stands never shows it.

The client lets them fall in `client/src/plugins/skills/falling.rs`. Two things are
simplified. The original picks a speed between the third and the fourth value, we always
take the third. And it makes the offset of what stands larger for a taller target.

## Known gaps (audited 2026-08-05)

- **Chain sequencing** (skilldata ChainCode, col 9): **a chain is ONE animation.**
  All of a chain's segments carry the same skilldata `Basic_Group`, and this
  section is keyed on exactly that — so a combo has exactly one `skillaniset2`
  row, one `AniShot`, one clip. Corpus-wide: **1873/1873 chains share one
  group; none has a per-segment animation.** The `.ban` matches to the
  millisecond (`skill_ch_sword_chain_b.ban` = 2433 ms = the sum of Blood
  Chain's four segment durations; its hit keytimes sit on the segment
  boundaries). Online the server announces each segment as its own 0xB070, so
  the client plays the clip once at segment 1 and lands segment *i*'s damage on
  the clip's *i*-th combat-hit keytime (`cast::RunningSwings`) — the
  continuations are damage, not animation. The offline simulator still
  sequences the chain itself (`skills::cast::advance_chain_casts`, #205).
  UNKNOWN: how to pair segments to keytimes when a clip has MORE hit events
  than segments (Billow Chain: 6 events / 5 segments) — segment *i* → event *i*
  is the current mapping, and the segment boundaries are a subset of the
  keytimes, but nothing labels them.
- **Authored projectile speeds** (`MovTypeSpeed` args 2/3) are now honoured on
  **every** path (`cast::projectile_speed`), not just the AT_TARGET one.
  Previously caster→target flights used skilldata col 16 `Action_FlyingSpeed`,
  which is **not a speed**: censused over the user's Media.pk2, every skill
  carrying an `AT_MOV_*` emission has col 16 equal to either **0 (71 skills)
  or 400 (58 skills)** — a has-a-projectile flag. The effectset carries the
  real spread (100/150/200/250/300/350/400/420/450/500/600 plus ramps), and of
  the 606 `AT_MOV_*` rows, 183 join a player skilldata row and only **9
  agree**. So everything flew at a uniform 400: Soul Cut Blade's blade force
  (authored 300 over its 120-unit `Action_Range`) arrived in 0.30 s instead of
  0.40, a bow arrow (authored 500) in 0.375 s instead of 0.30. Col 16 is kept
  as the fallback when a row authors no `MovTypeSpeed`.
  Still simplified: a **ramped** row (`250,300`; `230,0`) keeps only its start
  speed, and the `MovTypeSpeed` delay arg is used only for `AT_TARGET`,
  `AT_TARGET_F` and `AT_DMG_POS` rows and for the sound of a row.
- The tooltip stat walker (`skilldata.rs::stat_lines`) still stops at ~35
  unverified tags; top truncators by CH row count: `fz` 210, `bl` 133,
  `kb` 126, `bu` 123, `ko` 87, `sl` 86, `da` 85, `br` 72, `onff` 65, `es` 61.
  Of these, **`kb` and `ko` are no longer unknown**: they are the block and
  crit chance params (`kb` argc 2, `ko` argc 2; sibling `ck` = parry, argc 1),
  resolved from the server-side skill-effect applier — see
. They still truncate the walk
  only because `stat_lines` has not been extended with them. The rest
  (`fz`/`bl`/`bu`/`sl`/`da`/`br`/`onff`/`es`) stay UNKNOWN; the same
  writer-disassembly method resolves each.
- `summ` renders a stat line but no hawk COS entity is spawned; `tele`
  (teleport), `resu` (resurrect), HP/MP drain tags are unimplemented.
- Item-granted buffs (potions/scrolls) have no item-use pipeline; the magic
  state board only shows skill buffs + stun/freeze debuffs.

## Animation slot → `ResourceAnimationType` id

`slot_to_anim_type` (`client/src/assets/textdata/skilleffect.rs`) turns the
symbolic slot strings in cols 7/8/9 into the `typ` id carried by a `.bsr`
`PrimAnimationGroup` entry. **The id space is non-contiguous** — the ATTACK
series is interrupted twice, by `HAMMER`/`HANDLOOF`/`TROW` (187-189) and by
`SHOT` (191) — so it is a table, not a formula.

| slot | id | slot | id |
|---|---|---|---|
| `ANI_ATTACK1` | 2 | `ANI_ATTACK9` | 190 |
| `ANI_ATTACK2` | 5 | `ANI_ATTACK10` | 192 |
| `ANI_ATTACK3` | 16 | `ANI_ATTACK11` | 193 |
| `ANI_ATTACK4` | 17 | `ANI_ATTACK12` | 194 |
| `ANI_ATTACK5` | 183 | `ANI_ATTACK13` | 195 |
| `ANI_ATTACK6` | 184 | `ANI_ATTACK14` | 196 |
| `ANI_ATTACK7` | 185 | `ANI_ATTACK15` | 197 |
| `ANI_ATTACK8` | 186 | `ANI_ATTACK16` | 198 |
| `ANI_SHOT` | 191 | `ANI_ATTACK17`+ | — (no id) |

Sources: `JMX-File-Editor/.../JMXVRES/PrimAnimationType.cs:29-43`; `ATTACK16`
appears only in `SilkroadDoc-wiki/ResourceAnimationType.md:42`. Both are
corpus-confirmed against the user's PK2s (7,714 `.bsr` group tables): every
`*_attackNN.ban` stem for NN = 08..16 sits on the id above at **100%**, and id
187 carries only `skill_{ch,eu}_fortresshammer` — never an `attack09` clip.

Until 2026-08-12 the ATTACK arm extrapolated `178 + n` past ATTACK4, which is
right for 5-8 but put ATTACK9 on `HAMMER` and shifted ATTACK10+ by two. Ten
enabled `skillaniset2` rows hit it (four `ANI_ATTACK9`, plus Seth's
`ANI_ATTACK10`/`12`/`13`/`14`/`15`/`16`): eight resolved to an id their mob's
group table does not carry and silently played no clip, while
`MSKILL_SD_SETH_ATTACK14` and `..._ATTACK16` resolved onto real but *wrong*
clips (`seth_t3_attack10_shot`, `seth_t3_attack12`).

**Still unmapped** (slots the data uses but `slot_to_anim_type` returns `None`
for): `ANI_HAMMER` (187) and `ANI_TROW` (189), used by
`SKILL_{CH,EU}_FORTRESSWEAPON`, `SKILL_FORT_SHOCK_BOMB` and
`SKILL_EVENT_GHOST_AMULET`; and comma-separated multi-slot lists
(`ANI_ATTACK1,ANI_ATTACK2`) on 15 basic-attack rows.
