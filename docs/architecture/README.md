# Architecture

How OpenRoad is built, why it is built that way, and where to change something. Start here if
you see the repository for the first time.

## The way in

A word you do not know is in the [glossary](08-glossary.md), the German ones in the code too.

1. [Context](01-context.md): what the project is, what stands around it, what it needs from the
   player and what it does not do.

2. [Building blocks](02-building-blocks.md): the crates, what each is for, and which may use
   which.

3. [Runtime](03-runtime.md): what happens between client and server at a login, a blow, a
   purchase and a teleport.

4. Then the side you want to work on:
   - the server: [Server](04-server.md) shows what is inside,
     [`server-features.md`](../server-features.md) how a feature is built, and
     [`server-database.md`](../server-database.md) how to run it on a database;
   - the client: [Client](05-client.md) shows how it is built,
     [Windows](05b-client-windows.md) the way of a click and of a setting, and
     [Rendering](05c-client-rendering.md) the way of a frame;
     [`client-features.md`](../client-features.md) has the steps to a new feature, and
     [`ui-windows.md`](../ui-windows.md) the window service in detail;
   - the wire: [`net-framing.md`](../net-framing.md) and the list of all
     [opcodes](../protocol/opcodes.md);
   - the game's files: [Data](06-data.md) shows what is in which file and who reads it,
     [`formats/`](../formats/README.md) what the bytes mean.

5. Before the first change: [The way of a change](09-process.md) goes from the idea to `main`,
   and [Quality](07-quality.md) says which check shows what. The rules themselves are in
   [`CONTRIBUTING.md`](../../CONTRIBUTING.md) and, in short, in [`AGENTS.md`](../../AGENTS.md).

## The decisions behind it

Each decision with more than one good answer has a record in [`adrs/`](../adrs/): what the
question was, what was decided, what it costs and what was turned down. These carry the most:

| Record | In one sentence |
|---|---|
| [0009](../adrs/adr-0009-clone-not-replica.md) | A clone, not a replica: the wire, the files and the rules of the game are fixed, everything inside is ours to do better |
| [0013](../adrs/adr-0013-server-crate.md) | The server lives in this workspace and shares the client's packets |
| [0014](../adrs/adr-0014-one-window-renderer.md) | A window is a description over the game's layout data, not code |
| [0015](../adrs/adr-0015-server-runtime.md) | One thread owns the world and changes it |
| [0016](../adrs/adr-0016-feature-modules.md) | A feature is a folder that hangs itself in, and uses others only through their `api` |
| [0017](../adrs/adr-0017-wire-identity.md) | One table says everything about a packet, and its direction is a type |
| [0018](../adrs/adr-0018-persistence.md) | One transaction for each action, and the server stops rather than go on without it |
| [0022](../adrs/adr-0022-the-server-reads-the-players-files.md) | The server takes the numbers of the game from the player's files, with the client's types |
| [0025](../adrs/adr-0025-crates-have-levels.md) | A crate uses only its own level and those below, and the shared ones do without Bevy |

## How these pages are kept

- A statement names the file it is true in. Who changes that place changes the page in the same
  pull request. Where a page and the code disagree, the code is right.
- A page has about 200 lines at most and gives the picture. The details belong to the page about
  the subject, the reasons to a decision record.
- Diagrams are [Mermaid](https://mermaid.js.org) text, so that a change of theirs shows in a diff.
