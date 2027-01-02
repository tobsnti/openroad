# Server: what is inside

How the program `openroad-server` is built: its threads, the world that one of them owns, what a
step does, how a feature hangs in, and what is stored. [Runtime](03-runtime.md) shows the same
server from outside, packet by packet. How to write a feature says
[`server-features.md`](../server-features.md).

## The threads

```mermaid
flowchart LR
    clients["clients"]
    admin["admin commands"]
    subgraph server ["openroad-server"]
        network["threads of the network<br/>a task for each connection"]
        world["thread world<br/>owns World"]
        store["thread store<br/>owns the Store"]
    end
    db[("PostgreSQL<br/>or memory")]
    clients <--> network
    network -- "Command" --> world
    world -- "bytes to send" --> network
    world -- "Order" --> store
    store -- "answers" --> world
    admin -- "Command" --> world
    store <--> db
```

`start` in `server/src/runtime.rs` opens the two ports, gateway and agent, and starts the threads.

- **Network.** A connection is a task on a few threads. It takes the bytes apart into frames
  (`server/src/transport.rs`) and knows nothing of the game. tokio is only here
  ([ADR 0020](../adrs/adr-0020-connections-without-threads.md)).
- **World.** One thread owns `World` (`server/src/world.rs`) and everything in it, so nothing there
  needs a lock. Who wants something of it sends a `Command`: a new connection, a frame, the end of
  a connection, or a function to run.
- **Store.** One thread does the orders of the world, one after the other
  (`server/src/persist/mod.rs`). The world does not wait for it.
- **Output.** One thread writes what the others report to standard error
  (`server/src/output.rs`). They do not wait for it: it stands still while somebody marks text in
  a Windows console.
- **Watchdog.** One thread looks every second whether the world still takes its steps
  (`server/src/watchdog.rs`).

A connection to the gateway never gets into the world. Its requests are answered where they arrive
(`server/src/gateway.rs`). Only a login asks the store for the account and the world for a ticket.

What waits between two threads is bounded, so that nobody can fill the memory. How many
connections there may be is in [`capacity.md`](../capacity.md).

| What waits | The bound | At the bound |
|---|---|---|
| Frames of a client, for the world | `INBOUND` in `server/src/runtime.rs` | its connection ends |
| Frames for a client | `CAPACITY` in `server/src/outbox.rs` | its connection is cut off |
| Orders for the store | `QUEUE` in `server/src/persist/mod.rs` | the world waits, for `PATIENCE` at most, then the process ends |

A client that sends more than any player is cut off too, before its frames are decoded
(`server/src/budget.rs`).

## The loop of the world

```mermaid
flowchart TB
    wait["wait for a Command until the step is due"]
    apply["act on the commands that are there"]
    step["World::step, if it is due"]
    frames["give the connections their frames"]
    orders["give the store its orders"]
    events["let go of what has ended, report"]
    wait --> apply --> step --> frames --> orders --> events --> wait
```

This is `simulate` in `server/src/runtime.rs`. A step is due every 1/30 s (`STEP` in
`server/src/tick.rs`), however many frames wait. When the world is late, the connections still get
a short time between two steps (`LATE_SHARE`). It makes up for the steps of one second at most
(`MADE_UP`): after a longer stop it goes on from where it stood.

The frames leave before the store has written. So a crash can lose the last moments, but never one
half of an action ([ADR 0018](../adrs/adr-0018-persistence.md) says why).

## A step

`World::step` does this, in this order:

1. The characters walk on, then the monsters. Who comes into sight is shown, and who leaves it is
   taken back.
2. `Stage::Movement`: walks that lead on, and companions.
3. `Stage::Combat`: swings and casts land, buffs run out.
4. `Stage::World`: loot falls and goes, bodies go, monsters come back.
5. `Stage::Timers`: what a character waits for, such as a scroll, its recovery or its logout.
6. `Stage::Ai`: the monsters decide, every `AI_STEPS`.
7. Who connected and did not log in in time is closed, then `Stage::Deadlines`.
8. What the step changed goes to the store.

The order is a contract: a stage sees what the ones before it did (`Stage` in
`server/src/tick.rs`). Time is counted in steps. **Nothing in a step or in a handler may wait**,
not for a file, the store or the network, because everybody would wait with it
([ADR 0015](../adrs/adr-0015-server-runtime.md)). `BENCH_STEP_TIMES=<seconds>` has the server
write how long its steps take (`server/src/busy.rs`).

## A request

`World::receive` gives the frame to the `Registrar`, which checks it before the handler is called:

| What is checked, in this order | If it fails |
|---|---|
| Somebody handles the opcode | `NotHandled`, or `UnknownOpcode` if `packets` does not have it |
| The body is exactly one packet of its type | `DecodeError` |
| The session is in a phase of the handler | `NotHandled` |
| The state of the character allows it (`server/src/filter.rs`) | `Forbidden` |
| No feature keeps the character from it (`bars_request`) | `Barred` |

The names on the right are those of `Reason` (`server/src/world.rs`). What the client hears
then is in [`server-features.md`](../server-features.md#what-happens-before-the-handler-is-called).

## What a login has to pass

[Runtime](03-runtime.md#from-the-login-into-the-world) shows the packets of a login. Inside, it
passes these checks:

```mermaid
flowchart TB
    subgraph gateway ["Gateway, 0x6102: name and password"]
        budget1{{"within its budget?"}} -- yes --> password{{"password right?"}}
        password -- yes --> admit{{"barred, or in the world already?"}}
    end
    subgraph agent ["Agent, 0x6103: name and ticket"]
        budget2{{"within its budget?"}} -- yes --> good{{"ticket good?"}}
        good -- yes --> again{{"barred since, or in the world by now?"}}
    end
    admit -- no --> ticket(["a ticket: for this name, once, for 30 s"]) --> agent
    again -- no --> lobby["the store reads the account, then the lobby"]
    budget1 & budget2 -- no --> cut["cut off"]
    password & good -- no --> refused["refused"]
    admit & again -- yes --> refused
```

- **The budget** holds for every frame after the handshake (`server/src/budget.rs`).
- **The ticket** is gone with its first use, also if that fails (`server/src/ticket.rs`).
- **The world is asked twice** who is barred and who is there already: by `World::admit` and in
  `server/src/features/login/ticket.rs`. In the 30 s between them the operator can bar the
  account, or another client can come first.

Why these limits and no others is in
[ADR 0035](../adrs/adr-0035-the-server-guards-itself.md), with the other things that could hold up
the world.

## How a feature hangs in

```mermaid
flowchart LR
    feature["a feature"]
    registrar["Registrar"]
    world["World"]
    feature -- "registers functions, at the start" --> registrar
    world -- "a request, a step, an event" --> registrar
    registrar -- "calls them" --> feature
    feature -- "reads and changes" --> world
```

The world names no feature. Each one registers functions in its `register`, and the list of them
all is `server/src/features/mod.rs`.

| A feature registers | With | An example |
|---|---|---|
| a request that it acts on | `handle`, `handle_sub`, `handle_silent`, `handle_locked` | `server/src/features/npc/talk.rs` |
| what it keeps | `state`; `persist`, if it outlives the process | `server/src/features/guild/roster.rs` |
| what happens with time | `timer`, with its stage | `server/src/features/login/logout.rs` |
| what it does when something happens | `on_enter`, `on_leave`, `on_kill`, `on_death` and others | `server/src/features/party/roster.rs` |
| what the world asks it | `hunters`, `foes`, `gainers` and others | `server/src/features/party/mod.rs` |
| what it forbids | `dimension`, `bars_attack`, `bars_logout` and others | `server/src/features/capes/mod.rs` |

The methods are in `server/src/registrar/mod.rs`, each with what it is for. Why it is built like
this says [ADR 0016](../adrs/adr-0016-feature-modules.md).

## Places and sight

- A `Position` (`server/src/store.rs`) is a region, a point in it, a direction and a layer. Two
  layers never meet, even at the same point. A copy of a dungeon is a layer
  ([ADR 0019](../adrs/adr-0019-world-layers.md)).
- How far it is says `distance` in `server/src/walk.rs`. What is in the way says
  `server/src/ground.rs`, by the rules of `sro_nav`.
- The world is cut into squares. A character sees its own and the eight around it
  (`server/src/sight.rs`, [ADR 0029](../adrs/adr-0029-sight-is-nine-squares.md)). The world knows which client was shown what (`server/src/shown.rs`), and
  what happens to something goes to these clients only (`World::observers`).

## What is stored

```mermaid
flowchart LR
    action["an action ends"]
    compare["compare what it touched<br/>with what the store has"]
    change["the rows that differ"]
    order["Order::Write"]
    tx["one transaction"]
    action --> compare --> change --> order --> tx
```

- An action is a handler, a step, or the end of a session. `World::settle` ends it. A feature does
  nothing for it ([`server-features.md`](../server-features.md#what-is-stored-and-when)).
- A `Store` (`server/src/store.rs`) knows tables and rows, and nothing of the game. There are two:
  `MemoryStore`, and `PgStore` (`server/src/pg_store.rs`) when `DATABASE_URL` is set
  ([`server-database.md`](../server-database.md)).
- The columns of the core's tables are in `server/src/persist/tables.rs`, and its migrations in
  `server/migrations/`. A feature that stores something has both in its own folder.
- Characters are read at the login, and what the features keep when the server starts.

## Start and end

`run` in `server/src/main.rs` starts the server:

1. It reads the game's tables (`RefData::load` in `server/src/refdata.rs`) and, if `SRO_PK2_PATH`
   says where it is, the ground from `Data.pk2`.
2. It opens the store, which applies the migrations.
3. It makes the world: the features register, what they keep is read, the NPCs and gate buildings
   are placed, and `on_start` runs.
4. It opens the ports and starts the threads.

Every setting comes from the environment; the head of `server/src/main.rs` lists them. One that the
server cannot use ends it with a message that names it.

| What goes wrong | What ends |
|---|---|
| Bytes that do not check, a client that sends too much or does not read, a panic in its task | this connection |
| A panic in the thread of the world or of the store | the process ([ADR 0024](../adrs/adr-0024-no-request-ends-the-server.md)) |
| The world takes no step for 60 s | the process; after 10 s the watchdog says what the world is doing |
| The store fails | the process, with the exit code `STORE_FAILED` |

## Where to find what in `server/src/`

| Subject | Files |
|---|---|
| The world and its order | `world.rs`, `tick.rs`, `players.rs`, `registrar/`, `filter.rs` |
| Connections | `runtime.rs`, `transport.rs`, `budget.rs`, `outbox.rs`, `gateway.rs`, `wirelog.rs` |
| Places and sight | `walk.rs`, `ground.rs`, `layer.rs`, `gameworld.rs`, `sight.rs`, `shown.rs` |
| What stands in the world | `placed.rs`, `nest.rs`, `monster.rs`, `companion.rs`, `mount.rs`, `skill_object.rs` |
| The values of a character | `values.rs`, `boosts.rs`, `blue.rs`, `sets.rs`, `durability.rs`, `casting.rs`, `waits.rs` |
| The game's data | `refdata.rs`, `quests.rs`, `drops.rs`, `arena.rs`; tables of our own in `server/data/` |
| What is stored | `persist/`, `store.rs`, `pg_store.rs` |
| Everything that a player can name | `features/` |

To try something, no socket and no thread is needed. A test makes a `World`, calls `receive` and
`step`, and looks at `take_frames` (`server/tests/in_process.rs`).
