# Quick-state bars (Media.pk2 + options)

The two small gauge windows the original draws over the head of a character: HP and MP for a
player, HP alone for a COS or a monster (`client/src/plugins/hud/quick_state.rs`). The files and
numbers below are read from the v1.188 data. The rules for who has a bar and where it stands are
`[F OpenVSRO, e404152d5]`: facts of a reimplementation, not yet confirmed by a capture.

## Windows — `Media.pk2/resinfo/ifquickstatewnd.txt`, `ifquickstatehalfwnd.txt`

One section `Create` each, of size 0×0. `ginterface.txt` gives the register size (`:25-43`: 76×12 for
`CIFQuickStateWnd`, ID 420; `:6-24`: 76×8 for `CIFQuickStateHalfWnd`, ID 421). Controls, in window space:

| File | Control | Type | ID | Rect | Art |
|---|---|---|---|---|---|
| full | `GDR_QUICK_STATE_WND_MP` | CIFGauge | 2 | 2,7,70,4 | none |
| full | `GDR_QUICK_STATE_WND_HP` | CIFGauge | 1 | 2,1,70,4 | none |
| full | `GDR_QUICK_STATE_WND_BACKGROUND` | CIFStatic | 0 | 0,0,74,12 | `quick_hpmp_form.ddj`, UV to 0.973684 × 1 |
| half | `GDR_QUICK_STATE_HARF_WND_HP` | CIFGauge | 1 | 2,1,70,4 | none |
| half | `GDR_QUICK_STATE_HARF_WND_BACKGROUND` | CIFStatic | 0 | 0,0,74,6 | `quick_hp_form.ddj`, UV to 0.973684 × 0.75 |

The art is `interface\ifcommon\`. The first listed control is the topmost, so MP is drawn over HP and
both over the frame. Two things the files do not say:

- Every control has `Text` "0" (32 of the 3,742 `Text` entries of resinfo are a literal "0"). It
  is a leftover, not a label, and is not drawn.
- The gauges have no `DDJ`. The original sets their art in code: `quick_hp.ddj` for HP in both
  windows, `quick_mp.ddj` for MP, in `interface\ifcommon\` `[F OpenVSRO, e404152d5]`. Both images are in
  the player's unpacked PK2 (`Media/interface/ifcommon/`).

The frames are cut at 0.973684 of their width: of the 76 px of the register size, 74 are drawn.

## How full, and for whom `[F OpenVSRO, e404152d5]`

A gauge is filled at once (no animation) to `min(value, maximum) / maximum`. A maximum of 0 gives
no bar. Four checkboxes of the options window switch the kinds on (`SROptionSet` ids 2021 to 2024,
texts `UIIT_STT_QUICKSTATE_OWNER`, `_COS`, `_PARTY`, `_MONSTER`). All four ship off.

| Id | Who | Window | Rule |
|---|---|---|---|
| 2021 | the local player | full | needs both maxima |
| 2022 | the player's own COS | half | not a grab pet; a mount only while the player is on foot |
| 2023 | members of the party | full | found by name, never the local player; the party packet gives 10 % steps |
| 2024 | monsters | half | only the one that is selected |

## Where it stands `[F OpenVSRO, e404152d5]`

The top edge of the window is 25 px over the point the name is centred on, and the window is centred
on that point by its register width (76). The original raises it another 20 px for each line the name
plate has over the name (guild; the owner of a COS). It draws the bar with the name, so not with the
labels off, not past 300 units from the player, and not for a hidden character.

## Differences, each `[U]`

- The name here hangs from its lower edge, so the top edge is `25 + 8` px over its point. The 8 is
  half a line of the 13 px name font (13 * 1.2 = 15.6 px in Bevy, rounded); our estimate, not data.
- Centred on the 74 px drawn, not on 76.
- The lines over the name are not counted: with a guild line the bar covers it. Reading them is the
  nameplate's to give.
- The bar does not follow the name options or the line of sight. Its distance limit is the one of
  the other overlays (600 from the camera), so that the name and the bar leave together.
- A party member has a bar only while spawned near the player, with the wire's 10 % steps.
- Monsters that show their health by an NPC flag (event NPCs) have no bar.
