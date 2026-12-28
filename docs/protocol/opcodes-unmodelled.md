# Opcodes the originals dispatch and this repo does not model

The originals were asked directly rather than through a list of ours: the client's message
dispatcher holds three `hash_map<u16, method>` tables (**320** opcodes), and the vSRO
GameServer holds two flat arrays of 2048 entries indexed by `opcode & 0x7FF` (**172**
opcodes, the union of its character and player tables).

Cross-checked both ways:

- The client's 320 match `docs/re/net/original-client-message-map.md` entry for entry — two
  independent routes to the same table, so neither is a transcription accident.
- Two opcodes an earlier string-scan reported as server-only, `0x30B1` and `0xB063`, are
  **artefacts**: the constants never appear in those bodies, the operands are
  function-internal jump targets. The real neighbours are `0x70B1` and `0x7063`.

**135 opcodes below appear in neither** `docs/protocol/opcodes.md` nor its prose. That is the
unexplored surface, not a defect list: an opcode the original dispatches may still be dead in
practice.

### One property worth knowing before reading the list

The server indexes its tables with `opcode & 0x7FF` — **only bit 11 is examined**. So
`0x3010`, `0x7010` and `0xB010` reach the *same* handler there. Direction, in the server's
routing, is not encoded the way our three-space reading of the numbers suggests.

### Where to start

4 of the 135 already have captured frames in `packet_dump/`, so they are measurable today
without a server session. The counts here are what a single tree held when the table was
written; a sweep over every dump tree can be much larger — `0x70EA` stood at 2 and turned out
to have 118:

| opcode | dispatched by | captured frames |
|---|---|---|
| `0x74D3` | server | 2 |
| `0x705D` | server | 1 |
| `0xB05D` | client | 1 |
| `0xB0FF` | client | 1 |

### The remaining 131, grouped by high byte

- **0x0Fxx** (2): `0x0FFC`, `0x0FFD`
- **0x20xx** (1): `0x2000`
- **0x30xx** (14): `0x3028`, `0x3055`, `0x3076`, `0x3078`, `0x30A6`, `0x30C1`, `0x30C2`, `0x30C3`, `0x30CD`, `0x30CE`, `0x30CF`, `0x30DA`, `0x30DC`, `0x30EB`
- **0x31xx** (12): `0x3103`, `0x3120`, `0x3122`, `0x3154`, `0x3156`, `0x3159`, `0x315A`, `0x315B`, `0x315C`, `0x315D`, `0x315E`, `0x3161`
- **0x32xx** (13): `0x3204`, `0x3207`, `0x3209`, `0x320A`, `0x320B`, `0x320C`, `0x3256`, `0x3257`, `0x325C`, `0x325D`, `0x325E`, `0x325F`, `0x3261`
- **0x33xx** (1): `0x330F`
- **0x34xx** (8): `0x3405`, `0x34A7`, `0x34AA`, `0x34B1`, `0x34BA`, `0x34BF`, `0x34E1`, `0x34F2`
- **0x35xx** (4): `0x351E`, `0x3530`, `0x3531`, `0x3532`
- **0x39xx** (1): `0x3908`
- **0x3Cxx** (4): `0x3C82`, `0x3C86`, `0x3C87`, `0x3CA2`
- **0x70xx** (17): `0x700D`, `0x700F`, `0x7022`, `0x702A`, `0x702F`, `0x7030`, `0x7031`, `0x703F`, `0x705E`, `0x706F`, `0x7070`, `0x70B6`, `0x70C4`, `0x70D8`, `0x70D9`, `0x70DB`, `0x70ED`
- **0x71xx** (7): `0x7118`, `0x7119`, `0x711A`, `0x7121`, `0x715F`, `0x7160`, `0x716A`
- **0x72xx** (2): `0x7256`, `0x7259`
- **0x73xx** (1): `0x7303`
- **0x74xx** (7): `0x7402`, `0x747F`, `0x7483`, `0x74A9`, `0x74B2`, `0x74DF`, `0x74E0`
- **0x75xx** (5): `0x7518`, `0x7519`, `0x751A`, `0x751C`, `0x751D`
- **0xB0xx** (10): `0xB030`, `0xB031`, `0xB03F`, `0xB04F`, `0xB05E`, `0xB0C0`, `0xB0D8`, `0xB0D9`, `0xB0DB`, `0xB0ED`
- **0xB1xx** (9): `0xB113`, `0xB118`, `0xB119`, `0xB11A`, `0xB121`, `0xB155`, `0xB15F`, `0xB160`, `0xB16A`
- **0xB2xx** (3): `0xB256`, `0xB259`, `0xB25A`
- **0xB4xx** (5): `0xB402`, `0xB462`, `0xB483`, `0xB4DF`, `0xB4E0`
- **0xB5xx** (5): `0xB507`, `0xB519`, `0xB51A`, `0xB51C`, `0xB51D`

### Those that need no work

Nothing would come of these, by the originals' own code [F OpenVSRO, e404152d5]. The client
registers a handler for the first ones:

| opcode | what its handler does |
|---|---|
| `0x0FFC` | says that the connection timed out; the message comes from the client's own network code, never over the wire |
| `0x0FFD`, `0x3076`, `0x30A6` | nothing, it is empty |
| `0x2000` | writes a list of the requests sent into the debug log and stops; a developer's tool |
| `0x30CF` | reads a unique id and a byte and drops them; the server sends it when the job state changes |
| `0xB0C0`, `0xB462` | reads the result, of the first also an error code, and drops it |
| `0x3122` | shows how long one has played today, for the law of one country (Vietnam) |

The game server registers one for these, but the original client never sends any of them:

| opcode | what its handler does |
|---|---|
| `0x700F`, `0x70C0` | nothing, it is empty |
| `0x700D`, `0x702A` | drops the request |
| `0x7022`, `0x7070` | moves a character or has it use a skill; the server's own scripts give these orders |
| `0x702F`, `0x7303`, `0x747F` | passes the request on to another service |
| `0x706F` | takes who has no party out of the queue for one |
| `0x70C4` | selects what another player has selected |
| `0x7518` | says whether an NPC offers to call the party together |

Handler addresses are deliberately not published here; they live in the local RE notes, the
same way the rest of the decompiler material does (`CONTRIBUTING.md` on the retired knowledge
base). What is worth knowing without them: every opcode above has a measured entry point in
those notes, so a lane that wants one does not have to re-derive it. What it still needs is a
frame **of the original**. A dump file is evidence about the peer that sent it, not about the
opcode; `packet_dump/0x3041.log` with the frames of our own test peer is the example
(`opcodes.md`, free battle).
