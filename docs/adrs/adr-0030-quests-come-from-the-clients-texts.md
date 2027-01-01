# ADR 0030: Quests come from the client's texts, and our own lists say what the texts leave out

Date: 2027-01-01
Status: Accepted

This ADR writes down what the server does; it decides nothing new.

## Context

The original server has a script for each quest. The client has only the texts: the name, the
description, the lines of the journal and what the NPCs say. No table says which monster a quest
means or who gives it. But the texts do: the line of the journal says how many, and the description
names the monsters and the NPCs.

There are hundreds of quests. Written down by hand, each would say once more what its text says,
and some would say it wrong.

## Decision

1. **The server reads the quests from the texts of the player's files**
   ([`quests/read.rs`](../../server/src/quests/read.rs)).
2. **[`quests.tsv`](../../server/data/quests.tsv) lists the quests that are given.** It and the
   other lists `quest_*.tsv` say only what the texts have wrong or leave open. A `-` stands for
   what the texts say.
3. **A quest that leaves something open is an error,** like a line of a table that does not read.
4. **A quest is data, and one set of rules plays them all**
   ([`features/quest/`](../../server/src/features/quest/mod.rs)). Only a new kind of task needs
   code.

## Consequences

- What the player reads and what the server counts cannot differ, for both come from one text.
- Another quest of a known kind is one line.
- Some sentences are found by their words in the English texts. With files in another language,
  such a quest needs its words in the reader or a line in a list.
- A quest that does something of its own in the original waits until its kind is there. Until then
  it is not in the list, and no NPC offers it.

## Alternatives

- **A script for each quest.** It can do everything. But it is hundreds of programs to write and to
  check, and a player's text in another version would not change them.
- **One table of ours with everything.** It is easier to read for the server. But each number would
  be there twice, and the two could differ: the journal says 30, and the table wants 40.
