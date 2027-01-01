# Glossary: the words in the code

Some words come from the game, some from its files, and some are ours. Each has one or two sentences
here and the place where it is at home. How the things work together is in the other pages of
[this folder](README.md).

## The game

| Word | What it is | At home in |
|---|---|---|
| Academy | a group in which strong characters help new ones; the game also calls it training camp | `server/src/features/academy/` |
| Alchemy | makes equipment stronger with elixirs and stones, and can fail | `server/src/features/alchemy/` |
| Arena | two teams meet in a copy of a world of their own | `server/src/features/arena/` |
| Berserk | kills give points; with enough of them, a character is much stronger for a minute. *Hwan* in old names | `server/src/features/berserk/` |
| Cape | who wears one is an enemy of everybody with another: free battle | `server/src/features/capes/` |
| Champion, giant, party monster | a stronger form of a normal monster. The server makes champions out of normal ones | `server/src/monster.rs` |
| Consignment | goods that a character leaves with a merchant; others buy them, and it fetches the gold | `server/src/features/consignment/` |
| COS | what a character calls to its side: a horse, a pet, a transport | `server/src/features/cos/` |
| Fortress, siege | a guild can hold a fortress, and others can take it in a war | `server/src/features/siege/` |
| Item mall, silk | a shop, and the money it takes. Silk is a number that an account has, and whoever runs the server grants it | `server/src/features/mall/` |
| Job | trader, thief or hunter: a second life with its own suit, name and level | `server/src/features/jobs/` |
| Mastery | a school of skills, with a level of its own | `server/src/features/progress/` |
| SP, EXP | skill points and experience; kills give both | `server/src/features/progress/` |
| Stall | a shop that a character opens where it stands | `server/src/features/stall/` |
| Unique | a monster with a name, one of its kind, and everybody hears when it comes | `server/src/nest.rs` |

## The world and its places

| Word | What it is | At home in |
|---|---|---|
| Region | a square piece of the ground with a number that says where it is. A number with the highest bit set is a dungeon | `packets/src/region.rs` |
| Dungeon | rooms with coordinates of their own, from a `.dof` file | `sro_nav/`, [`formats/`](../formats/README.md) |
| Navmesh | where one can walk, and where a wall is | `sro_nav/` |
| Nest, hive | a nest is a place where monsters come up; a hive is nests that count together | [`shard-export.md`](../shard-export.md) |
| Sight | the square one is in and the eight around it. The server tells a client only of what is in them | `server/src/sight.rs` |
| World id | a copy of a place, for example for one party or one game of the arena. World 1 is shared by all | `server/src/gameworld.rs` |

## The wire

| Word | What it is | At home in |
|---|---|---|
| Agent | the part of the server that has the characters and the world | [runtime](03-runtime.md) |
| Body | a packet without its opcode and its length | [`net-framing.md`](../net-framing.md) |
| C2s, S2c | client to server, server to client. In the code they are types, so a packet cannot go the wrong way | `packets/src/identity.rs` |
| Frame | a packet as it goes over the line, with its length and its security bytes | [`net-framing.md`](../net-framing.md) |
| Gateway | the part that a client asks first: for the version, the news, the list of servers and the login | `server/src/gateway.rs` |
| Massive packet | one that is too long for a frame and comes in several (0x600D) | [`net-framing.md`](../net-framing.md) |
| Opcode | the number that says what a packet is, such as `0x7021` | [`opcodes.md`](../protocol/opcodes.md) |
| Ref id | the number of a row in the game's tables: what kind of thing it is | [data](06-data.md) |
| Shard | one server in the list that the gateway shows | `server/src/gateway.rs` |
| Spawn record | the part of a packet that describes a thing which comes into sight | `sro_textdata/src/spawn.rs` |
| Token | a number for one use, which the gateway gives and the agent takes: this client has logged in | [runtime](03-runtime.md) |
| Unique id, uid | the number of one thing in the world. A teleport gives a character a new one | [runtime](03-runtime.md) |

Ref id and unique id are easy to mix up. All wolves of a kind have the same ref id, and each wolf
has its own unique id.

## The server

| Word | What it is | At home in |
|---|---|---|
| `api` | the only file of a feature that other features may use | [ADR 0016](../adrs/adr-0016-feature-modules.md) |
| Dimension | one thing that the state of a character can forbid something by: it is dead, it sits, it trades | `server/src/filter.rs` |
| Feature | a folder in `server/src/features/` that hangs itself in with `register` | [`server-features.md`](../server-features.md) |
| Fixture | the file with the accounts and characters that a server starts with | `server/src/main.rs` |
| Handler | the function of a feature that gets a packet and gives back the answer | `server/src/registrar/mod.rs` |
| Order | what the world asks the store to write or to read | `server/src/persist/mod.rs` |
| Phase | how far a session has come: title, lobby, game and so on. A packet counts only in its phase | `server/src/world.rs` |
| Registrar | the list in which each feature writes its packets, its timers and its state | `server/src/registrar/mod.rs` |
| Session | one connection to the agent, and who it is | `server/src/world.rs` |
| Step | a thirtieth of a second. The world changes only in steps, and time is counted in them | `server/src/tick.rs` |
| Store | where characters are kept: in memory, or in PostgreSQL | `server/src/store.rs` |
| World | all that is there while the server runs. One thread owns it | `server/src/world.rs` |

## The client

| Word | What it is | At home in |
|---|---|---|
| Action | what a key does. A system asks for the action and not for the key | [ADR 0043](../adrs/adr-0043-keys-are-actions.md) |
| `bind` | the function that says what a window shows, from the state of its feature | [`ui-windows.md`](../ui-windows.md) |
| HUD | everything that lies over the world: windows, bars, chat | `client/src/plugins/hud/` |
| Layout | the places, pictures and keys of the texts of a window, from the files of the game | [`formats/resinfo.md`](../formats/resinfo.md) |
| Scene | what the client is in now: the login, the world, or a place to try something | [ADR 0040](../adrs/adr-0040-scenes-are-states.md) |
| Style | `modern` or `original`: one key for all places where we look different on purpose | [ADR 0046](../adrs/adr-0046-style-keys-for-deviations.md) |
| `Tables` | all tables of the game, read once | `client/src/plugins/textdata.rs` |

The short names of the files (`.bsr`, `.bms`, `.ddj` and so on) are in
[data](06-data.md#from-a-number-to-what-one-sees) and in [`formats/`](../formats/README.md).

## The work

| Word | What it is | At home in |
|---|---|---|
| Capture | packets that were recorded between a client and a server | `client/src/plugins/net/packet_dump.rs` |
| Code name | the name of a row in the tables, such as `ITEM_ETC_GOLD_01`. It does not change with the language | [data](06-data.md) |
| Data run | a test that reads the files of the game | [quality](07-quality.md) |
| Data stamp | says which files a test ran with | [data](06-data.md#which-data-was-it) |
| Gate | the checks that must be green | [quality](07-quality.md) |
| Ratchet | a count that only goes down | [quality](07-quality.md#a-count-that-only-goes-down) |
| vSRO | the version of the game whose client and server are our measure | [ADR 0009](../adrs/adr-0009-clone-not-replica.md) |

## German words in the code

Some names in the code are German.

| Word | English | Where |
|---|---|---|
| `Zustand` | state | the type that a window shows, in `WindowSpec` |
| `grenze`, `ziel`, `herkunft`, `pflanze` | limit, goal, origin, planted example | `scripts/ratchets.toml` |
| `ebene`, `bevy_frei`, `erlaubt` | level, free of Bevy, allowed | `xtask/layers.toml` |
| `Herkunft:` | origin | the first line of a file that is ported from another project |
| `fehler`, `antwort` | fault, answer | `server/data/original_fehler.toml`, `server/data/msgfilter_antwort.tsv` |
| `konto`, `passwort`, `verhalten`, `szenen` | account, password, behaviour, scenes | `tools/swarm/` |
| `spielbar` | playable | what the log says on the way into the world, `client/src/netcheck.rs` |
| `Tor`, `Datenstempel`, `Beruehrung`, `Umzug` | gate, data stamp, files touched, move | the template of a pull request |
