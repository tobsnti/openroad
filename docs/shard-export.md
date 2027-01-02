# Tables from the server database

The original server keeps some game data only in its shard database; the
client's `textdata` does not have it. `shard_export` writes the tables our
server uses, or will use, from the user's own backup of that database to text
files. The server reads them with the same reader as the `textdata` tables.

```sh
cargo run -p shard_export -- "<folder>/SRO_VT_SHARD.bak" "<textdata folder>"
```

The textdata folder is the one `OPENROAD_TEXTDATA_DIR` names. The files are the
user's game data, like the rest of that folder: they never go into this
repository. A data manifest of the folder has to be written anew afterwards
(`data_manifest`).

| File | Table | Row type (`sro_textdata::nest`) | Holds |
|---|---|---|---|
| `refnest.tsv` | `Tab_RefNest` | `RefNest` | where monsters and NPCs come from: place, radius, number, time to the next one |
| `refhive.tsv` | `Tab_RefHive` | `RefHive` | nests that count together: the places of a unique monster, or a hunting ground whose monsters come back sooner for a crowd |
| `reftactics.tsv` | `Tab_RefTactics` | `RefTactics` | which monster a nest makes, how far it sees and follows, whether it attacks first |
| `refaiskill.tsv` | `Tab_RefAISkill` | `RefAiSkill` | skills a monster casts at a share of its HP or at an interval |
| `refobjcharextraskill.tsv` | `_RefObjCharExtraSkill` | `RefObjCharExtraSkill` | more skills of a monster than `characterdata` has room for |
| `refobjchar.tsv` | `_RefObjChar` | `RefObjChar` | how much a monster keeps off of each state that a hit brings |
| `refobjcommon.tsv` | `_RefObjCommon` | `RefObjCommon` | which row of `refobjchar.tsv` a monster has |

The worlds of which there are copies, such as dungeons and arenas:

| File | Table | Row type (`sro_textdata::gameworld`) | Holds |
|---|---|---|---|
| `refgame_world.tsv` | `_RefGame_World` | `RefGameWorld` | how many copies of a world there may be, for how many characters each, and how long one is there |
| `refinstance_world_start_pos.tsv` | `_RefInstance_World_Start_Pos` | `RefStartPos` | where characters come into one |
| `refgameworldbindgameworldgroup.tsv` | `_RefGameWorldBindGameWorldGroup` | `RefWorldGroup` | which of them belong together: who was in one is kept out of the others for a while |
| `refgameworldnpc.tsv` | `_RefGameWorldNPC` | `RefGameWorldNpc` | where something comes up in a world: the monsters of an arena, for which levels, and what a team gets for killing one, its flags, and the helpers of Haroeris and Seth |

What happens in a world when something else does, such as a gate that opens when the monsters in
front of it are dead. All of it is a trigger. Where one of these files is missing, the server names
it at its start, and the doors of the Forgotten World stand open:

| File | Table | Row type (`sro_textdata::trigger`) | Holds |
|---|---|---|---|
| `reftrigger.tsv` | `_RefTrigger` | `RefTrigger` | the triggers, and which of them work more than once |
| `refgameworldbindtriggercategory.tsv` | `_RefGameWorldBindTriggerCategory` | `RefGameWorldBindTriggerCategory` | the categories of triggers that a world has |
| `reftriggercategorybindtrigger.tsv` | `_RefTriggerCategoryBindTrigger` | `RefTriggerCategoryBindTrigger` | the triggers of a category |
| `reftriggerbindevent.tsv`, `reftriggerbindcondition.tsv`, `reftriggerbindaction.tsv` | `_RefTriggerBindEvent`, `_RefTriggerBindCondition`, `_RefTriggerBindAction` | named like the tables | what sets a trigger off, what must be true then, and what follows, in its order |
| `reftriggerevent.tsv`, `reftriggercondition.tsv`, `reftriggeraction.tsv` | `_RefTriggerEvent`, `_RefTriggerCondition`, `_RefTriggerAction` | named like the tables | of which kind each of those is |
| `reftriggerconditionparam.tsv`, `reftriggeractionparam.tsv` | `_RefTriggerConditionParam`, `_RefTriggerActionParam` | named like the tables | which monsters, which door, which text |
| `reftriggercommon.tsv` | `_RefTriggerCommon` | `RefTriggerCommon` | the names of the kinds |

The weather:

| File | Table | Row type (`sro_textdata::climate`) | Holds |
|---|---|---|---|
| `refclimate.tsv` | `_RefClimate` | `RefClimate` | how often it rains or snows in a climate, how much and how long; `refregion.txt` says which regions have it |

The trade between the towns:

| File | Table | Row type (`sro_textdata::quotation`) | Holds |
|---|---|---|---|
| `itemquotation.tsv` | `_ItemQuotation` | `ItemQuotation` | what a special trader pays for a good of another town, and how much its stock changes that |

The war for the fortresses:

| File | Table | Row type (`sro_textdata::siegereward`) | Holds |
|---|---|---|---|
| `refsiegefortressrewards.tsv` | `_RefSiegeFortressRewards` | `RefSiegeFortressReward` | what a guild gets for a fortress that it holds after the war |
| `refsiegequest.tsv` | `_RefSiegeQuest` | `RefSiegeQuest` | the deeds in the war: how many towers, gates, guards or characters |
| `refsiegequestreward.tsv` | `_RefSiegeQuestReward` | `RefSiegeQuestReward` | what each deed brings |

What monsters drop:

| File | Table | Row type (`sro_textdata::drops`) | Holds |
|---|---|---|---|
| `refdropgold.tsv` | `_RefDropGold` | `RefDropGold` | the gold of a pile and its chance, by the monster's level |
| `refdropclasssel_*.tsv` (10) | `_RefDropClassSel_*` | `RefDropClassSel*` | for one kind of item the chance of each class, by the monster's level |
| `refdropitemassign.tsv` | `_RefDropItemAssign` | `RefDropItemAssign` | the items of the classes |
| `refdropoptlvlsel.tsv` | `_RefDropOptLvlSel` | `RefDropOptLvlSel` | how many plus an equipment drops with |
| `refmonster_assigneditemdrop.tsv` | `_RefMonster_AssignedItemDrop` | `RefMonsterAssignedItemDrop` | items that one monster drops |
| `refmonster_assigneditemrnddrop.tsv` | `_RefMonster_AssignedItemRndDrop` | `RefMonsterAssignedItemRndDrop` | groups of items that one monster drops from |
| `refdropitemgroup.tsv` | `_RefDropItemGroup` | `RefDropItemGroup` | the items of those groups |
| `refcustomizingreserveditemdropformonster.tsv` | `_RefCustomizingReservedItemDropForMonster` | `RefCustomizingReservedItemDropForMonster` | monsters whose loot is counted differently |

Each file holds every column of its table, tab-separated, in UTF-16 like the
`textdata` tables, with the column names in a first line that starts with `//`.
Only `refobjcommon.tsv` is cut to `ID` and `Link`: `characterdata` and
`itemdata` have the table's other columns.
A row of `refnest.tsv` whose hive is of world 1, which all share, is a row of
`npcpos.txt`, with the numbers that file lacks. The nests of the other worlds
are here alone.

All are optional. With the first three of the first table, each nest keeps as many monsters as
its row says, and a dead one is replaced after the row's delay
(`server/src/features/monster/life.rs`). How far its monsters stray, see and
follow, and whether they attack of themselves, is in the rows too
(`server/src/nest.rs`), and so is how many of them are champions and giants. A
server without them runs on `npcpos.txt`: it has one monster for each of its
rows, none is a champion, and none attacks of itself. Of each unique monster it
has one at a time, in any of its places, and the next comes after 3 to 6 hours,
as with the tables. Party monsters come up where a party killed, with these
tables or without.

There are copies of worlds only with the two tables of worlds
(`server/src/gameworld.rs`), and monsters in them only with the first three of
the first table as well.

With the tables of the triggers the next monsters of a copy come and its doors open when those
before them are dead (`server/src/features/monster/trigger.rs`). Without them most of its monsters
never come, and its doors stay shut.

With the drop tables, monsters drop items as the original's do
(`server/src/features/loot/roll.rs`), equipment with white values, blue values
and a plus drawn for each piece. Without them, there are only gold, whose
amounts are in the client's `levelgold.txt` too, and the elixirs and return
scrolls of unique monsters. The server does not read `refdropgold.tsv`: its
amounts are those of `levelgold.txt`, and its chances are in the code.

With `refaiskill.tsv`, a monster casts its attacks, its buffs and its calls for
helpers when their time has come (`server/src/features/monster/special.rs`).
Without it, it draws them like its other attacks. The server does not cast two
of the buffs yet: the aura of Nephthys, and the Sphinx's that throws damage back.

Haroeris and Seth change their shapes at a share of their HP, and have other
skills in each. With `refobjcharextraskill.tsv` Seth has those of his third
shape and the call for his chest; without it he does nothing in the third. With
`refgameworldnpc.tsv` their helpers and chests come up at their places; without
it they come up around the caller.

With the last two of the first table, a monster keeps its share off of each
state that a hit brings (`server/src/features/combat/ailment.rs`). Without them
it keeps nothing off, and on nearly every monster from level 40 up a state lasts
more than four times as long.

With `refclimate.tsv` the weather changes (`server/src/features/sky`). Without it
the sky is clear everywhere.

With `itemquotation.tsv` a trader pays for the goods of other towns by how far
they came and how much of them it has in stock
(`server/src/features/npc/market.rs`). Without it every good brings the
SellPrice of the itemdata, half of what it costs, so the trade between the towns
loses gold.

With the three tables of the war the guild that holds a fortress after it gets its
reward (`server/src/features/siege/reward.rs`), and whoever destroys a tower or
kills enough others in it gets one too (`server/src/features/siege/deeds.rs`).
Without them the war brings the fortress alone.

## What the tool reads

It opens the backup as a plain file. It needs no database server, starts no
other program and opens no connection, and a ratchet
(`shard_export_netz_prozess`) keeps it so. The backup has to be uncompressed,
as the vSRO ones are. `tools/shard_export/src/backup.rs` explains how the
tables are found.

A page that the database gave back keeps its old rows in the backup. The tool
goes by the database's own map of the pages in use and leaves such pages out.

A table that is missing, or whose rows do not match its columns, is an error;
nothing is guessed. The tool reads every file back before it reports it.

## How it was checked

On the backup of a vSRO 1.188 server (2026-12-24), each table against a second
source:

- `refnest.tsv`: 16,563 rows. All 12,367 rows of `npcpos.txt` have exactly one
  nest with the same model, region and position. The headings of 8 NPCs are
  those in the captures, to within 1 of 65,536.
- `refhive.tsv`: 985 rows. The kind of all 14,141 nests that name a known
  monster or NPC agrees with `characterdata`.
- `refgame_world.tsv`: 94 rows. `gameworlddata.txt` has the same 94 with the same
  name, kind, group and numbers of copies and characters.
- `refinstance_world_start_pos.tsv`: 55 rows, each for another world of which
  there are copies, and each in a region of `refregion.txt`.
- `refgameworldbindgameworldgroup.tsv`: 22 rows, one for each world of the
  Forgotten World, all in group 1. `groupworld_config_forclient.txt` knows
  that group alone, with the text and the picture of the Forgotten World.
- The tables of the triggers: 468 triggers in 130 categories of 29 worlds, each with one event, and
  with 470 conditions, 2,219 actions and 3,742 values of theirs in all, of 32 kinds. In the 22
  worlds of the Forgotten World each of the 320 triggers that wait for a hive names one of the
  same world, each nest that they wake is there and sleeps, each of their 18 texts is in
  `textuisystem.txt`, and each of their doors is in `eventzonedata.txt`. Played through by the
  rows, every trigger of each world goes off, and in the end no nest sleeps.
- `reftactics.tsv`: 1,533 rows. The 15 tactics that OpenVSRO (e404152d5) knows
  by number as those of summoning monsters all belong to monsters of rarity 3
  (unique) or 8 in `characterdata`. It knows 33, 63 and 113 by number too:
  Tiger Girl, Uruchi and Isyutaru, who go after a target however far it runs.
- `refaiskill.tsv`: 198 rows. `skilldata` has every skill, and `characterdata`
  gives 192 of them to the monster in question.
- `refobjcharextraskill.tsv`: 1 row, of Seth. It gives him 4 of the other 6.
- `refgameworldnpc.tsv`: 340 rows, 7 of them for the helpers and the chests of
  Haroeris and Seth, 294 for the monsters of the arenas and 39 for their
  flagpoles, which the server does not read yet.
- `refobjchar.tsv`: 14,405 rows, `refobjcommon.tsv`: 35,818. All but one of the
  13,685 models in `characterdata` have a row, each with the same HP and all
  but 19 with the same level.
- `refdropgold.tsv`: 140 rows. The least and the most gold of every level are
  those of `levelgold.txt`.
- `refdropitemassign.tsv`: 8,966 rows, 7,244 of them for monsters. `itemdata`
  has all of these items, and the table of each one's kind has its class.
- `refmonster_assigneditemdrop.tsv`: 991 rows, `refmonster_assigneditemrnddrop.tsv`:
  97, `refcustomizingreserveditemdropformonster.tsv`: 659. `characterdata` has
  every monster, `itemdata` every item.
- `refdropitemgroup.tsv`: 126 rows. The chances of each of the 11 groups add up
  to 1.
- `refdropoptlvlsel.tsv`: 13 rows, the ten `refdropclasssel_*.tsv`: 180 each.

What monsters resist, against the only three states in the captures, fires on a
level-20 champion whose row keeps off 40 percent: they burned 14.3, 25.5 and
25.6 s, which is as long as with 36 percent. With 40, the server makes them 13.5
and 24.0 s. Where the difference comes from is not known.

The drop tables together, against what monsters of a known kind drop in the
captures:

- All 394 piles of gold are within the range of the monster's level, those of
  unique monsters times 30.
- Of 1,812 items, 593 are return scrolls of unique monsters, which the server
  adds by itself. Every other item is assigned to its monster, or is of a class
  that the monster's level gives or, for equipment, of one below.
