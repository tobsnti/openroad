# Runtime: what happens when

What goes on between client and server, on four paths from the click to what the player sees:
[the login](#from-the-login-into-the-world), [a blow](#a-blow), [a purchase](#a-purchase) and
[a teleport](#a-teleport). Most other features work like the purchase: a request, a check, a
change, an answer.

## The road of a packet

```mermaid
sequenceDiagram
    participant S as Systems of the client
    participant N as Its network systems
    participant T as Task of the connection
    participant W as Thread of the world
    Note over S: a click or a key
    S->>N: NetOut::send, in Update
    N->>T: a frame, in PostUpdate
    T->>W: one frame after the other
    Note over W: the handler of a feature
    W->>T: World::send, over the queue of the session
    T->>N: frames
    N->>S: a message of its own type, in PreUpdate
    Note over S: what the player sees and hears
```

- **The client works once per frame.** `receive_packets` takes what the socket holds, and every
  packet goes on as a message of its own type
  ([ADR 0041](../adrs/adr-0041-packets-become-messages.md)). What the systems send waits until
  `send_packets` writes it. Both are in `client/src/plugins/net/plugin.rs`.
- **One thread of the server owns the world.** It takes the frames of all connections one after
  the other, so a handler never runs beside another one and needs no lock
  ([ADR 0015](../adrs/adr-0015-server-runtime.md)).
- **An answer does not wait for the next step.** It leaves when the frames that were waiting are
  done (`simulate` in `server/src/runtime.rs`). What takes time, such as walking or a swing, moves
  on in the step, 30 times a second (`World::step` in `server/src/world.rs`).
- **What one action changed is one transaction.** When the handler ends, the world compares the
  characters with what the store has of them, and hands over the difference. It does not wait for
  the store ([ADR 0018](../adrs/adr-0018-persistence.md)).

A session is always in one `Phase` (`server/src/world.rs`): `Title`, `Loading`, `Lobby`,
`Joining`, `Game`, `Teleporting` or `Closed`. Each handler says in which of them it may be asked
(`server/src/registrar/phases.rs`). The diagrams below show where the phase changes.

## From the login into the world

For the client, gateway and agent are two servers. Ours has both in one process.

```mermaid
sequenceDiagram
    participant C as Client
    participant G as Gateway
    participant W as Agent and world
    C->>G: connect, handshake, 0x2001
    C->>G: 0x6106 where are the farms
    G-->>C: 0xA106
    C->>G: 0x6101 which servers are there
    G-->>C: 0xA101
    Note over C: the player types and presses Connect
    C->>G: 0x6102 name, password, server
    G->>W: let this account in
    W-->>G: a ticket
    G-->>C: 0xA102 address of the agent, ticket
    C->>W: connect, handshake, 0x2001
    C->>W: 0x6103 ticket and name
    Note over W: Loading, the store reads the account
    W-->>C: 0xA103 welcome
    Note over W: Lobby
```

- The handshake agrees on the key of the connection. Both sides use `sro_net/src/handshake.rs`.
  How a frame is built says [`net-framing.md`](../net-framing.md).
- The password is checked on a thread for logins, so that its hash does not hold up the world
  (`server/src/gateway.rs`, `LOGINS` in `server/src/runtime.rs`).
- A ticket is good for 30 s, for one login under the name it was given for (`server/src/ticket.rs`).
  An account is in the world once (`server/src/features/login/ticket.rs`).
- On the client all of this is in `client/src/scenes/intro_v2/net.rs`.

Then the player picks a character:

```mermaid
sequenceDiagram
    participant C as Client
    participant W as World
    C->>W: 0x7007 which characters do I have
    W-->>C: 0xB007
    C->>W: 0x7001 name of the character
    W-->>C: 0xB001
    Note over W: Joining
    W-->>C: 0x34A5, 0x3013, 0x34A6 the record of the character
    W-->>C: 0x3020 its unique id, the time of day
    C->>W: 0x3012 ready
    Note over W: Game
    W-->>C: its values, then who stands around it
```

- The record has everything the client has to know about its own character: values, items,
  skills, quests. `record` in `server/src/features/travel/loading.rs` builds it, and
  `client/src/scenes/game_scene.rs` reads it.
- Before 0x3012 the server sends this client nothing else.
- The client answers 0x3012 as soon as the record is complete. Its loading screen stays until the
  ground and the character are there (`dismiss_loading_overlay_when_ready`).

## A blow

```mermaid
sequenceDiagram
    participant P as Player
    participant C as Client
    participant W as World
    P->>C: click on a monster
    C->>W: 0x7045 select
    W-->>C: 0xB045 what it is
    P->>C: click on it again
    C->>W: 0x7074 attack
    W-->>C: 0xB074 taken
    loop until it dies or the player walks away
        W-->>C: 0xB021 the way into reach
        W-->>C: 0xB070 the swing with its hits
        Note over C: the number rises when the swing hits
        W-->>C: 0x3057 HP that are left
    end
    W-->>C: 0x30BF dead
```

- **The client asks once, the server repeats.** `step` in `server/src/features/combat/attack.rs`
  starts the next swing when the last one is over. A click on the ground ends the attack.
- **The server rolls the damage when the swing starts** (`server/src/features/combat/damage.rs`)
  and sends it along. The client holds the number back until the animation reaches the hit
  (`play_skill_swings` in `client/src/plugins/player/mod.rs`) and then draws it
  (`client/src/plugins/hud/hitcount.rs`).
- **The client runs ahead in one point.** If the target is in reach, it shows the first swing
  without waiting for the answer. It never shows a number of its own.
- A skill takes the same road. If it has a casting time, 0xB070 only starts it and 0xB071 brings
  the hits.
- At most one request waits on each side, always the last one
  (`client/src/plugins/combat/action_slot.rs`).
- 0xB070 goes to everybody who sees both of them. 0x3057 goes to whoever has the monster
  selected.
- The fight does not know what a death means to others. Experience, loot and quests ask to be told
  with `on_kill` ([ADR 0016](../adrs/adr-0016-feature-modules.md)).

## A purchase

```mermaid
sequenceDiagram
    participant C as Client
    participant W as World
    participant S as Store
    Note over C: walks to the merchant
    C->>W: 0x704B, 0x7045, 0x7046 close, select, talk
    W-->>C: 0xB04B, 0xB045, 0xB046
    Note over C: shows the goods from the game's files
    C->>W: 0x7034 tab, slot, how many
    Note over W: near enough, room in the bag, enough gold
    W-->>C: 0x304E gold that is left
    W-->>C: 0xB034 where the goods lie in the bag
    W->>S: gold and goods in one transaction
```

- **No names and no prices on the wire.** Both sides read the shops from the game's files, so tab
  and slot say enough.
- What all operations on the bag have in common is in
  `server/src/features/inventory/operation.rs`: stop the walk, refuse the dead and the busy, answer
  once. The purchase itself is `buy` in `server/src/features/npc/shop.rs`.
- The client puts the goods into the bag when 0xB034 says where they lie. Until then it remembers
  what it asked for (`PendingStoreOp` in `client/src/plugins/hud/store/model.rs`).
- A refusal is 0xB034 with a code. Gold and bag are as before, because `buy` checks everything
  before it changes anything.

## A teleport

```mermaid
sequenceDiagram
    participant C as Client
    participant W as World
    participant O as Who sees it
    C->>W: 0x705A the teleporter and the destination
    W-->>C: 0xB05A taken, 0x304E the fee, 0xB05A done
    W-->>O: 0x3016 it is gone
    W-->>C: everybody around it is gone
    W-->>C: 0x34B5 the new region
    Note over W: Teleporting
    Note over C: forgets the old place
    C->>W: 0x34B6 done
    Note over W: Joining, with a new unique id
    W-->>C: the record, as after 0x7001
    C->>W: 0x3012 ready
    Note over W: Game
```

- Whatever loads a character at another place goes through `start_teleport`
  (`server/src/features/travel/api.rs`): a teleporter, a scroll, a death, a quest, an arena.
- **A unique id lasts for one stay.** Each teleport gives a new one. State that has to outlive it
  goes by the character's id in the store.

## Watching it

- The client writes each packet to `packet_dump/`, one file for each opcode, and what it sends to
  `packet_dump/c2s/` (`client/src/plugins/net/packet_dump.rs`). It warns in the log about a packet
  that it cannot read or that nothing reads.
- With `OPENROAD_WIRE_LOG=<dir>` the server writes each session to a file, both directions in
  their order (`server/src/wirelog.rs`).
- A request the server does not act on is an `Event::Rejected` with a `Reason`
  (`server/src/world.rs`), and a line in the file that `BENCH_EVENTS` names. Often the client
  hears nothing of it, so look there first.
- `make netcheck` goes the way from the login into the world without a window
  (`client/src/netcheck.rs`).

## Where to change what

| To change | Look at |
|---|---|
| What a click in the world does | `client/src/plugins/cursor/interactions/` |
| What a request does | its feature in `server/src/features/`; [`server-features.md`](../server-features.md) |
| The layout of a packet | its type in `packets/src/`; the table in `packets/src/lib.rs` |
| What the record of a character holds | `packets/src/agent/character_data.rs`, `server/src/features/travel/loading.rs` |
