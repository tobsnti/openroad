# textdata: charactervisualchange.txt

Location: `Media.pk2/server_dep/silkroad/textdata/charactervisualchange.txt`, one file,
UTF-16LE, tab-separated, 283 rows. Its first line names the 21 columns. The table says
which of the pieces a character wears appear on its body.

Parser: `sro_textdata/src/visualchange.rs`, for the models that items bring on top of their own,
and `sro_textdata/src/skillchange.rs`, for what a skill makes of a character.
`client/src/commands/outfit.rs` holds what follows from the table for armour, suits, capes and
costumes, `client/src/plugins/capes.rs` the models of the capes.

## Columns

| col | name in the file | tag | notes |
|-----|------------------|-----|-------|
| 0 | `Service` | `[V]` | 1 in every row |
| 1, 2 | `ID`, `Name` | `[V]` | the names are Korean notes, such as "avatar (MAIL_ADDON)" |
| 3 | `ConditionID` | `[V]` values, `[S]` meaning | what the row is for: 1 equipment, 2 costume, 3 skill, 4 an item by its code name, 5 siege, 6 default clothes, 7 transformed |
| 4 | `AttachType` | `[V]` | 1 in every row; meaning UNKNOWN |
| 5-8 | `Pram1`..`Pram4` | `[V]` | conditions 1, 2 and 6: `Pram1` is the type of the item, `TypeID1 << 2 \| TypeID2 << 5 \| TypeID3 << 7 \| TypeID4 << 11`, plus 1 for the item mall |
| 9-12 | `StrPram1`..`StrPram4` | `[V]` | conditions 3 and 4: the code name of the skill or the item |
| 13 | `Slot` | `[V]` | the places of the body the piece takes, one bit each |
| 14, 15 | `OverlapSlot`, `OverlapSlotGroup` | `[V]` | the places that the pieces of one group share |
| 16 | `Priority` | `[V]` | whose turn it is, the lowest first |
| 17 | `MaterialID` | `[V]` | 0 in all rows but two; meaning UNKNOWN |
| 18 | `AnimationName` | `[V]` | a set of animations of the character, `xxx` for none |
| 19, 20 | `BsrName(M)`, `BsrName(F)` | `[V]` | the model for a man and a woman, `xxx` for that of the item |

## Which piece appears

The pieces are put on in the order of `Priority`. One whose `Slot` hits a place that is taken
is left out, except for the places its own group shares
`[F OpenVSRO, e404152d5: CCObjCharacter::RebuildEquipmentVisuals]`.

| piece | type | `Slot` | `Priority` |
|-------|------|--------|------------|
| trader's, hunter's, event suit | 3-1-7-1, -3, -4 | `0x0700` | 10 |
| thief's suit, whole suits | 3-1-7-2, -6, -7 | `0x073F` | 10 |
| cape of the free battle | by skill, `SYSTEM_FREEPVP_*` | `0x0500`, shares `0x0200` | 60 |
| devil: body, shoulders, head | by skill, `SKILL_MALL_NASRUN_*` | `0x073A`, `0x0204`, `0x0A01`, each shares `0x0200` | 60 |
| costume: hat | 3-1-13-1 | `0x0A01`, shares `0x0200` | 70 |
| costume: dress | 3-1-13-2 | `0x023E`, shares `0x0200` | 70 |
| costume: attachment | 3-1-13-3 | `0x0500`, shares `0x0200` | 90 |
| costume: flag | 3-1-13-4 | `0x0500`, shares `0x0200` | 110 |
| helmet | TypeID4 1 | `0x0801` | 250 |
| shoulders, chest, hands, legs, feet | TypeID4 2, 3, 5, 4, 6 | `0x0004`, `0x0002`, `0x0008`, `0x0010`, `0x0020` | 250 |

So a dress hides all armour but the helmet, a hat hides the helmet, and under a cape or a
suit no costume is seen. The capes are group 2 and the costumes group 1, which is why
`0x0200` is not shared between them.

The rows for a dress with `0x073E`, which would leave out an attachment, fit no dress of the
1.188 data: all 184 have `0x023E` or `0x023F` in `itemdata`.

## A second model

The 28 rows with condition 4 name an item. On top of its own model it brings the one of the row,
whichever of the two is set `[F OpenVSRO, e404152d5: CCObjCharacter::LoadEquipmentVisual]`. For the
Angel Wing Dress, the Devil Wing Dress and the Angel Powers Dress, each for a man and a woman, that
is a pair of wings. The other rows repeat the item's own model, or their item is not in `itemdata`.

## A set of animations

`AnimationName` of the piece that appears goes before the set of the weapon, for each type it
has, but not in the saddle `[F OpenVSRO, e404152d5: CCObjCharacter::AddVisualMask]`. 20 rows with
condition 4 name `avatar_wing`, and 18 of their items are in `itemdata`: the costumes with wings,
some of which have them in their own model. In all 55 playable bodies this set has one entry, for
type 7, so who wears wings flies instead of running. The wings have an animation of their own for
the types 0 and 7.

## What a skill makes of a character

The 85 rows with condition 3 name a skill in `StrPram1`: 10 are the capes of the free battle, the
others belong to 26 skills of the devil's spirits and their like (`SKILL_*_NASRUN_*`, `_AMALRUN_*`
and `_ELECTUS_*`), up to three to each. As long as such a skill is on a character, it wears the models
of the rows in place of its clothes and moves with their set, `avatar_nasrun1` to `avatar_nasrun3`:
types 0, 1, 7 and 61, and 40, 91 and 191 for the skill itself. The row of the body has two more
columns, which only count where the body appears
`[F OpenVSRO, e404152d5: Condition_SkillCodeName]`:

- `StrPram2` is the row of `skilleffect.txt` that is seen meanwhile.
- `Pram2` says what the character stirs up `[F OpenVSRO, e404152d5: CICUser::OnPendingStateEntered]`:
  1 nothing, 2 at a run `EFFECT_NASRUN_NASRUN_RUN_01`, 3 that and at a walk
  `EFFECT_NASRUN_NASRUN_RUN_02`.

What the character holds is out of sight while it moves with one of these sets, and comes back for a
blow of the weapon `[F OpenVSRO, e404152d5: CICharactor::ApplyActionFlagRule]`.
