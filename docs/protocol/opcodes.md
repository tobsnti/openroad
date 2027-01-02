# Protocol opcode coverage ledger

The CI-checkable scoreboard of protocol coverage. It lists every opcode the
client currently wires through the `packets!` macro in
[`packets/src/lib.rs`](../../packets/src/lib.rs) — the single source of truth for
opcode ↔ type ↔ event wiring. `scripts/check_opcode_ledger.py` fails CI if this
table and the macro disagree, so coverage stays honest.

- **Wired opcode count:** not written down here on purpose — it is derived.
  `python3 scripts/check_opcode_ledger.py` prints it (`OK (N opcodes match)`), and
  the gate rejects a hand-maintained number reappearing in this prose (#558).
- **Original client's opcode surface:** the v1.188 client dispatches roughly 320
  server→client handlers and 169 client→server builders (10 opcodes appear in both
  directions). Use 320 as the S→C denominator when quoting coverage: it counts
  server→client handlers only, so C→S requests never count against it.
- **Two rows, one opcode:** an opcode whose two directions carry **different
  bodies** is bound to one type per direction and therefore gets **one row per
  direction** here. `scripts/check_opcode_ledger.py` compares the *set* of types
  per opcode, so both rows must be present and both names must match the
  `inbound`/`outbound` sections of the `packets!` registry. An opcode whose two
  directions share a body stays one row with the direction `both`, as `0x2001`
  does.
- **Direction in code:** a row of the registry names its direction and the other
  columns of [`identity.rs`](../../packets/src/identity.rs). Its type then
  implements `C2s`, `S2c` or both, and a function that asks for one does not
  accept a packet of the other. The ratchet `opcode_ohne_richtung` rejects a new
  row without columns, and `scripts/check_opcode_ledger.py` rejects a Direction
  cell below that contradicts the registry.
- **Status legend:** `wired` = typed and fanned out; `experimental` = layout not
  yet capture-verified (marked EXPERIMENTAL in-code).
- **Counter-list:** some ids must **never** become packet types — the original's
  internal pseudo-ids, and real opcodes dispatched outside the three handler
  tables. An absence from this ledger is therefore not automatically a gap.

> Direction follows the opcode range (`0x2xxx`/`0x6xxx`/`0x7xxx` client→server;
> `0xAxxx`/`0xBxxx`/`0x3xxx` server→client), unless a capture contradicts it, or what
> the original client builds or has a handler for: **then the proof wins**. A row of the
> registry whose range does not say its direction names that proof in its `evidence`
> column; without it the row does not compile.


## What is *not* in this ledger

The original client dispatches **320** opcodes and the vSRO GameServer **172**; both tables
were read out of the binaries themselves. Those that appear nowhere in this file are in
[`opcodes-unmodelled.md`](opcodes-unmodelled.md).

One routing property from the same measurement, because it changes how the numbers read: the
server indexes its tables with `opcode & 0x7FF`, so `0x3010`, `0x7010` and `0xB010` reach the
same handler there.

## Handshake & global

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x2001` | ModuleIdentification | both | wired | first packet on every connection; `u16`-length-prefixed module name. C→S `SR_Client` + a trailing zero (static read of the original client); S→C the peer's own name, matched against `GatewayServer`/`AgentServer`/`DownloadServer` by `ModuleIdentification::peer_kind()`. The trailing byte is optional inbound; captured both ways, see the type's doc comment |
| `0x2002` | KeepAlive | C→S | wired | 5s ping, empty body; the vSRO server does not answer it. The S→C `0x2002` frames in the workspace's dumps are a test server's echoes |
| `0x2005` | GlobalStateUpdate | S→C | wired | **inbound**, against the `0x2xxx` convention: over 2,000 received frames in the workspace's dumps, copies counted once (2026-12-24), and none sent. `0x6005` follows it |
| `0x6005` | GlobalStateRequest | S→C | wired | **inbound**, against the `0x6xxx` convention: **3,554 received frames in 165 files over every dump root in this workspace** (`dump_census`, 215 roots, 8,133 files, 2026-10-28), every one `S2c`, all of them one single body — `0300020002`, five bytes, `distinct=1` — and **none sent**: no `0x6005.log` under any `c2s/` and no writer in the client, only the reader `on_global_state_request` (`client/src/plugins/net/plugin.rs`). What the dumps place it next to: **every** one of the 3,554 is preceded by a `0x2005` in the same directory, 3,550 of them within 10 ms (median 0 ms, max 774 ms), and none arrives before the first `0x2005` — this is the trailing half of the global-state exchange, and `0300020002` is its empty form (`update_flag` 3, both sections present, both lists terminated at once). Per-directory counts are equal in 163 of the 165 files and unequal in the other two (more `0x2005` than `0x6005`), so the measured property is "always preceded", not "always paired". Senders are the server of an original-client session (394) and our own peers (3,160). A vSRO server wraps it in the massive header `0x600d` (`inner=0x6005`) every time, and `0x2005` too: 170 of 170 frames each `[V capture, peer vSRO]`; the local test servers send both bare. The `Request` in the name is still ours — the one outside source that names `0x6005` calls it `SERVER_READY`, but on the **download** session: a different peer, and a handler that reads no body, so the name does not transfer; see [the download chain](#launcher-the-file-download-chain-measured-not-wired). Renaming would have to move with `packets/src/lib.rs` |
| `0x2113` | XTrapIdentification | both | wired | anti-cheat challenge/response, 1026 bytes both ways (`u8 kind`, `u8 sub`, `u8[0x400]`); the blob stays opaque, the body is kept whole, and nothing sends a reply. C→S rests on the original's send site: every captured reply is the body of `stub_reply()`, not one the original computes |
| `0x4000` | ClientIdentity | C→S | wired | the installation GUID, once after the world join: `u16` length + 38 ASCII characters. **The name is ours** — this opcode is in neither the original client's three dispatch tables (320) nor the GameServer's two (172, lowest index `0x005`; the server masks `opcode & 0x7FF`, so `0x4000` falls on the empty slot 0), so nothing names it and nothing answers it. Measured over every `0x4000.log` in the workspace (88 files): 201 frames, 182 independent observations, **201 of 201 c2s**, all 40 bytes, and one single body — every capture came from the same Windows installation. Watched live 2026-10-28: 0.3–0.5 s after `0xB001`, before the client's own `0x3012` |

## Login & gateway

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x6102` | LoginRequest | C→S | wired |  |
| `0xA102` | LoginResponse | S→C | wired |  |
| `0x6323` | LoginCaptchaConfirmRequest | C→S | wired |  |
| `0xA323` | LoginCaptchaConfirmResponse | S→C | wired |  |
| `0x2322` | LoginCaptchaChallenge | S→C | wired | **inbound**, against the `0x2xxx` convention: over 500 received frames (counted like `0x2005`), and none sent |
| `0x6100` | PatchRequest | C→S | wired | the **launcher's** version check, not ours: locale byte, `u16`-prefixed module name, build `u32`. Direction measured, not assumed — 924 c2s frames in the 2026-09-29 original-client capture plus 104 in `packet_dump/proxy/c2s/0x6100.log`, all byte-identical `16 0900 53525f436c69656e74 d0000000`. OpenRoad's client does not send it (`SV.T` preflight instead) |
| `0xA100` | PatchResponse | S→C | wired | 680 s2c frames in the same capture, every one **two** bytes `01 00` — this type models the success case as one byte, which is what our test peer sends and what the launcher accepts, but not what the real gateway sends. The second byte is `[U]`; see the type's doc comment |
| `0x6104` | NoticeRequest | C→S | wired | one content-id byte, the same `0x16` the patch request carries. 7 c2s frames in `packet_dump/proxy/c2s/0x6104.log`, sent 2-3 ms after `0x6100` |
| `0xA104` | NoticeResponse | S→C | wired | only `notice_count` is modelled: the derive cannot express a counted list of structs, and the only answer we send is the empty one. **Direction is `[S]`, not measured** — no `0xA104` frame exists anywhere in the workspace, because the real gateway never answered our `0x6104`. The launcher blocks on this packet: with a dead notice service it never offers Start |
| `0x6101` | ShardListRequest | C→S | wired |  |
| `0xA101` | ShardListResponse | S→C | wired |  |
| `0x6106` | ShardListPingRequest | C→S | wired |  |
| `0xA106` | ShardListPingResponse | S→C | wired |  |
| `0x6103` | AgentLoginRequest | C→S | wired |  |
| `0xA103` | AgentLoginResponse | S→C | wired |  |

## Launcher: the file download chain (measured, not wired)

The `0x6004`/`0x1001`/`0xA004` chain is the patch download, and it does not run
on the gateway connection: a `0xA100` that answers "outdated" carries a host and
a port, and the client opens a **second** session to it — the peer that answers
`DownloadServer` to `0x2001` (see
[`PeerKind`](../../packets/src/global.rs)). The chain belongs to the **launcher**
(`silkroad.exe`), though the game client carries the same code. OpenRoad
implements none of it: its own launcher does an `SV.T` preflight. So the rows
below are a reading, not a wiring.

The original's own names for the chain, and the order it runs in, come from
**JellyBitz/SilkroadLauncher** (names, field order and control flow read, no code
copied), `SilkroadLauncher/Network/DownloadModule.cs` and
`GatewayModule.cs`:

`0x6005 SERVER_READY` → per file `0x6004 CLIENT_FILE_REQUEST` → n×
`0x1001 SERVER_FILE_CHUNK` → `0xA004 SERVER_FILE_COMPLETED` → next file, or
done. The order is that project's wiring rather than its prose:
`Server_PatchResponse` opens the second session and registers exactly `0x6005`,
`0x1001` and `0xA004` as **receive** handlers, and `Server_Ready` reads no body —
it allocates the temp directory and sends the first `0x6004`. Each completed file
calls the same request again, so `0x6004` repeats per file while `0x6005` happens
once per session. That `0x6005 SERVER_READY` is the **download** peer's packet,
not the gateway one of the same number — the [`0x6005` row](#handshake--global)
above says why the name stays there.

The file list arrives before any of it, in the `0xA100` answer's result 2 /
error 2 branch: `ascii` host, `u16` port, `u32` new version, then entries each
prefixed by a `1` byte — `{u32 id, ascii name, ascii path, u32 size,
u8 import_to_pk2}` — until the prefix is not `1`. Our own wired
[`PatchError`](../../packets/src/gateway.rs) stops after the version: that list
is `[S]` and uncaptured, so it stays out of the type.

The names stay out of a Name column because `scripts/check_opcode_ledger.py`
reads column two as a type name and compares it with the `packets!` registry;
none of the three is wired, so a named row would fail the gate as a ledger entry
without a type.

The patch and notice pair of the same launcher conversation — `0x6100`,
`0xA100`, `0x6104`, `0xA104` — *is* wired, and its rows are in
[Login & gateway](#login--gateway) with their own evidence.

**No capture exists for any of the three below.** `dump_census` over **215
dump roots / 8,133 files / 420 opcode-origin groups** (2026-10-28)
prints **no row at all** for `0x6004`, `0x1001` and `0xA004` — in the same run
that counts 3,554 frames for `0x6005` and 3,959 for `0x6100`, which is the
positive control for the search itself. Why they are absent is measured too: all
**2,831** captured `0xA100` frames carry the body `0100` — result 1, up to date —
so no recorded session ever had a file to fetch. The widths below therefore come
from the user's own binaries (read statically, nothing executed) and the meanings
from that source; each row says which claim rests on which. The two binary
idioms are `MOV WORD PTR [reg], <opcode>` into the packet's opcode slot at
`+0x1050` followed by payload writes, and `CMP WORD PTR [reg], <opcode>` in a
dispatcher.

| Opcode | Direction | Body | Evidence |
|---|---|---|---|
| `0x6004` | C→S | `u32` file id, `u32` zero | two witnesses on the width, one on the meaning: both binaries, client and launcher, build and send it — the opcode, then two payload writes of four bytes each — and `DownloadModule.RequestFileDownload` writes `file.ID` and then a literal `0` `[S]`. The id is the one the `0xA100` file list gave |
| `0xA004` | C→S / S→C `[U]` | one `u8` | the two witnesses agree on the body and disagree on the direction. Ours: both binaries, client and launcher, **build** it client-side with the constant `1` and send it the same way as `0x6004`. The MIT launcher **receives** it, reads `u8 result` and answers with nothing but the next `0x6004` (`Server_FileCompleted`) `[S]`. A constant `1` is the shape of an ack, so "both directions, one body" is the hypothesis — `[U]` until a capture of an out-of-date session shows one side, the other, or both |
| `0x1001` | S→C | the whole body is file bytes | two witnesses, neither of them a capture: the launcher's dispatcher compares it three times, which is how it recognises a packet it received, and `Server_FileChunk` appends the entire body to the open file, reading no header, offset or chunk index `[S]`. The assembled file is zlib: four bytes the source itself calls unknown, a two-byte zlib header, then a deflate stream (`DecompressFile`) `[S]`; one with `import_to_pk2` set is inserted into the `*.pk2` named by the first segment of its path. `[U]`: the launcher also builds one, unexplained |

## Character select / join

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7007` | CharacterSelectionActionRequest | C→S | wired |  |
| `0xB007` | CharacterSelectionActionResponse | S→C | wired |  |
| `0x7001` | CharacterJoinRequest | C→S | wired |  |
| `0xB001` | CharacterJoinResponse | S→C | wired |  |

## World enter & celestial

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x34A5` | CharacterDataBegin | S→C | wired |  |
| `0x3013` | CharacterDataBody | S→C | wired |  |
| `0x34A6` | CharacterDataEnd | S→C | wired |  |
| `0x3020` | CelestialPosition | S→C | wired |  |
| `0x3027` | CelestialUpdate | S→C | wired |  |
| `0x34BE` | ServerTime | S→C | wired | real-world server clock, packed u32, ~10 min cadence; capture-verified. By the clock where the server is, as the dates in its tables: the client sells by it what the mall has for a season |
| `0x3012` | GameReady | C→S | wired | client loading-finished ack, against the `0x3xxx` convention: over 130 frames of the original client in the workspace's dumps (counted like `0x2005`), and none received |

## Entity spawn / despawn

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x3017` | GroupEntitySpawnBegin | S→C | wired | batch begin (kind + count); [`net-entity-spawn-0x3019.md`](../net-entity-spawn-0x3019.md) |
| `0x3018` | GroupEntitySpawnEnd | S→C | wired | empty End marker; 0x3019 carries the data (confirmed against capture); [`net-entity-spawn-0x3019.md`](../net-entity-spawn-0x3019.md) |
| `0x3019` | GroupEntitySpawnData | S→C | wired | group spawn payload (players/NPCs/monsters/item drops); [`net-entity-spawn-0x3019.md`](../net-entity-spawn-0x3019.md) |
| `0x3015` | SingleEntitySpawn | S→C | wired | single spawn (one 0x3019 record); [`net-entity-spawn-0x3019.md`](../net-entity-spawn-0x3019.md) |
| `0x3016` | SingleEntityDespawn | S→C | wired | single despawn (unique_id); [`net-entity-spawn-0x3019.md`](../net-entity-spawn-0x3019.md) |

## Movement & entity state

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7021` | MovementRequest | C→S | wired | to a destination, or with `00 01 <u16 heading>` in a direction, on which the character goes on until it is told something else |
| `0xB021` | MovementResponse | S→C | wired | as `0x7021`; behind it `01` and the place it sets out from, which all 26 captured answers with a direction have |
| `0x7023` | MovementStopRequest | C→S | wired | who goes in a direction stands `[F OpenVSRO, e404152d5]`; no capture |
| `0xB023` | MovementPositionUpdate | S→C | wired |  |
| `0x3028` | EntityPositionUpdate | S→C | wired | `{u16 region, f32 x, y, z, u16 heading, u32 unique id}`: where one is on its way, without stopping it `[V original handler]`. In no capture, though the vSRO server has code that sends it every five seconds for whoever goes in a direction `[F OpenVSRO, e404152d5]`; ours does not. Who has marked a character with a `'hntp'` skill gets one whenever that comes into another square of 320 units `[F OpenVSRO, e404152d5]` |
| `0xB024` | MovementAngleResponse | S→C | wired | turn-in-place; layout from the original's parser, still no capture |
| `0x7024` | MovementAngleRequest | C→S | wired | the heading the client reports **while** turning; bare `u16`, no tail. 80 original-client frames in two sessions, all 2 bytes, 49 distinct values; each of the 24 `0x7021` frames with a direction there is followed 6-20 ms later by a `0x7024` with the same heading (22 of 24 within two units). Earlier "no builder, no capture" was xBot's `PacketBuilder.cs`, not the original |
| `0x7158` | ClientSettingsSave | C→S | wired | the client's own settings, which the server keeps and sends back with the next `0x3013`, kind-discriminated: **0** = reset (`u8 mark`): all kept so far is void and the mark stands from now on; the original client sends `00 07` after GameReady when the mark of its record was not 7 (81 original frames, every one `00 07`; 13 of 308 captured records carry mark 0, none of them a quickslot, the rest 7), **1** = quickslot (`u8 slot, u8 kind, u32 data` — the same triple as the `hotkeys` record in `0x3013`; kind and data 0 empty it; 29 original frames), **2** = the three auto-potion words + delay: bit 15 on, bits 8–14 the percentage, low byte the quickslot (tens + 1, ones, a ten as 10), delay in 100 ms with bit 7 for the player's own (the one original frame, `02 11b2 4a01 4a00 05`, has the HP on at 50 % from slot 1). Meanings `[F OpenVSRO, e404152d5]`. Measured over every `0x7158.log` in the workspace (39 files): 118 frames, 112 independent, 118 of 118 c2s. Nothing answers it in any session |
| `0x30D0` | EntitySpeedUpdate | S→C | wired |  |
| `0x3200` | EntityHwanSpeedUpdate | S→C | wired | how long an entity's actions last, in percent; from OpenVSRO, no capture |
| `0x3201` | AmmoLeft | S→C | wired | `u16`: how many arrows or bolts are left in the other hand, after each shot [F OpenVSRO, e404152d5] |
| `0x30BF` | EntityStateUpdate | S→C | wired |  |
| `0x3054` | EntityLevelUp | S→C | wired |  |
| `0x300C` | NoticeUpdate | S→C | wired | `u16` code, then `[F OpenVSRO, e404152d5]`: `0x0C05` `u32` ref id, a unique monster appeared (captured); `0x0C06` `u32` ref id and a name, who killed it; `0x0C14` `u8` minutes until the Roc goes berserk (0 now, 0xFF once more); `0x0C15` `u8` minutes until it leaves; `0x0C16` the key of a text; `0x0C17` `u8` shrine, `u8` minutes until it opens; `0x0C18` `u8` shrine, `u8` side it opens for, and for the first two shrines `u8` month, day, hour and minute twice, since when it counts for the side and when it opens (the third is captured); `0x0C19` `u8` shrine, `u8` side, without a word; `0x0C1A` `u8` minutes until the copy of a world ends; `0x0C1B` `u16` world that the leader of the party chose; `0x0C1C` `u8` place (1 toast, 2 system messages) and the key of a text. Any other code comes alone and is told in the original's words. Our server sends `0x0C01`, a thief may not bring its transport into a town, `0x0C04`, who rides does not walk into a dungeon, `0x0C05`, `0x0C06`, `0x0C1A`, `0x0C1B` and `0x0C1C`, and to everybody `0x0C08`, a period of the sale of the special goods begins, `0x0C09`, 30 minutes later the goods are on sale, and `0x0C0A`, the sale is over |
| `0x3011` | CharacterDied | S→C | wired | 1-byte kind of the death, 1 = by a foe of its job, 2 = in free battle, 3 = by another character, 4 = by a monster [F OpenVSRO, e404152d5] |
| `0x30D1` | FalconStrike | S→C | wired | the falcon of an archer strikes: `{u32 buff, u32 target, u16 damage}`, 0x8000 if the target dies [F OpenVSRO, e404152d5] |
| `0x30D2` | StateBoard | S→C | wired | the abnormal states the local character has: a `u32` mask with the bits of `0x3057`, then per set bit how long the state lasts (`u32`) and how much of that is over (`u16`), in tenths of a second, and its strength (`u16`) `[F OpenVSRO, e404152d5]`; all 11 captured frames are the empty board, before a teleport and after a death |
| `0x304D` | DropUnlocked | S→C | wired | drop `unique_id`: its owner's right to it is over, 30 s after it fell `[V capture, peer vSRO]` (2130 frames) |

## Progression & vitals

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x3053` | GetUpRequest | C→S | wired | death-window "Return"/get-up (CLIENT_GETUP) |
| `0x3091` | EmoteRequest | C→S | wired | our own emote: the code alone, one byte. C→S in the 0x3xxx range — the same documented exception as `0x3053`, here from its builder in `sro_client.exe` rather than from a capture. Codes come from its seven callers and are **not** the slot order (`EMOTE_CODES`) |
| `0x3091` | EmoteUpdate | S→C | wired | a character's emote, sent to everybody around, its own client too: `u32` entity id + the same code byte `[F OpenVSRO, e404152d5]`. For a pet the code is 1, its trick, which its model has as the first emote. One opcode, two bodies — the registry binds one type per direction. **No frame exists in any dump tree**; the original registers a handler for it |
| `0x3056` | ReceiveExperience | S→C | wired |  |
| `0x3057` | EntityBarsUpdate | S→C | wired |  |
| `0x3058` | AilmentDamage | S→C | wired | `{u32 entity, u32 damage}`: what a burn took off, to the character that lit it |
| `0x304E` | CharacterPointsUpdate | S→C | wired |  |
| `0x303D` | CharacterStatsUpdate | S→C | wired |  |
| `0x70A7` | HwanActionRequest | C→S | wired | jahwan/berserk activation; action byte [U] |
| `0xB0A7` | HwanActionResponse | S→C | wired | error code only when `result != 1` |
| `0x30DF` | HwanLevelUpdate | S→C | wired | HWANLEVEL push |
| `0x7050` | IncreaseStrRequest | C→S | wired | stat-spend (feat/ui-windows, PR #81) |
| `0xB050` | IncreaseStrResponse | S→C | wired |  |
| `0x7051` | IncreaseIntRequest | C→S | wired |  |
| `0xB051` | IncreaseIntResponse | S→C | wired |  |

## Misc server pushes (captured)

Small S→C pushes decoded from a live vSRO 1.188 world-join capture
(PR #179). Typed so the fan-out exists;
client-side handling lands per-epic — `0x3153` has it since the silk balance
landed (`client/src/plugins/net/silk.rs`). `0x3153`/`0x3809` bodies are
capture-verified; `0x3077` was captured empty, so its list-entry shapes are
those of the original's source (see the struct docs in `agent/ingame.rs`).

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x3153` | SilkUpdate | S→C | wired | account silks `{own, gift, point}` (u32×3); capture-verified; kept in `net::silk::SilkBalance`, and the item mall shows the first two (`resinfo/ifnewitemmallmyinfo.txt`) |
| `0x3809` | WeatherUpdate | S→C | experimental | `{weather_type, intensity}` (u8×2); EP-27 (environment/weather) |
| `0x34BA` | ServerEventUpdate | S→C | wired | `{u32 event, u8 state}`: an event of the whole server runs (1) or is over (0); event 1 makes it snow everywhere [F OpenVSRO, e404152d5]. In no capture |
| `0x34F2` | ServerMission | S→C | wired | the missions that all players work on together: how far they are, what all get for one, and which rewards run (`agent/server_mission.rs`) [F OpenVSRO, e404152d5]. In no capture |
| `0x3077` | CharacterFinished | S→C | wired | how long items and skills still wait when a character comes into the world, two lists of a ref id and the milliseconds left; captured empty, the entries [F OpenVSRO, e404152d5]. Our server names the waits that lasted five minutes or more from their beginning, and sends it only if there is one (`server/src/waits.rs`) |
| `0x3078` | DevilSpiritUpdate | S→C | wired | the time of a devil's spirit, by its kind byte: 2 `{u8 slot, i32 seconds}` it is awake for so long from now on, 3 `{u8 slot}` it is over while the spirit is worn (`agent/spirit.rs`) [F OpenVSRO, e404152d5]. In no capture |

## Invites & petitions

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x3080` | InvitePetition | S→C | wired | the invite popup, keyed by its type byte. Petition **9** (academy / training-camp join) ends with a `u16`-length ASCII string (`academy_text`, rendered into `UIIT_STT_TC_JOIN_REQUEST`). Petition **7** (into the world that the quest of a party has for itself) carries the order for that world (`u32, u8, u32, u8, u8, u32, u32, u16 count, count × u32`), and petition **10** (guild war) the body of `0x7110` `[F OpenVSRO, e404152d5]`. Petitions 1–6 and 8 are byte-exact as modelled |
| `0x3080` | InviteResponse | C→S | wired | the invitee's answer: `01 01` accepts, `01 00` declines, and a party petition is declined with `02` and a `u16` error code. The original's server reads the answer byte by petition: for type 2 any value but `0` is a yes, for type 3 only `1` `[F OpenVSRO, 3fd41c714]`, so the codec keeps it raw. It names neither invite nor type; the server correlates by session. C→S in the 0x3xxx range, from the original's builder |
| `0x7062` | PartyInviteRequest | C→S | wired | funnel: server raises a 0x3080 petition on the target |
| `0x7081` | ExchangeInviteRequest | C→S | wired | funnel |
| `0x70F3` | GuildInviteRequest | C→S | wired | funnel |
| `0x7472` | AcademyInviteRequest | C→S | wired | funnel |
| `0xB081` | ExchangeInviteResponse | S→C | wired | inviter-side ack `{success, uid}` |

Not wired: `0xB060` party-ack — **but the premise for leaving it unwired is false.** The original
**does** register a handler, whose own debug string names it
`"OnCreatePartyAck[%d]"`; it is the ack for `0x7060 PartyCreationRequest`, which openroad already
sends. Body: `u8 result`; on `result == 1` a `u32` party value
(**5 bytes**); on `result == 2` a `u16` error code, category 2 (party)
(**3 bytes**). [V] — and this settles the standing `0xB060`-vs-`0xB062` conflict: **0xB060 = create
ack, 0xB062 = invite ack. Different acks, not aliases.** `[U]`: whether the u32 is a party number or
a member count (the client only stores it, and `0xB067` writes the same field).
`0x70B3` is **not** a 0x3080 arm — it pairs with `0xB0B3` stall-talk-response —
and party-match `0x706D`/`0x306E` has its own richer popup.

## Targeting

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7045` | SelectEntityRequest | C→S | wired |  |
| `0xB045` | SelectEntityResponse | S→C | wired | `u8 result`, `u32 unique_id`, then a **mandatory** type-dependent tail. A five-byte header-only answer makes the v1.188 client assert and die, as it reads on past the fifth byte (measured 2026-11-06). The monster tail is 7 bytes — `01`, `u32` current HP, then `01 05`; 292 captured frames are 12 bytes and every monster one ends `01 05`, with real HP values (54, 108, 249, 2062). An NPC has `00`, a `u8` count and the options it offers the character, then `00`, and two more bytes for an NPC of a fortress's town `[V original handler]`; an NPC has option 2 only if there is something to talk about `[F OpenVSRO, e404152d5]`. A gate building has no `00` in front of its `u8` count (`02 07 08 00 00` at Jangan `[V capture, peer vSRO]`). A gate that a character opened has option 0x1C, and then where it leads: `u8` how many places, each with `u8` 2, its `u16` region and three `i32` `[F OpenVSRO, e404152d5]`. The gates of the desert, the one of the traders and hunters and the one of the thieves, put two `u16` in front of the count: how many players of the traders and hunters and how many of the thieves are in the hall and the temples, counted by their guild and not by the suit they wear. The gate of Seth puts two `u8` there: how many are in the first copy of its temple and how many may be in a copy `[F OpenVSRO, e404152d5]`. The gate to the Pharaoh's tombs puts one `u8` there: how many of the three are open to the character `[F OpenVSRO, e404152d5]`. To a trader, an NPC with option 12 ends with `00`, `u8` how many safe trades a day has, `u8` how many the trader began today `[F OpenVSRO, e404152d5]`. A player has `01 05 04`, 10 of 10 `[V capture, peer vSRO]`: a count and option 5 as a monster, and the job state, 4 without the suit of a job. In the suit of one that byte is the job (1 trader, 2 thief, 3 hunter) and a `u8` level in it follows; who selects itself gets nothing behind the header `[F OpenVSRO, e404152d5]`. A refusal is `02` and the `u16` reason: 3 for nobody there or one that the character cannot aim at, 0 for the hidden, 0x6008 for a structure of a fortress that is open, destroyed or not built `[F OpenVSRO, e404152d5]` |

## Combat & skills

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7074` | ObjectActionRequest | C→S | wired | `01 05 u32 skill, 00` ends a buff; for a link (`'lnks'`) its `u32` instance comes before the `00` |
| `0xB074` | ObjectActionResponse | S→C | wired |  |
| `0xB070` | ObjectActionUpdate | S→C | wired | A hit, here and in `0xB071`, has behind its damage a `u32` of the states it brought, a bit for each (`BadStatus`). Flag `0x10` stands on the hits of a skill that has states and no damage: where such a hit brought none, the client writes "resist" over the target [F OpenVSRO, e404152d5]. The start of a cast with `'fitp'` has an f32 behind kind 0: the way its caster looks from then on, in radians from x to z, and its line goes there [F OpenVSRO, e404152d5] |
| `0xB071` | SkillEnd | S→C | wired |  |
| `0x70A1` | SkillLearnRequest | C→S | wired | AGENT_SKILL_LEARN |
| `0xB0A1` | SkillLearnResponse | S→C | wired |  |
| `0x70A2` | MasteryLearnRequest | C→S | wired | AGENT_SKILL_MASTERY_LEARN |
| `0xB0A2` | MasteryLearnResponse | S→C | wired |  |
| `0x3204` | SkillWithdrawalOffer | S→C | wired | no body: a dealer lets the character take skills back with its potions; from OpenVSRO, no capture |
| `0x7202` | SkillLevelDownRequest | C→S | wired | reset item ref `u32`, skill `u32`, new level `u8` (9 B) — the original's builder |
| `0xB202` | MasterySkillLevelDownResponse | S→C | wired | success returns the new (lower) skill id; `02` + u16 code on failure |
| `0x7203` | MasteryLevelDownRequest | C→S | wired | reset item ref `u32`, mastery `u32`, new level `u8` (9 B) — the original's builder |
| `0xB203` | MasteryLevelDownResponse | S→C | wired | exact mirror of 0xB0A2; `02` + u16 code on failure |
| `0xB0BD` | BuffAdd | S→C | wired | target, skill, instance id, then by the skill's params an u8 (`efta`), an u32 (`getv` + `RPBU`/`STDU`/`DTDR`) and an u32 (`hitm`); kept whole |
| `0xB072` | BuffRemove | S→C | wired |  |
| `0xB0BE` | LinkAdd | S→C | wired | the caster's end of a link, told to it alone: skill, instance id, the partner and its name; from OpenVSRO, no capture |
| `0xB0BC` | SkillEvent | S→C | wired | after `1` the part an entity takes of the hits on another: skill, `0x80` if it dies, entity, then a u24 for each hit; any other kind is kept whole; from OpenVSRO, no capture |
| `0x3206` | BuffRemainTime | S→C | wired | `u8` sub-type: 0 = the player's own character, 8 = a pet of the player's, whose id comes first; no capture has the second [F OpenVSRO, e404152d5]; any other sub-type, and any body that does not end where its fields do, is kept whole |
| `0x3207` | DisguiseStarted | S→C | wired | `u32` unique id of a character and `u32` the model it has from now on because of `'msch'`: a monster's, or a player's with `u8` scale, `u8` count and that many `u32` items behind it. Who sees the character later finds the same in its record of the spawn, after the avatar items. From OpenVSRO, no capture |
| `0x3208` | DisguiseEnded | S→C | experimental | no body. The original server sends it as such a look ends, the original client has no reader for it: it goes by the end of the skill (`0xB072`). Our server does not send it. From OpenVSRO, no capture |
| `0x320C` | WaitUpdate | S→C | experimental | how many seconds the character still has to wait (`i32`, at the end). The first byte says for what: 2 = a penalty, whose number follows (`u8`: 3 for the scroll that calls a guild together, 4 for that of its mercenaries, 5 for the way back to the fortress of its guild), 7 = the next special trade, 12 = the next visit to the worlds of a group, whose number follows (`u32`). No capture [F OpenVSRO, e404152d5] |
| `0x351E` | StructureUpdate | S→C | experimental | something that a world has set up has changed: its unique id, then a `u8` for what. The original has only 16, the door that opens (`1`) or shuts (`0`). A door comes with its own spawn record. No capture [F OpenVSRO, e404152d5] |
| `0x325F` | ItemParamStarted | S→C | wired | an item's parameter starts: `u32` unique id of the character (the client does nothing with it), `u32` item behind it, `u32` code (four characters: `urep` EXP, `ursp` and `ures` SP-EXP), `u32` value in percent, `i32` seconds left. The server sends it with the use of the item and again at the login and after a teleport; the client shows a sign for the item if its `Param4` is 1 and the seconds are above 0. No capture [F OpenVSRO, e404152d5] |
| `0x3261` | ItemParamEnded | S→C | wired | an item's parameter is over: `u32` unique id, `u32` item, `u32` code. The client takes the sign off for `urep` and `ursp`. No capture [F OpenVSRO, e404152d5] |

## GM commands

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7010` | GmCommand | C→S | wired | `{u16 sub_id, …typed args}`; sub-ids from the original's own command registry — `0x06` LoadMonster, `0x07` MakeItem, `0x0C` Zoe, `0x0E`/`0x0F` the toggles; `0x01` to `0x05`, `0x08`, `0x0D`, `0x10`, `0x11` and `0x14` are typed too, any other keeps its bytes. What our server does with each: `docs/server-features.md`. **MakeItem was wrongly `0x06` (= LoadMonster) until 2026-08-18.** Note `/zoe` and `/zoe2` share `0x0C`: Zoe2 is a client-side batching wrapper, not a separate sub-command.  |
| `0xB010` | GmResponse | S→C | wired | `{u8 result, u16 gm_command_id, …}` — on ok the u16 echoes the request's sub-command; on fail it is a code (5 no such command, 0x1402 to 0x1406) or, for some commands (0x06, 0x0C, 0x20), the sub-command here too `[F OpenVSRO, e404152d5]`; any other `result` ends after its byte |
| `0x3405` | PenaltyNotice | S→C | wired | `{u8 kind, u32 ends}`: the operator of the server barred the account for a while, from speaking (kind 0) or from trading (kind 1); it comes in place of the answer to what is barred, and `ends` is packed as in `0x34BE` [F OpenVSRO, e404152d5]. In no capture |

## Logout

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7005` | LogoutRequest | C→S | wired | Refused with `0x0801` in a fight as a murderer, in a cape or in the suit of a job, and with `0x0802` while a return scroll works. Who loses its connection in the game stands there for 5 beats, for 20 in such a fight as a murderer or in a suit, and for 60 with trade goods [F OpenVSRO, e404152d5]. |
| `0xB005` | LogoutResponse | S→C | wired |  |
| `0x7006` | LogoutCancelRequest | C→S | wired |  |
| `0xB006` | LogoutCancelResponse | S→C | wired |  |
| `0x300A` | LogoutSuccess | S→C | wired |  |

## Chat

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7025` | ChatRequest | C→S | wired | channel and a running index; a whisper (type 2) names its receiver before the text. Types 1 and 3 are the same request: the account says which of them the answer and the line are, 3 for a game master's [F OpenVSRO, e404152d5] [V capture, peer vSRO: 3 of 3]. A line to the union (type 11) starts with `-<guild>): `, written by the client of the speaker [F OpenVSRO, e404152d5] |
| `0xB025` | ChatResponse | S→C | wired | the refusals [F OpenVSRO, e404152d5]: 3 no character of that very name is in the game, `0x2007` an empty whisper, `0x2008` a notice (type 7) of who is no game master, 5 no stall, `0x200A` no party, `0x200B` no guild, `0x200C` the guild is in no union, `0x200D` silenced (`0x302D`), `0x200E` no right to talk to the union |
| `0x3026` | ChatUpdate | S→C | wired |  |
| `0x302D` | ChatRestriction | S→C | wired | `{10}` in place of the `0xB025` for the fourth line within 4 s or the sixth within 10 s in the local channel; nothing more is heard there for these 10 s [F OpenVSRO, e404152d5]. In no capture |
| `0x730D` | WhisperBlockRequest | C→S | wired | `1` and a name to hear no more whispers from that character, `2` to hear them again. The original client's `{1, "Testmate"}` is captured (2026-09-29) |
| `0xB30D` | WhisperBlockResponse | S→C | wired | the action, then `0` and the name, or why not [F OpenVSRO, e404152d5]: 1 the name is on the list, 2 it is the character's own or, to unblock, not on the list, 3 the list is full (20 names), 4 anything else. The whole list comes in `0x3013` alone |

## Inventory & equipment

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7034` | InventoryOperationRequest | C→S | wired | sub-ops 36 and 35 put a costume on and take it off, both `{u8 from, u8 to}`: 36 from the bag to an avatar slot, 0 to 4, and 35 back, where the server picks the slot of the bag itself `[F OpenVSRO, e404152d5]`; no capture of either |
| `0xB034` | InventoryOperationResponse | S→C | wired | for sub-ops 35 and 36 `{u8 1, u8 op, u8 from, u8 to, u16 0, u8 count}` and `count` more moves `{u8 op, u8 from, u8 to, u16 0}`: a dress takes along what is attached to it `[F OpenVSRO, e404152d5]`; no capture. A buy into a transport (op 19) or a sale out of it that is refused is `{u8 2, u16 code}`: 0x18B0 comes first if the trader wants a quest that is not done, for any goods; for the goods 3-3-8-2, bought, 0x18AF follows while no sale is on, and 0x18D1 for ten minutes from the end of the talk in which such goods were bought, all after 0x184E and before 0x1865 `[F OpenVSRO, e404152d5]`; no capture |
| `0x3036` | PlayerPickupAnimation | S→C | wired |  |
| `0x3038` | EntityEquip | S→C | wired | 9 or **10** bytes: the last one is the item's enhancement (+N), and the original reads it only when `ref_id` is TypeID 3.1.x. A swap sends this alone, for the item put on: between two equips into slot 1 (22:15:10 and 22:15:25) is no `0x3039` `[V capture, peer vSRO]`. 24 captured frames carry 0, 1, 2, 3 and 5; 13 of them could be checked against an inventory or spawn record, and all 13 agree `[V capture, peer vSRO]` |
| `0x3039` | EntityUnequip | S→C | wired | `{u32 uid, u8 slot, u32 ref_id}`. For a costume the slot here and in `0x3038` is that of the avatar, 0 to 4 `[F OpenVSRO, e404152d5]` |
| `0x3052` | InventoryItemDurabilityUpdate | S→C | wired | `{u8 slot, u32 left}`, to the owner alone: between the hits that cost a point (`0xB070`, `0xB071`) and the HP they leave (`0x3057`), and for each item an NPC repairs, before the `0x304E`. A worn item that breaks or is whole again comes with a `0x303D` before it `[V capture, peer vSRO]` |
| `0x3040` | InventoryItemUpdate | S→C | wired | **byte 1 is a bitmask, not an updateType** — 8 bit-gated blocks [V]. The server sends `0x40` (what became of the pet of an item) and `0x80` (the seconds it is rented for) |
| `0x3092` | InventoryCapacityUpdate | S→C | wired | fixed 2 bytes, source-verified from : byte 0 is a **target kind** (1 inventory / 2 storage), not a success flag — there is no failure tail |
| `0x704C` | ItemUseRequest | C→S | experimental | CLIENT_ITEM_USE; SPEC-derived, capture-pending |
| `0xB04C` | ItemUseResponse | S→C | wired | the vSRO shape: 18 of 18 successes echo slot and type, refusals are 3 bytes |
| `0x305C` | ItemUseEffect | S→C | wired | entity uid + itemdata ref, right after every successful item use (vSRO, 18 of 18) |

## NPC interaction (talk / teleport / storage / repair)

Landed with `feat/ui-windows` (PR #81): NPC dialog, teleporter, storage, repair.

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7046` | TalkRequest | C→S | wired |  |
| `0xB046` | TalkResponse | S→C | wired | `01` + the talk option (+1 byte for option 0x0C only: 1 while the special goods 3-3-8-2 are on sale, else 0 `[F OpenVSRO, e404152d5]`), `02` + u16 code, anything else alone; the dialog is not in it |
| `0x704B` | CloseTalkRequest | C→S | wired |  |
| `0xB04B` | CloseTalkResponse | S→C | wired |  |
| `0x705A` | TeleportRequest | C→S | wired |  |
| `0xB05A` | TeleportResponse | S→C | wired |  |
| `0x705B` | TransitionCastingCancelRequest | C→S | wired | cancels a teleport/transition cast in progress |
| `0xB05B` | TransitionCastingCancelResponse | S→C | wired | `02` + `u16` 6 when there was nothing to cancel, of which the client shows nothing. A cancel that works has no answer: the state of who used the scroll (`0x30BF`, kind 11) goes back to 0 `[F OpenVSRO, e404152d5]` |
| `0x7059` | TeleportRecallRequest | C→S | wired | designate a teleporter as the recall point |
| `0xB059` | TeleportRecallResponse | S→C | wired | `01` alone, or `02` + u16 code (original reader and server) |
| `0x34B5` | GameReset | S→C | wired | teleport handshake |
| `0x34B6` | GameResetComplete | C→S | wired | client ack of 0x34B5 |
| `0x7030` | RecallQuestion | S→C | experimental | a guild's leader calls the player: the number of the call, the account of who calls, seconds for the gauge. S→C in the 0x7xxx range, from the original client's handler |
| `0x7031` | RecallAnswer | C→S | experimental | both numbers of the question, and `1` yes or `0` no |
| `0xB030` | RecallFailure | S→C | experimental | `02` + u16 code: why nobody is called |
| `0xB031` | RecallAnswerAck | S→C | experimental | `01` for a yes and a no alike, or `02` + u16 code |
| `0x7519` | PartyCallListRequest | C→S | experimental | the leader of a party asks an NPC of the Forgotten World who of it can come: the NPC |
| `0xB519` | PartyCallListResponse | S→C | experimental | `01`, a count and each member: its account, `1` is here, `2` can come or `3` cannot, its level, and for how many minutes it is still kept out of the other copies; or `02` + u16 code |
| `0x751A` | PartyCallRequest | C→S | experimental | the leader calls the member with this account |
| `0x751A` | PartyCallQuestion | S→C | experimental | that member is asked: the number of the call, the account of the leader, seconds from a yes to the teleport, the leader's name. S→C in the 0x7xxx range, from the original client's handler |
| `0xB51A` | PartyCallFailure | S→C | experimental | `02` + u16 code: why the member is not called |
| `0x751C` | PartyCallAnswer | C→S | experimental | the number of the call, the account of who answers, and `1` yes or `0` no |
| `0xB51C` | PartyCallAnswerAck | S→C | experimental | `01` for a yes, or `02` + u16 code; a no has no answer |
| `0x751D` | WorldExitRequest | C→S | experimental | the way out of a part of the Forgotten World, at its NPC |
| `0xB51D` | WorldExitResponse | S→C | experimental | `01`, or `02` + u16 code |
| `0x703C` | StorageDataRequest | C→S | wired | NPC storage open |
| `0xB03C` | StorageDataResponse | S→C | wired | storage-open error ack (repeat 0x703C refused) |
| `0x3047` | StorageDataBegin | S→C | wired |  |
| `0x3049` | StorageDataChunk | S→C | wired |  |
| `0x3048` | StorageDataEnd | S→C | wired |  |
| `0x7250` | GuildStorageOpenRequest | C→S | wired | guild warehouse open, `npc_unique_id:u32` |
| `0x7251` | GuildStorageCloseRequest | C→S | wired | same builder/body as 0x7250 |
| `0x7252` | GuildStorageListRequest | C→S | wired | the NPC again, sent as soon as 0xB250 says yes — the item stream is this request's reply |
| `0xB250` | GuildStorageResponse | S→C | wired | open ack; `0x4C48` names the member holding the guild-wide lock. Also refuses a close of who does not hold it `[F OpenVSRO, 3fd41c714]` |
| `0xB251` | GuildStorageCloseResponse | S→C | wired | close ack, `u8` and unless it is 1 a `u16` code; no capture |
| `0xB252` | GuildStorageListResponse | S→C | wired | refusal of 0x7252, same form; no capture |
| `0x3253` | GuildStorageDataBegin | S→C | wired | guild storage gold `u64` |
| `0x3255` | GuildStorageDataChunk | S→C | wired | concatenate before parsing |
| `0x3254` | GuildStorageDataEnd | S→C | wired | empty marker |
| `0x703E` | ItemRepairRequest | C→S | wired | `{u32 npc, u8 type}`, and with type 1 the `u8 slot` of the one item; type 2 is everything `[V original handler]`; no capture |
| `0xB03E` | ItemRepairResponse | S→C | wired | `{u8 result}`, and unless it is 1 a `u16 code`; repairing everything always succeeds `[F OpenVSRO, e404152d5]`; no capture |
| `0x7168` | StoreBuyBackRequest | C→S | wired | buy back a sold stack: `{u32 npc, u8 index}`, the index from 0 through the list of what this session sold, oldest first, five at most `[F OpenVSRO, e404152d5]`; no capture. It is not a sub-op of `0x7034`: the server cuts off a client that sends sub-op 34 there |
| `0xB168` | StoreBuyBackResponse | S→C | wired | the refusal alone, `{u8 2, u16 code}`; a buy-back that went through is answered on `0xB034`, sub-op 34 `[F OpenVSRO, e404152d5]`; no capture |
| `0x7150` | AlchemyReinforceRequest | C→S | wired | alchemy box elixir fuse, `{u8 tag = 2, u8 type, u8 count, u8[] slots}`, type 3 for an elixir and 8 for an advanced one `[F OpenVSRO, 3fd41c714]`; a bare `{u8 1}` cancels. The slot list leads with the equipment slot. **Capture-verified** (2026-10-26, proxy between an original client and a private 1.188 server): `02 03 02 32 34` for a fuse without Lucky Powder and `02 03 03 32 35 34` for the retry with it — byte for byte what our encoder emits. So the third byte is a count, Lucky Powder is the third entry of that list rather than an optional field, and type 3 is on the wire instead of inferred from the enum |
| `0xB150` | AlchemyReinforceResponse | S→C | wired | `{u8 result, result == 2 ? u16 code : u8 action, action == 2 ? u8 A, u8 slot (+ u8 C when A == 0) + item record}`. The refusal, success and failure arms all have wire evidence now; **breakdown** (`C != 0`) and the cancel `01 01` have none, the client and the server's source agree on them `[F OpenVSRO, 3fd41c714]`. The two frames of the same shield differ by exactly the `C` byte — the failed one carries it, the successful one does not — which is where this layout put it while it was still a reading of the client alone. No level or durability delta: the client diffs the item it had, and the capture agrees (both acks carry the full record) |
| `0x7151` | AlchemyStoneRequest | C→S | wired | alchemy box stone fuse, the same four fields with the stone kind (4 magic / 5 attribute) in the selector's place; the kind comes from the material's itemdata row. A stone for what helps in alchemy (Immortal, Steady, Lucky, Astral, Attribute Assimilation) adds one time of it, six at most `[F OpenVSRO, e404152d5]`. Our server refuses a magic stone with `0x5410`, and keeps it, if its value comes to nothing there yet, as a resistance to zombie, disease, sleep, fear or bleeding does |
| `0xB151` | AlchemyStoneResponse | S→C | wired | the same body as `0xB150` minus the breakdown flag: a stone attach always returns a record, so it cannot destroy the item. A stone that did not take is no failure arm but the refusal `0x5423` `[F OpenVSRO, e404152d5]` |
| `0x7155` | Alchemy7155Request | C→S | wired | **four-tab window**, *Disjoint* and *Manufacture* — the opcode carries two verbs, which is why the type is named after it and not after one of them. The family's grammar: `{u8 action = 2, u8 AlchemyType, u8 count, u8[count] slots}`, `action = 1` is the window closing on an open operation; any other action, and a body that does not end on the last slot, is kept whole. The type byte is **[V]** — 1 disjoin, 2 manufacture, two shape-identical builders differing in that byte alone. No frame of this opcode has been captured, so the body lengths (4 B for a one-slot *Disjoint*, 8 B for a five-slot *Manufacture*) follow from the grammar, not from the wire: neither button could be triggered on the original client and `packet_dump/` holds no `0x7155.log`. *Fuse* is the alchemy box's button and sends `0x7150`/`0x7151` instead. *Manufacture* names a tablet first and then its elements, and needs no luck `[F OpenVSRO, e404152d5]`; *Disjoint* names whole stacks of material, and the server finds the rondo that they take in the bag. The first stack comes apart at once, the second on the fourth beat after it and each other one three beats after the one before; `action = 1` stops what is left `[F OpenVSRO, e404152d5]` |
| `0xB155` | Alchemy7155Response | S→C | wired | `{u8 result, result == 2 ? u16 code : u8 action, action == 2 ? u8 slot, u32 count}`: action 1 closes the operation, action 2 says how many pieces of the material or the recipe in `slot` are gone, and comes last; *Disjoint* sends it once for each stack. Our server refuses with code 3 and `0x5806` to `0x5814`, the last while a fuse waits. Read off the server's source `[F OpenVSRO, e404152d5]`; no capture |
| `0x3156` | Alchemy7155Stopped | S→C | wired | a *Disjoint* of several stacks ended before its last without being asked to: `{u8 2, u16 code}` for the stack that could not come apart, empty when the character died `[F OpenVSRO, e404152d5]`; no capture |
| `0x704F` | CharacterActionRequest | C→S | wired | posture/gait, one byte, from the action window's two toggle slots; sit/stand also from `KeySitStand` (`N`). `4` = sit/stand toggle is capture-verified (7 frames off the **original** client, `capture-orig/` proxy chain); `2` walk has two frames from an undocumented session, `3` run is in **no** capture; OpenVSRO takes both as that (see the type). No answer of its own: the change comes as `0x30BF` kind 1 |
| `0x7157` | AlchemyDismantleRequest | C→S | wired | take equipment apart, `{u8 SlotCount, u8[] Slots}` — the family's **only** published body. The slots name one piece of equipment and not the rondo it takes, which the server finds in the bag `[F OpenVSRO, e404152d5]`; no capture |
| `0xB157` | AlchemyDismantleResponse | S→C | wired | `{u8 result, if result == 2 u16 errorCode}`. It comes last: each element and stone is told before it with an `0xB034` of sub-op 14, then the rondo and the equipment that are gone. Our server refuses with codes 2 and 3 and `0x5806` to `0x5817`, which it takes from the original `[F OpenVSRO, e404152d5]`; no capture |
| `0x34A9` | MagicOptionGrantRequest | C→S | wired | a smith gives a costume (TypeID 3/1/13) a magic option: `{u8 slot, string option}`, the slot of the bag and the code name of a row of `magicoption.txt` such as `MATTR_AVATAR_STR`. It costs nothing and never fails, and the original's server does not look for a smith `[F OpenVSRO, e404152d5]`; no capture |
| `0x34AA` | MagicOptionGrantResponse | S→C | wired | `{u8 1, u8 1, u8 slot, item}` with the costume as it is now, or `{u8 2, u16 code}`: 2 no room, 3 nothing in the slot, 8 no costume, 9 no slot of the bag, 10 no option for it, 11 none for its degree `[F OpenVSRO, e404152d5]`; no capture |

## Guild (wire only — see EP-15)

Spec-derived from the original client's parser/builder; **no `packet_dump/`
sample exists for any of them**, so all are `experimental`. Byte layout and the
resolving capture per unknown: .
The record arrives chunked (BEGIN → DATA… → END) and is parsed once assembled.

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x34B3` | GuildDataBegin | S→C | experimental | marker; a prefix would be [U] |
| `0x3101` | GuildDataBody | S→C | experimental | one chunk, raw; assemble then `GuildData::parse` |
| `0x34B4` | GuildDataEnd | S→C | experimental | marker |
| `0x30FF` | EntityGuild | S→C | wired | the guild tag of a player, for all who see it: `u32 entity`, `u32 guild_id`, `u16+N guild name`, then **only if the name length ≠ 0** `u16+M grant name`, `u32 crest rev`, `u32 union id`, `u32 union crest rev`, `u8 fortress position` (a **bit-valued** enum: 1 commander, 2 sub-commander, 4 battle-manager, 8 product-manager, 0x10 trainer-manager, 0x20 engineer) and `u8 relation flag`. [V], and captured with `01 01` at the end for a master without a union |
| `0x38F5` | GuildUpdate | S→C | wired | the first byte is the kind: 1 disbanded, 2 joined, 3 left, 5 guild fields by mask, 6 member fields by mask, 13, 14 and 18 a guild of the union came, changed or went, 20 rights, 22 fields of several members by one mask; 5, 6, 20 and 22 are captured. Of the others (25 to 31 war) only the kind is read |
| `0xB0F0` | GuildCreatedData | S→C | experimental | success + the same record inline |
| `0x70F9` | GuildNoticeEditRequest | C→S | wired | title + message |

### Guild lifecycle & membership

The command acks share **one body form** — `{result:u8}` on success, plus a
`u16` error code on refusal — because their handlers sit in one VA cluster
 and each reads the same two fields; the matching server
writers emit the single byte `01`. Layouts, handler VAs and the opcodes that stay
unwired (with the reason) are in
. Spec-derived from the
original's reader *and* writer; no `packet_dump/` sample exists, so all are
`experimental`.

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x3100` | EntityGuildRemove | S→C | wired | bare `u32` entity id; one per member while disbanding |
| `0xB0F1` | GuildDisbandAck | S→C | wired | shared ack form; disband vs leave is [U], see the doc |
| `0xB0F2` | GuildLeaveAck | S→C | wired | shared ack form |
| `0xB0F3` | GuildInviteAck | S→C | wired | shared ack form; success arm inert by design |
| `0xB0F4` | GuildKickAck | S→C | wired | shared ack form |
| `0xB0F8` | GuildJoinAck | S→C | wired | why the character asked into a guild did not join; the asker has `0xB0F3` |
| `0xB0F9` | GuildNoticeEditAck | S→C | wired | the ack for the `0x70F9` we already send |
| `0xB0FA` | GuildPromoteAck | S→C | wired | shared ack form |
| `0xB104` | GuildPermissionUpdateAck | S→C | wired | shared ack form; the new rights come just before it in a `0x38F5`, and in the next guild record |
| `0xB258` | GuildDonateAck | S→C | wired | the one exception: `u32` donated GP on success. `0xB0F6`, which the client reads the same way, answers `0x70F6`; the server has neither `[F OpenVSRO, 3fd41c714]` |
| `0x70F0` | GuildCreateRequest | C→S | wired | `u32` npc id + guild name |
| `0x70F1` | GuildDisbandRequest | C→S | wired | `u32` npc id |
| `0x70F2` | GuildLeaveRequest | C→S | wired | `u32` npc id |
| `0x70F4` | GuildKickRequest | C→S | wired | **by name**, not by member id |
| `0x70FA` | GuildPromoteRequest | C→S | wired | raises the guild's level; `u32` npc id |
| `0x7258` | GuildDonateRequest | C→S | wired | `u32` skill points of one's own, each a guild point `[F OpenVSRO, 3fd41c714]` |
| `0x7104` | GuildPermissionUpdateRequest | C→S | wired | `u8` count, then per member `u32` member id and `u32` rights, the whole mask and not only what changed. Six captured requests with one member each, all accepted `[V capture, peer vSRO]`; more than one member is `[F OpenVSRO, e404152d5]` |

### Guild union / alliance

The acks have the guild ack form above. No request founds a union: it begins with
the first yes to `0x70FB`. No `packet_dump/` sample exists; the meanings are
`[F OpenVSRO, 3fd41c714]`, the record in `0x3102` is `[F OpenVSRO, e404152d5]`.

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x70FB` | UnionInviteRequest | C→S | wired | target-addressed `u32`, like the guild invite |
| `0x70FC` | UnionLeaveRequest | C→S | wired | **empty body** — a real layout, not a missing one |
| `0x70FD` | UnionExpelRequest | C→S | wired | `u32` number of the guild, not the id of its master |
| `0x3102` | UnionData | S→C | wired | the whole union: its number, its crest, its master guild and a record per guild |
| `0xB0FB` | UnionInviteAck | S→C | wired | shared guild ack form, only for a refusal |
| `0xB0FC` | UnionLeaveAck | S→C | wired | shared guild ack form |
| `0xB0FD` | UnionExpelAck | S→C | wired | shared guild ack form |

### Guild leadership (transfer, nicknames, elections, GP history)

A guild whose master stays away elects another. The members on the list of the
election are its candidates and its voters alike, and `0x7107` and `0x3908` name them by
their place in `0xB106`. What the fields mean is `[F OpenVSRO, e404152d5]`; the
time of an entry of `0xB501` is a `time_t` `[V]`, because the original passes it to the
CRT's `_localtime32_s`.

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7103` | GuildMasterTransferRequest | C→S | wired | `u32` NPC, `u32` member id of the new master `[F OpenVSRO, 3fd41c714]` |
| `0x7256` | GuildNicknameRequest | C→S | wired | `u32 member_id`, the nickname; empty takes it away |
| `0x7105` | GuildElectionStartRequest | C→S | wired | `u32 npc` |
| `0x7106` | GuildElectionParticipateRequest | C→S | wired | `u32 election_id`: asks for the list |
| `0x7107` | GuildElectionVoteRequest | C→S | wired | `u32 npc`, `u32 election_id`, `u8` place in the list |
| `0x7501` | GuildGpHistoryRequest | C→S | wired | `u32 npc` |
| `0xB103` | GuildMasterTransferAck | S→C | wired | shared ack form; carries no successor id |
| `0xB256` | GuildNicknameAck | S→C | wired | on success the guild, the member and the nickname |
| `0x3256` | GuildNicknameUpdate | S→C | wired | `u32 guild_id`, the member's name, the nickname; the guild hears it and who sees the member |
| `0x3257` | CrestUpdate | S→C | wired | the crest of a guild (kind 1: number, name, revision) or a union (kind 2: number, `u8` count, the names of its guilds, revision) has changed; revision 0 is no crest. **Kinds 3 and 4 are ours**: number and the picture, 256 places in the palette of Windows, which the original gets by FTP; its client passes over them |
| `0x7259` | GuildMercenaryAbilityRequest | C→S | wired | `{u32 npc, u8 ability}`. The master gives all mercenaries of the guild one ability more, of two at most: 1 defence, 2 attack, 4 hit and parry, 8 HP; 0 takes all away `[V original builder]` |
| `0xB259` | GuildMercenaryAbilityAck | S→C | wired | on success a `u8` of bits that come on top, 0 for none any more `[V original handler]`. The original's server sends it only to refuse; what the mercenaries have now stands in a `0x38F5` for the whole guild `[F OpenVSRO, e404152d5]` |
| `0xB105` | GuildElectionStartAck | S→C | wired | shared ack form; `0x4C33` = "not vote time" |
| `0xB106` | GuildElectionRoster | S→C | experimental | `u32 election_id`, `u32` milliseconds left, then per candidate `u32 member_id`, `u8 votes` |
| `0xB107` | GuildElectionVoteAck | S→C | wired | shared ack form (error category `0x15`); only a refusal is sent |
| `0x3908` | GuildElectionUpdate | S→C | wired | an election begins (1), is over (3), a vote moves (4), the time left (5) |
| `0xB501` | GuildGpHistoryResponse | S→C | experimental | `{time_t, name, gp, reason}` rows, the last first |

### Guild war & siege authority

A war is one record, `GuildWar`. The guild gets all of its wars in `0x3109` as a
member enters the world, and `0x38F5` says what happens after that: a war begins
(25), a member killed or was killed (29), the time that is left (31), somebody gives
up (26, 27), the war is over (28). `0x30EF` goes to all who see a member. The fields
are named after `[F OpenVSRO, e404152d5]`; no capture has a war.

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x3109` | GuildWarInfo | S→C | experimental | `u8` count, then wars; four zero bytes stand for one whose other guild is gone |
| `0x30EF` | GuildRelationUpdate | S→C | wired | `u8` 0 at war, 1 at peace; `u32 guild_id` |
| `0x70FF` | SiegeAuthorityUpdateRequest | C→S | wired | `u32` character id of the member, `u8` bit of the post or 0 to take it away `[F OpenVSRO, e404152d5]`. A probe of ours sent five zeros, and vSRO answered it `[V capture, peer vSRO]` |
| `0xB0FF` | SiegeAuthorityUpdateAck | S→C | experimental | `1`, the guild id, the character id and the bit `[F OpenVSRO, e404152d5]`, or `2` and a `u16` code: vSRO refused the probe with `02 0D 4C` `[V capture, peer vSRO]` |
| `0x3103` | SiegeAuthorityUpdate | S→C | experimental | the guild id, the name of the character and the bit; to all around the character `[F OpenVSRO, e404152d5]` |
| `0x7110` | GuildWarStartRequest | both | wired | the other guild's name, then the terms: `u8` 0, `u32` period, `u8` goal, `u32` stake. The question to the other master is a `0x3080` of type 10 with the same body |
| `0x7112` | GuildWarEndRequest | C→S | wired | `u32 war_id`: the guild gives the war up |
| `0x7113` | GuildWarPrizeRequest | C→S | wired | `u32 npc`: the master fetches the prize |
| `0x7114` | GuildWarRewardRequest | C→S | wired | `u32 npc`: a member asks how much it is |
| `0xB110` | GuildWarStartAck | S→C | wired | shared ack form; only a refusal is sent |
| `0xB112` | GuildWarEndAck | S→C | wired | shared ack form |
| `0xB113` | GuildWarPrizeAck | S→C | wired | shared ack form; `0x4C45` = nothing to fetch |
| `0xB114` | GuildWarRewardAck | S→C | wired | `u32` gold on success |

## Fortress war (`packets/src/agent/siege.rs`, `siege_request.rs`)

`0x385F` is a `u8` kind with a body of its own. The original's client has one for each of the
kinds 0 to 22 and 49 to 52. Our capture is from peace and has two of them: 0, all fortresses,
where nobody holds one (`1 + 1 + 3 x 28 + 1 + 4 = 91` bytes), and 52. What the fields of a held
fortress are, and all kinds but 0 and 52, is `[F OpenVSRO, e404152d5]`.

`0x705E` carries every request that the windows of a fortress make: a `u32` target, a `u8` kind
from 0 to 32 and the fields of the kind. The target is the NPC, and for the kinds 22 and 23 the
guard or the barricade itself. The answer `0xB05E` says the kind again. All of it is
`[F OpenVSRO, e404152d5]`; no capture has one.

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x385F` | SiegeUpdate | S→C | experimental | 0 all fortresses, 1 to 6 and 9 the notices of the war, 7 a tax rate, 8 a guild takes a fortress, 10 the seal of the heart has fallen, 11 a structure changes (the guild of a command post is behind it when it has one, else the body ends), 12 and 13 an application is taken or taken back, 14 a new rank, 15 all structures, 16 the defenders, 17 kills and deaths, 18 the hired helpers, 19 and 20 the reward, 21 and 22 the cave, 49 to 52 the times of the taxes and of the applications |
| `0x705E` | SiegeRequest | C→S | experimental | the kinds: 0 to 5 the tax chest, the rate and the helpers, 6 to 8 the application for the war, 9 to 12 and 24 the structures, 13 to 20 the smith and the trainer, 21 a gate, 22 and 23 a guard or a barricade, 25 to 28 the greeting, the points and the blessing, 29 to 32 the cave. A withdrawal (8) has the side behind the fortress when the original's client sends it |
| `0xB05E` | SiegeResponse | S→C | experimental | the kind of the request, then `1` and the fields of that kind (the body of each is in `SiegeDone`), or `2` and a `u16` code, whose text is in group 30 of the client's table. Nothing answers kind 9, and 31 and 32 take the player there. Who has a blessing already hears of 28 in `0xB070` alone |
| `0x705D` | SiegeReturnRequest | C→S | experimental | the fortress that the guild holds: go there. A probe of ours sent four zeros, and vSRO answered it `[V capture, peer vSRO]` |
| `0xB05D` | SiegeReturnResponse | S→C | experimental | shared ack form; only a refusal is sent, a success moves the player. vSRO refused the probe with `02 01 00` `[V capture, peer vSRO]` |

## Academy (`packets/src/agent/academy.rs`, `academy_savings.rs`, `academy_match.rs`)

A leader, two guardians and five apprentices. Captured are the refusal `02 03 00` of an
invite and an empty page of the board, `01 00 00 00` [V capture, peer vSRO], and `0x747D`
of the original client. All else is `[F OpenVSRO, e404152d5]`. The acks `0xB472` to `0xB477`
have the guild ack form. A refusal has its text in group 29 of the client's table, such as
`0x680F` for a character that has an academy already.

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x7470` | AcademyCreationRequest | C→S | experimental | `u32` unique id of the NPC |
| `0x7471` | AcademyDisbandRequest | C→S | experimental | empty |
| `0x7473` | AcademyExpelRequest | C→S | experimental | the member's name |
| `0x7474` | AcademyLeaveRequest | C→S | experimental | empty |
| `0x7475` | AcademyGraduateRequest | C→S | experimental | what an apprentice thinks of the academy, `0` to `4` for the best |
| `0x7476` | AcademyForcedGraduationRequest | C→S | experimental | the member's name |
| `0x7477` | AcademyNoticeEditRequest | C→S | experimental | title and text |
| `0x7478` | AcademyRankingRequest | C→S | experimental | `u32` unique id of the NPC |
| `0xB470` | AcademyCreationResponse | S→C | experimental | `1` and the academy, or `2` and a `u16` code. After `0x681C` also a `u32`: the seconds until the character may found one again |
| `0xB471` | AcademyDisbandAck | S→C | experimental | as the others, after `0x681D` also the seconds until the academy may end |
| `0xB472` | AcademyInviteAck | S→C | wired | the answer to `0x7472`, above under the invites |
| `0xB473` | AcademyExpelAck | S→C | experimental | |
| `0xB474` | AcademyLeaveAck | S→C | experimental | |
| `0xB475` | AcademyGraduateAck | S→C | experimental | |
| `0xB476` | AcademyForcedGraduationAck | S→C | experimental | |
| `0xB477` | AcademyNoticeEditAck | S→C | experimental | |
| `0xB478` | AcademyRankingResponse | S→C | experimental | all academies with honor at once, each with its place, its leader and the guild of the leader |
| `0x3C81` | AcademyData | S→C | experimental | the academy and its members, at every entry into the world. A character without an academy gets none |
| `0x3C80` | AcademyUpdate | S→C | experimental | by its kind: `1` disbanded, `2` a new member, `3` one less, `4` one graduated, `5` a field of a member, `7` the notice, `10` the player is in or was refused, `12` the honor rank, `13` where a member is |
| `0x3C82` | AcademySavings | S→C | experimental | what an apprentice puts by as it hunts: `0` begun, `1` going on, `7` out of time, each with the `u32` minutes left and the `u32` points, or an end: `5` shared, `8` the level to graduate, `9` |
| `0x3C86` | AcademySavingsTime | S→C | experimental | the `u32` minutes for which they still grow. Their points are at the end of `0x3056` |
| `0x7483` | AcademyPassRequest | C→S | experimental | empty: the apprentice shares its savings with the leader |
| `0xB483` | AcademyGifts | S→C | experimental | what others gave the player: `0` new, `1` still there, or ended by `5` use or time, `8` the level to graduate, `9`, each with a `u8` count and per gift the minutes left, the member and the points; or `2`, the leader is not in the game |
| `0x3C87` | AcademyGiftTime | S→C | experimental | the `u32` minutes that a gift still lasts, and the member |
| `0x747A` | AcademyMatchCreationRequest | C→S | experimental | an entry: its number, the academy, whom it looks for (`1` apprentices, `2` guardians), a title |
| `0x747B` | AcademyMatchEditedRequest | C→S | experimental | the same |
| `0x747C` | AcademyMatchDeleteRequest | C→S | experimental | the number of the entry |
| `0x747D` | AcademyMatchListRequest | C→S | wired | the page |
| `0x747E` | AcademyMatchJoinRequest | C→S | experimental | the number of the entry |
| `0x747E` | AcademyMatchJoinNotify | S→C | experimental | who asks, for the leader. S→C in the 0x7xxx range, from the original client's handler |
| `0x347F` | AcademyMatchJoinResponse | C→S | experimental | the two numbers of the question, and `1` yes or `0` no. C→S in the 0x3xxx range, from the original client's builder |
| `0xB47A` | AcademyMatchCreationResponse | S→C | experimental | the entry, and how many graduated from the academy |
| `0xB47B` | AcademyMatchEditedResponse | S→C | experimental | the entry |
| `0xB47C` | AcademyMatchDeleteResponse | S→C | experimental | the number of the entry |
| `0xB47D` | AcademyMatchListResponse | S→C | wired | a page. The client takes its first entry for the one of its own academy |
| `0xB47E` | AcademyMatchJoinAck | S→C | experimental | how the question ended: `1` yes, `0` no, `2` without an answer |

## Party (wired — EP-14 #96)

Two statements that used to stand here were measured and are false: the family
is **not** "wire only — no consumer yet" (20 of its 21 opcodes have a consumer,
8077 lines and 103 tests behind them), and samples **do** exist — `packet_dump/`
carries 265 party frames, among them 13x `0x3065`, 153x `0x3864` and 11x
`0xB067`. Layouts stay spec-derived from the original client's parser/builder
cross-checked against go-sro where no capture resolves a field; the status
column below says per opcode which of the two it is.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x3065` | PartyData | S→C | wired | full roster; the header is `u8 presence mask` + `u32 number` + *conditional* `u32 master_jid`/`u8 setup` — resolved against a capture: go-sro's split is right and xBot's is wrong ( |
| `0x3864` | PartyUpdate | S→C | wired | delta, 153 frames captured; type 3 for *our own* JID means we left (the roster dismisses itself, see `net/party.rs`), and its last byte why; type 9 names the new leader [F OpenVSRO, e404152d5] |
| `0x306E` | PartyMatchJoinResponse | C→S | wired | C→S despite the 0x3xxx range |
| `0x7060` | PartyCreationRequest | C→S | wired | `unique_id` invitee-vs-self is [U] |
| `0x7061` | PartyLeave | C→S | wired | empty body |
| `0x7063` | PartyKickRequest | C→S | wired |  |
| `0x7069` | PartyMatchCreationRequest | C→S | wired | both u32 are 0, the server sets them: the entry's number and the party's |
| `0x706A` | PartyMatchEditedRequest | C→S | wired | the 0x7069 body with a real party number |
| `0x706B` | PartyMatchDeleteRequest | C→S | wired |  |
| `0x706C` | PartyMatchListRequest | C→S | wired | number shared with CLIENT_PET_DESTROY |
| `0x706D` | PartyMatchJoinRequest | C→S | wired | ask to join the party advertised as `number`, one `u32`; `0xB06D` acknowledges it |
| `0x706D` | PartyMatchJoinNotify | S→C | wired | the same request as the party's master receives it: the applicant's member record. S→C in the 0x7xxx range, from the original's handler |
| `0xB069` | PartyMatchCreationResponse | S→C | wired | `01` + the match record, `02` + u16 code |
| `0xB06A` | PartyMatchEditedResponse | S→C | wired | same shape as `0xB069` |
| `0xB06B` | PartyMatchDeleteResponse | S→C | wired | number present only on success |
| `0xB06C` | PartyMatchListResponse | S→C | wired | `race_type` is the leader's country; the asker's own entry comes twice |
| `0x3068` | PartyDistribution | S→C | experimental | a member got what one of a sharing party picked up: JID, item and how many; the count's width is the ITEM's class, read behind a resolver |
| `0xB060` | PartyCreateResponse | S→C | wired | the **create** ack (not the invite ack — attribution corrected); JID on success, `u16` code on failure |
| `0xB062` | PartyInviteResponse | S→C | wired | the invite ack; empty on success, the invitation itself is `0x3080` |
| `0xB06D` | PartyMatchJoinAck | S→C | wired | branches on `result == 1`, not `== 2` — both tails are `u16` |
| `0xB067` | PartyJoinResponse | S→C | wired | the join ack, 11 frames captured; same shape as `0xB060`, and its success tail is **our own JID** — the id every `0x3864` delta names us by |

## Free battle (capes)

A character puts on one of five capes, and who wears one is an enemy of who wears another
(`packets/src/agent/cape.rs`). No frame of the four is captured. They are as the original client
reads and builds them and the original server writes them [F OpenVSRO, e404152d5].
`packet_dump/0x3041.log` is no frame of the original: its 50 bodies carry skills with their
*names*, which our own test peer made up and the original's handler could not read.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x7402` | NameFlagsRequest | C→S | experimental | `u8`: the marks the player wants, bit 0 the sprout of a beginner by its name, bit 1 the mark of a helper over its head; from OpenVSRO, no capture |
| `0xB402` | NameFlagsUpdate | S→C | experimental | `u32` unique id, `u8`: the marks the character has now, for everyone who sees it; from OpenVSRO, no capture |
| `0x7516` | CapeRequest | C→S | experimental | `u8 cape`: 1 red, 2 gray, 3 blue, 4 white, 5 yellow. 0 takes the cape off, or calls off the change that is under way |
| `0xB516` | CapeResponse | S→C | experimental | `01`, `u32` unique id, `u8 cape`: the change is over, for everyone who sees the character. `02` and a `u16` (`0x8006` to `0x800B`): refused, for who asked |
| `0x3041` | OutfitChangeBegin | S→C | experimental | a character begins to change its cape or its job suit: `u32` unique id, `u8 kind` (2; behind any other the original client reads nothing more), `u8 outfit` (1 cape, 2 job suit), `u8 seconds` |
| `0x3042` | OutfitChangeCancel | S→C | experimental | it broke the change off: `u32` unique id, `u8 kind` (2 cape, 0 job suit) |

## Murder

Who strikes a character that is no foe of its, by cape or by job, is marked for it, and who kills
one that did nothing has penalty points (`packets/src/agent/murder.rs`). No frame of the three is
captured. They are as the original client reads and the original server writes them [F OpenVSRO,
e404152d5]. What everybody sees of it is kind 7 of `0x30BF`: 0 nothing, 1 it struck one lately,
2 a murderer. The records of a character have the same byte, in `0x3015` behind its job, and so
has `0x30CA` for its companions. Only its own client is sent the three:

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x30CD` | PenaltyPointsUpdate | S→C | experimental | `u32`: its penalty points, up to 200,000 |
| `0x30CE` | MurdersTodayUpdate | S→C | experimental | `u8`: how many it murdered today, up to 15 |
| `0x30D3` | MurdersUpdate | S→C | experimental | `u16`: how many murders are not forgiven yet, up to 15 |

## Battle Arena

Rounds in which two teams fight for points or for flags (`packets/src/agent/barena.rs`). `0x34D2`
tells everybody of each round and a player of its own part in it: a request has no answer of its
own. `kind` is 0 for teams drawn by lot, 1 for parties, 2 for guilds and 3 for jobs. `game` is 1
for points and 2 for flags, and a set of games has the bit `0x20` for the one and `0x40` for the
other. `packet_dump/0x34d2.log` holds rounds of all four kinds with the forms `02`, `03`, `05`,
`0D`, `0E` and `0F`, and `FF 01` as the answer to a `0x74D3` of the one byte `02`. The other forms
are as the original client reads and builds them and the original server writes them [F OpenVSRO,
e404152d5]. The team of a character is a byte of its records in `0x3013` and `0x3015`: 0, 1 or
`FF` for none. It changes only on the way into the arena and out of it.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x74D3` | ArenaRequest | C→S | experimental | `01`, `u8 kind`, `u8 game`: the player registers itself, its party or its guild. For a guild the ids of the members that fight follow, a `u32` each, up to 16 and without a count. `02`: it takes that back |
| `0x34D2` | ArenaUpdate | S→C | wired | To everybody, with a `u8 kind` first: `02` players may register and `0F` they still may (`u16` set of games), `03` they may no more, `0D` five minutes are left and `0E` one (`u16`, always 0), `04` the teams gather (`u8 game`), `05` the round is over. To who fights: `08` the fight begins (`u32` milliseconds), `09` it is over (`u8 kind`, `u8` 1 won, 2 lost, 3 drawn, `u8` coins, `u32` skill experience). `FF` and a second byte: `00` registered or not any more (`u8` 1 or 2, `u8 kind`), `01` to `0F` refusals, `40` points for a kill (`u32`), `41` the score (`u32` of each team, `u8` count, and for each of the best `u8` team, name, `u32` points), `80` to `89` news of the flags, `F0` the clock (`u32` length, `u32` elapsed, `u8 kind`, `u8 game`), `F1` the player gets up at its gate in ten seconds, `F2` its bag has no place for the coins |

## Capture the Flag

Matches in which two teams fight for one flag (`packets/src/agent/flagwar.rs`). There is no capture
of one: all of it is as the original client reads and the original server writes it
[F OpenVSRO, e404152d5]. Whether an NPC takes the registration, the byte behind its options in
`0xB045` says: `1` the player may register, `2` it may take that back, `0` neither.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x74B2` | FlagWarRequest | C→S | experimental | No body. The player registers itself, or takes that back if it is registered. |
| `0x34B1` | FlagWarUpdate | S→C | experimental | To everybody: `02` players may register, `03` they may no more, `0D` five minutes are left and `0E` one, `04` the teams come in, `08` they fight (`u16 world`), `09` the fight is over, `05` the match is. To those in the match: `0A` a player takes or places a flag (`u32 unique_id`). To one player: `FF`, a code and what belongs to it, see `FlagWarNotice`. |

## Quests

Only the two rows of the marks are **capture-verified**. The talk (`0x30D4`), the notice
(`0x30EC`), the reward (`0x3514`, `0x7515`, `0xB515`), the giving up (`0x70D9`, `0xB0D9`), the
gathering (`0x30DA`, `0x70DB`, `0xB0DB`) and the catching (`0x30DC`) are as the original client
reads and builds them [F OpenVSRO, e404152d5]; no frame of them is captured. `0x30D0`, `0x30D2`,
`0x30D3` and `0x30DF` are not quest opcodes at all.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x30D4` | TalkMenu | S→C | wired | what an NPC says and the answers to it: `u8 kind` + the key of a text. Kind 4 goes on with a `u8` count and the keys of the answers, kind 5 with an item's code name and an unused `u32` behind them |
| `0x30D4` | TalkMenuAnswer | C→S | wired | the chosen answer, one byte: 1 confirms, 2 is yes, 3 is no, and 5 is the first of a list. C→S in the 0x3xxx range: the original client builds this opcode and never `0x70D4`, which the original server would read the same (its table goes by `opcode & 0x7FF`) but whose filter does not let it through while an NPC talks |
| `0x30D5` | QuestJournalUpdate | S→C | wired | `u8 kind` + `u32 quest`, then for kinds 1 and 2 the quest's record, the one an active quest in `0x3013` has behind its id: two `u8`, a type byte, and behind it `0x04` → `u32` time left, packed like the clock of `0x34BE`: its day, hour and minute say how many are left (`0xFFFFFFFF` = no limit) `[F OpenVSRO, e404152d5]`, `0x08` → `u8` state, `0x10` → counted objectives (`u8` id, `u8` state: 1 open, 2 completed by this packet, 0 done `[F OpenVSRO, e404152d5]`, key string, `u8` counter count and that many `u32`, none at `0xFF`), `0x40` → counted `u32` NPC ref ids. Kind 1 adds, 2 changes (the quest must be active; only the blocks that changed are sent, and the rest of the quest stays `[F OpenVSRO, e404152d5]`), 3 and 4 take the quest out and put its id on the completed list; any other kind carries nothing. `[V original handler]`; **no captured frame exists** in any dump tree, the record's layout stands on the `0x3013` captures (765 records). The quest journal applies it (`QuestJournal::apply_update`) |
| `0x30D6` | QuestMarkAdd | S→C | wired | 24 bytes; `mark_id` is a server pool handle, and the four trailing `u32`s are the target's spawn record — `x`/`y`/`z` truncated plus its `unique_id`, joined against `0x3019` over 294 captured bodies (2026-10-23). The original shows it as a sign over the target's head `[F OpenVSRO, e404152d5]`. No quest id is in the body |
| `0x30D7` | QuestMarkRemove | S→C | wired | whole body is a `mark_id` an earlier `0x30D6` introduced — the capture proves the pairing |
| `0x30EC` | QuestNotice | S→C | wired | the key of a text; at `SN_TALK_COMMON_END` the original client also plays the sound of a finished quest |
| `0x3CA2` | QuestScene | S→C | wired | the client plays a scene, a little film in the world: the name of a file in `script/q_script` of the user's Media, without `.txt`, and `u32` seconds, for which the server lets nobody strike the character and which the client does not use (`agent/scene.rs`) `[F OpenVSRO, e404152d5]`. In no capture |
| `0x3514` | QuestRewardOffer | S→C | wired | opens the reward of a finished quest: `u32` quest, a `u8` the client does not use (4), the key of what the NPC says. The reward itself is in the client's `refqusetreward.txt` |
| `0x7515` | QuestRewardRequest | C→S | wired | take it: `u32` quest, `u8` count and as many `u32` item ids, the ones chosen |
| `0xB515` | QuestRewardResponse | S→C | wired | `01`, or `02` and a `u8`: 1 for a quest there is not, 2 for a wrong number of items, the only one the original client shows |
| `0x70D9` | QuestAbandonRequest | C→S | wired | the player gives up a quest it has taken: `u32` quest |
| `0xB0D9` | QuestAbandonResponse | S→C | wired | `01` and the `u32` quest, which leaves the journal with the `0x30D5` of kind 4 behind it; or `02` and a `u8`: 5 while the character talks to an NPC. The original client has a text for 4, too: this quest cannot be given up |
| `0x30DA` | QuestGatheringBegin | S→C | wired | the character gathers something for a quest: `u32` quest, `u8` seconds for the gauge `[F OpenVSRO, e404152d5]` |
| `0x30DC` | QuestCatchResult | S→C | experimental | what became of a trap that the character threw at a monster: `u32` quest, `u8` 1 when it holds it, 2 when the monster got away. At 1 the original client shows an effect on what is selected; ours does not read it yet `[F OpenVSRO, e404152d5]` |
| `0x70DB` | QuestGatheringCancelRequest | C→S | wired | the button of that gauge: `u32` quest |
| `0xB0DB` | QuestGatheringCancelResponse | S→C | wired | `01` and the `u32` quest: it is off; or `02` and a `u8`: 1 for a quest there is not, 2 for one that does not run |

## Player stall / private shop

The server's side is `server/src/features/stall/`, the client's `client/src/plugins/hud/stall/`.

Spec-derived; **no `packet_dump/` sample exists for any of them**, so all are
`experimental`. Byte layouts, per-field [V]/[S]/[U] tags and the resolving capture
for each unknown: .

The stall listing streams as a **0xFF-sentinel-terminated** row list whose rows
embed the shared item body, so `0x30B7` and `0xB0BA` keep their rows raw behind
resolver-taking accessors — no derive list mode can express either half.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x70B1` | StallCreateRequest | C→S | wired | title only; the original's 63-char cap is UI policy, not wire framing |
| `0x70B2` | StallDestroyRequest | C→S | wired | empty body |
| `0x70B3` | StallTalkRequest | C→S | wired | the owner's uid; answered by `0xB0B3` |
| `0x70B4` | StallBuyRequest | C→S | wired | one slot byte |
| `0x70B5` | StallLeaveRequest | C→S | wired | empty body |
| `0x70BA` | StallUpdateRequest | C→S | wired | derived enum over the update type; a trailing `u16` on the item types and State only, with which State asks for a place in the stall network |
| `0xB0B1` | StallCreateResponse | S→C | wired | `result == 2` carries a u16 error code |
| `0xB0B2` | StallDestroyResponse | S→C | wired | same result/error shape |
| `0xB0B4` | StallBuyResponse | S→C | wired | slot on success, u16 error otherwise (branches on `!= 1`) |
| `0xB0B5` | StallLeaveResponse | S→C | wired | the result byte, then the code after `02` |
| `0xB0BA` | StallUpdateResponse | S→C | experimental | per-type body after `01`, the code after `02`; add/remove carry the whole listing as raw rows |
| `0x30B7` | StallEntityAction | S→C | experimental | enter/exit carry a viewer id; buy (3, or 4 through the stall network) carries the buyer and the remaining listing |
| `0x30B8` | EntityStallCreate | S→C | wired | uid + title + decoration id |
| `0x30B9` | EntityStallDestroy | S→C | wired | uid, then a u16 the original reads too |
| `0x30BB` | EntityStallTitleUpdate | S→C | wired | title edits arrive here, not on 0xB0BA |
| `0xB0B3` | StallTalkResponse | S→C | experimental | the viewer's snapshot on entering a stall: header, the listing as raw rows, then the viewer id list (#759) |

### Stall network (`packets/src/agent/stall_network.rs`)

From anywhere in a town a character searches what all stalls in the network sell, and buys it
without going there. The layouts are the ones the original client builds and reads
`[F OpenVSRO, e404152d5]`; no capture has one of them. What a server of the original answers is
not known: OpenVSRO has no reader for the three requests.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x7461` | StallNetworkSearchRequest | C→S | experimental | search, or turn the page of the last search: step, page from 0, kind, grade |
| `0xB461` | StallNetworkSearchResponse | S→C | experimental | a page of at most 15 goods, each with its item, stall, seller's name, slot, pieces, level, price and number |
| `0x7462` | StallNetworkLeaveRequest | C→S | experimental | empty: the window closed after a search |
| `0x7463` | StallNetworkBuyRequest | C→S | experimental | a found good, every field as the search said it |
| `0xB463` | StallNetworkBuyResponse | S→C | experimental | `1`, or `2` and a `u16` code |

The client reads the one byte of `0xB462` and does nothing with it, so this server sends none.

## Jobs

The guilds of the traders, the thieves and the hunters (`packets/src/agent/job.rs`). The layouts
are as the original client builds and reads them and the original server writes them
`[F OpenVSRO, e404152d5]`. Captured are only three refusals, all `020300`, two of `0x70E6`
and one of `0x70E2`, and the first form of `0x34D5`. The codes are in `job_error`.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x70E1` | JobJoinRequest | C→S | experimental | `u32` unique id of the master, `u8 job`: 1 trader, 2 thief, 3 hunter |
| `0xB0E1` | JobJoinResponse | S→C | experimental | `01`, `u8 job`, `u8` level, `u32` experience; or `02`, `u16` code |
| `0x70E2` | JobLeaveRequest | C→S | wired | `u32` unique id of the master, captured once (`00000000`) |
| `0xB0E2` | JobLeaveResponse | S→C | wired | `01`; or `02`, `u16` code, captured once (`020300`) |
| `0x70E3` | JobAliasRequest | C→S | experimental | `u32` unique id of the master, `u8 kind`: 0 asks whether the alias is free, 1 takes it; the alias |
| `0xB0E3` | JobAliasResponse | S→C | experimental | `01`, `u8 kind`, the alias; or `02`, `u16` code, `u8 kind`, the alias |
| `0x70E4` | JobRankingRequest | C→S | experimental | `u32` unique id of the master, `u8 job`, `u8 kind`: 0 the best by their level, 1 by what they earned in the last week |
| `0xB0E4` | JobRankingResponse | S→C | experimental | `01`, `u8 job`, `u8 kind`, `u8` count, the rows: `u8` rank, alias, `u8` level, then at kind 0 `u32` experience and `u8` origin (0 Chinese, 1 European), at kind 1 `u32` earned; or `02`, `u16` code, `u8 job`, `u8 kind` |
| `0x70E5` | JobRewardRequest | C→S | experimental | `u32` unique id of the master, `u8 kind`: 0 asks for the reward of a thief or a hunter, 1 takes it |
| `0xB0E5` | JobRewardResponse | S→C | experimental | `01`, `u8 kind`, `u32` gold; or `02`, `u16` code, `u8 kind` |
| `0x70E6` | JobHistoryRequest | C→S | wired | `u32` unique id of the master, captured twice (`00000000`, `57010000`) |
| `0xB0E6` | JobHistoryResponse | S→C | wired | `01`, then `u8` level and `u32` experience of the trader, the thief and the hunter `[I]` for the order; or `02`, `u16` code, captured twice (`020300`) |
| `0x30E6` | JobProgressUpdate | S→C | wired | `u8` job, `u8` level, `u32` experience of the player in it, to that player alone |
| `0x30E8` | TradeStageUpdate | S→C | wired | `u8`: how much the goods on the player's transport count, 0 to 5 stars, to that player alone |
| `0x34D5` | SafeTradeUpdate | S→C | wired | `00`, `u8` why: `40` there is none, `41` no more today; or `01`, `u8` why: `50` it begins, `51` it goes on, `u8` how many today, `u8` how many a day. To a trader alone, also as it enters the game, which is captured 92 times, all `0040` `[V capture, peer vSRO]`. With special goods on its transport it has none: `40` as its talk ends, and as it picks some up `[F OpenVSRO, e404152d5]` |

### The war for the shrines of Egypt

Both sides of the job guilds fight for them, the traders and the hunters on one, the thieves on
the other (`packets/src/agent/shrine.rs`). What everyone is told of it comes with `0x300C`. The
client shows how both sides stand in the window of `res_ui/reputation.2dt`. A line in the menu of
the three masters (`NPC_SD_M_AREA_MERCHANT`, `NPC_SD_M_AREA_HUNTER`, `NPC_SD_T_AREA_THIEF`) and a
sign at the edge of the screen ask for it (`client/src/plugins/hud/shrine_war/`). No capture has one
of these `[F OpenVSRO, e404152d5]`.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x74DF` | ShrineWarRequest | C→S | experimental | how do both sides stand: `00`, `u32` unique id of an NPC of the job guilds; or `01`, asked with the sign |
| `0xB4DF` | ShrineWarResponse | S→C | experimental | it opens the window: `00`, then for the shrine of Anubis and for that of Haroeris `u8` whom it is open for (0 nobody, 1 traders and hunters, 2 thieves, 3 all), `u8` month, day, hour and minute since when, the same for when it opens, `u32` points of the traders and hunters, `u32` points of the thieves; or `01`, `u8` why not (`shrine_error`) |
| `0x74E0` | ShrinePointsRequest | C→S | experimental | no body; every ten seconds while the window is open |
| `0xB4E0` | ShrinePointsResponse | S→C | experimental | the points of both sides as above, for the one shrine and then the other |
| `0x34E1` | ShrineSignUpdate | S→C | experimental | `u8`: whether the sign that opens the window is there |

## Trade between the towns

What the traders of the towns pay for the goods of other towns (`packets/src/agent/market.rs`).
The layouts are as the original server writes them and the original client reads them
`[F OpenVSRO, e404152d5]`. Captured are one `0x74D4` and its answer alone. The goods lie in the
bag of a transport pet: `0x7034`/`0xB034` sub-op 19 buys into it, 20 sells from it and 18
throws away what lies in it. Of the goods in the user's data none may be thrown away, so 18 is
always refused with `0x1838`.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x30E0` | GoodsPricesUpdate | S→C | experimental | `u8` count, then `u32` good and `u32` price of one piece, at the trader the player is at |
| `0x74D4` | GoodsRatesRequest | C→S | wired | `u32` row of the trader in the characterdata, captured once (`00000000`) |
| `0xB4D4` | GoodsRatesResponse | S→C | wired | `u16` count, then `u32` good and `u16` percent of its price; captured once (`0000`) |

## Game guide

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x70EA` | GameGuideFlagRequest | C→S | wired | eight bytes written as one blob, carrying one `u64` flag word (the `0xB0EA` handler reads it with a single 8-byte read and shifts it as one 64-bit value; the upper half is zero in all 177 captured frames). **Nine** forms, and in every one the word has **exactly one bit set** — 2^0, 2^1, 2^4, 2^6, 2^8, 2^9, 2^16, 2^21 and 2^24, counted as **independent** observations rather than frames: 13/11/2/33/22/41/3/11/33 = 169 of 177. The four low bits were added 2026-10-29: this row used to say byte 0 is never non-zero, which was a property of the sample (all established characters), not of the field — a freshly created character sends them. **It wants an answer**: unanswered the client repeats the same bit (14x in one session), answered with `0xB0EA` every bit goes exactly once. Bit n stands for the topic 50001 + n of the help book, one of 28 hints for new players [V PK2, `gameguidedata.txt`] |
| `0xB0EA` | GameGuideFlagResponse | S→C | experimental | `01`, `u64` the bits the server keeps: the client shows the hint of the highest one; or `02`, `u16` code |

## Consignment (`packets/src/agent/consignment.rs`)

A character leaves goods with a merchant, others search and buy them, and the seller
fetches the gold. The empty request `0x750E` and its answer `01 00` are captured
[V capture, peer vSRO]; all else is `[F OpenVSRO, e404152d5]`, whose name for it is
"open market". Every answer is 1 and the content, or 2 and a `u16` code. The items in
`0xB506`, `0xB509` and `0xB50A` need the itemdata to be read.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x750E` | ConsignmentListRequest | C→S | wired | empty; the original client sends it once, after the entry |
| `0xB50E` | ConsignmentListResponse | S→C | experimental | the goods of the account, 41 bytes each: number, state, item, pieces, price, deposit, selling fee, end |
| `0x350D` | ConsignmentUpdate | S→C | experimental | what became of goods of the account, unasked and without a result in front |
| `0x7508` | ConsignmentRegisterRequest | C→S | experimental | goods from the bag: slot, pieces, item, kind, price |
| `0xB508` | ConsignmentRegisterResponse | S→C | experimental | 30 bytes for each good that left the bag |
| `0x7509` | ConsignmentUnregisterRequest | C→S | experimental | 1 and a number, or 0 for all that are expired |
| `0xB509` | ConsignmentUnregisterResponse | S→C | experimental | the goods that are back in the bag, each with its item |
| `0x750C` | ConsignmentSearchRequest | C→S | experimental | search, or turn the page of the last search |
| `0xB50C` | ConsignmentSearchResponse | S→C | experimental | a page of goods, with the seller's name |
| `0x7506` | ConsignmentItemRequest | C→S | experimental | the item of a found good (0) or an own one (1) |
| `0xB506` | ConsignmentItemResponse | S→C | experimental | that item, without a slot in front |
| `0x750A` | ConsignmentBuyRequest | C→S | experimental | seller, number, item |
| `0xB50A` | ConsignmentBuyResponse | S→C | experimental | the good with its item, in the bag |
| `0x750B` | ConsignmentSettleRequest | C→S | experimental | the numbers of the sold goods whose gold is fetched |
| `0xB50B` | ConsignmentSettleResponse | S→C | experimental | those numbers |
| `0x7507` | ConsignmentCloseRequest | C→S | experimental | empty; the window closed, and what was found is forgotten |
| `0xB507` | ConsignmentCloseResponse | S→C | experimental | 1 |
| `0x3530` | ConsignmentTicketStart | S→C | experimental | a ticket runs, after its use and after each entry: `u32` item, `u32` seconds left |
| `0x3531` | ConsignmentTicketExtend | S→C | experimental | another one of the kind was used: the same |
| `0x3532` | ConsignmentTicketEnd | S→C | experimental | its time is over: `u32` item |

A ticket is an item of the TypeID 3/3/13/19, used from the bag. `Param1` to `Param4` of its
row are the seconds it runs, how many goods more than 10 the account can have with the
merchant, for how many seconds more than three days a good is for sale, and the percentage
of the price that he keeps in place of 3. While one runs, one of another kind is refused
with `0x1894` `[F OpenVSRO, e404152d5]`.

## Friends (`packets/src/agent/friend.rs`)

`0x3305` is captured, 239 times and every time empty. Its entry is as the
original client reads it. Two sends of `0x7302` by the original client are
captured (2026-09-29, 10 and 15 B). The meanings and all other bodies are
`[F OpenVSRO, e404152d5]`. A character goes by its id in the server's database.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x3305` | FriendListInfo | S→C | wired | all friends, at every entry into the world: id, name, reference row, and `0` for in the game or `1` for not |
| `0x7302` | FriendAddRequest | C→S | wired | ask the character of this name |
| `0x7302` | FriendQuestion | S→C | wired | the question as the asked one gets it: its number, the asker's JID and the asker's name. S→C in the 0x7xxx range, from the original client's handler |
| `0x3303` | FriendAnswerRequest | C→S | wired | the question's two numbers and the answer: `1` yes, `0` no. C→S in the 0x3xxx range, from the original client's builder |
| `0xB302` | FriendAddResponse | S→C | wired | `2` and a `u16` code. With `0x640B` the question ended without a yes, which both hear: how (`0` refused, `2` no answer in time) and the name of who was asked. After a yes both hear `0x3B07` instead |
| `0x3B07` | FriendUpdate | S→C | wired | by its kind: `2` a new friend, `3` one less, `4` one came or left. Of letters: `8` a new one, with its sender, the sender's reference row and the date, and `9` once at the login, how many are not read yet; none is sent if all are |
| `0x7304` | FriendRemoveRequest | C→S | wired | part with a friend, by its id |
| `0xB304` | FriendRemoveResponse | S→C | wired | `1` and the id, after the `0x3B07` that both hear, or `2` and a `u16` code |

## Letters (`packets/src/agent/letter.rs`)

The original client is captured asking for the list (`0x730B`, empty) and
sending one letter (`0x7309`, 2026-09-29, 43 B). No answer is captured: they and
all meanings are `[F OpenVSRO, e404152d5]`. A letter goes by its place in the
server's list, from 0, the newest last. A character has at most 20.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x730B` | LetterListRequest | C→S | wired | empty. The original client asks once, when it first shows its page of letters |
| `0xB30B` | LetterListResponse | S→C | wired | `1` and the letters without their texts: sender, the sender's reference row, date, and `1` for read or `0` for not. Or `2` and a `u16` code |
| `0x7308` | LetterReadRequest | C→S | wired | the letter's place. It counts as read from then on |
| `0xB308` | LetterReadResponse | S→C | wired | `1`, the place and the text, or `2` and a `u16` code: `0x6411` for a place past the 20, `0x6412` for one without a letter |
| `0x730A` | LetterDeleteRequest | C→S | wired | the letter's place. The ones behind it move up |
| `0xB30A` | LetterDeleteResponse | S→C | wired | `1` and the place, or `2` and a `u16` code, as in `0xB308` |
| `0x7309` | LetterSendRequest | C→S | wired | the receiver's name and the text |
| `0xB309` | LetterSendResponse | S→C | wired | `1`, or `2` and a `u16` code: `3` without a receiver, `0x6410` without a text or for one of more than 1000 bytes, `0x640D` for a receiver there is not, `0x6414` for one who has 20 letters |
| `0x730C` | LetterGroupRequest | C→S | wired | one letter to many: `1` for members of the own guild, from its level 3 on, or `2` for the masters of the union, from level 4 on; their names and the text. With `1` a name that is not in the guild is left out, with `2` any name passes |
| `0xB30C` | LetterGroupResponse | S→C | wired | `1` and who did not get it, with the code of `0xB309` for each; or `2` and a `u16` code: `0x6416` without a guild, `0x6415` below the level, `5` for another kind, `3` and `0x6410` as in `0xB309` |

## Pet / COS (consumed by `client/src/plugins/cos/`, EP-19 #101)

Layouts come from the original client's own handlers and builders, cross-checked
against the vSRO server's writers where one exists:
Those supersede the older third-party-derived notes, which are wrong in
five places.

Captures exist for the vehicle half only (`packet_dump/{0x30c8,0x30c9,0xb0cb}.log`,
`c2s/{0x70c5,0x70cb}.log`, 2026-08-16). **No attack-pet or pick-pet packet has ever
been captured**, so the growth block, the pick-pet settings word and `0xB0C5` are
implemented from the binaries alone — CAPTURE_LIST F5/F8/F9.

The server's side is `server/src/features/cos/`. So far that is the horse and the two pets.
A horse is called with a scroll (`0x704C`), ridden (`0x70C5` actions 1 and 4), left (`0x70CB`)
and sent away (`0x70C6`). A pet is called with its item (`0x704C`), called back (`0x70C5`
action 9), named (`0x7117`) and put away (`0x7116`). A grab pet carries items (`0x7034` ops
16, 26 and 27) and picks up what it is sent for (`0x70C5` action 8, answered with `0xB034` ops
17 and 28 or with `0xB0C5`). The server keeps what a pet is set to (`0x7420`); it is the client
that acts on it. A grab pet goes when its rent is over, and an item used on the one that calls
it makes the rent longer (`0x704C` with its slot, `0x3040` mask `0xC0`). A growth pet fights the
monster it is sent for (`0x70C5` action 2) and whatever hits it. Its owner is told what it has
left (`0x3057`), and heals it with a potion (`0x704C` with its unique id). One that dies (`0x30BF`)
lies there for 5 s and does not come back before an item is used on the one that calls it
(`0x704C` with its slot, `0x3040` mask `0x40`). It gains EXP by what its owner kills and loses
some when it is struck dead (`0x30C9` arm 3). With a new level it is another model (arm 7, then
`0x3054`). It gets hungry (arm 4), is weak then and dies in the end. It is fed as it is healed.

| opcode | type | dir | status | notes |
|---|---|---|---|---|
| `0x30C8` | PetData | S→C | experimental | header only; the tail layout is chosen by the model's `tid4`, which is not in the body — read through `PetData::body`. The `u32` behind the HP is the MP by the original server's code [F OpenVSRO, 3fd41c714]; the captured horse has 983 in both, the HP of its model |
| `0x30C9` | PetUpdate | S→C | experimental | all seven arms modelled (`PetUpdatePayload`). Arm 3 is `{i64 exp_delta, u32 source_uid}` — **signed**, a death subtracts. Arm 2 tells how many slots a bag has now and what lies in the new ones, for a transport whose owner rose [F OpenVSRO, e404152d5]; the item records need the itemdata resolver, so they are read through `PetUpdate::bag_items` |
| `0x30CA` | PetStateUpdate | S→C | experimental | `{u32 uid, u8 mask}`, then one byte for each set mask bit: bit 0 the job whose suit the owner wears, 4 without one, bit 1 what kind 7 of `0x30BF` says of the owner [F OpenVSRO, e404152d5] |
| `0x30E7` | StuckDistanceWarning | S→C | wired | one reason byte; not COS-only (1 = job trade cart, 2 = quest monster). The distances the original prints are its own literals |
| `0x330F` | MonsterCaught | S→C | wired | `u32` object of the skill whose effect is shown, 0 for `SYSTEM_MONSTER_CAPTURE`, and `u32` unique id of a monster that was caught for a quest; it goes right after [F OpenVSRO, e404152d5] |
| `0xB0C5` | PetActionResponse | S→C | experimental | 0x70C5 ack. The error code sits **between** the action echo and the uid, so the uid's offset moves with `result`; `item_gid` only on action 8 |
| `0xB0C6` | PetTerminateResponse | S→C | wired | success body empty; the guard is `result != 1`, not `== 2` |
| `0xB0C7` | TransportSellResponse | S→C | experimental | 0x70C7 ack: `result` 1 + the request's kind [F OpenVSRO, e404152d5], 2 + `u16` COS error code, otherwise empty |
| `0xB0CB` | PetPlayerMounted | S→C | experimental | mount/dismount ack. `riding_unique_id` is **unconditional** — a dismount is 10 bytes, and gating it on `is_mounting` (an xBot error) consumed 6 |
| `0xB116` | PetUnsummonResponse | S→C | wired | success body empty; COS error category `0x0C` |
| `0xB117` | PetRenameResponse | S→C | wired | success body empty — the new name arrives as `0x30C9` arm 5, so nothing is applied optimistically |
| `0xB420` | PetSettingsChangeResponse | S→C | experimental | `settings` is present on **both** `settings_type` arms (1 = gold pet, 2 = cash pet), not just type 1 |
| `0x70C5` | PetActionRequest | C→S | experimental | three builder shapes: `Movement`, `Turn` (`u16` heading), and the 9-byte `Attack`/`ItemPickUp`. `Movement` of kind 0 names a direction (`{u8 1, u16 angle}`) instead of a place: the original never builds it, its server takes it as `0x7021` on foot [F OpenVSRO, 3fd41c714]. Actions 2 and 8 are [V] from the server's own writer. `Follow` (9) is what the client sends to call a pet back, and `Charm` (11) has it do its trick, which goes out as a `0x3091`; like 1 and 4 they get no `0xB0C5` [F OpenVSRO, e404152d5]. Unknown codes keep a raw tail |
| `0x70C6` | PetTerminateRequest | C→S | wired | `{u32}`. Dismisses a horse or a transport [F OpenVSRO, e404152d5] |
| `0x70C7` | TransportSellRequest | C→S | experimental | `{u32 npc_unique_id, u8 kind}`: a transport is sold to a stable, always as kind 3 [F OpenVSRO, e404152d5] |
| `0x70CB` | PetMountRequest | C→S | wired | `{u8 mount_state, u32 cos_unique_id}` — **byte first**. Previously wired as a `[U]` 4-byte guess, which was wrong in both width and order; `packet_dump/c2s/0x70cb.log` recorded those probes. The vSRO server took their first byte, `6B`, for the state and let the rider off: any state but 1 dismounts |
| `0x7116` | PetUnsummonRequest | C→S | wired | `{u32}`. Dismisses an attack or a pick pet. For the fifth kind (`tid4` 5), the guild's mercenary, the original sends `0x725A` [F OpenVSRO, e404152d5] |
| `0x7117` | PetRenameRequest | C→S | wired | `{u32, string}`, sent from the companion/pet info window |
| `0x7420` | PetSettingsChangeRequest | C→S | wired | shape from the vSRO server's own reader (`u32, u8, u32`), not from a client builder |
| `0x725A` | MercenariesReleaseRequest | C→S | wired | empty. Lets go all of the guild's mercenaries of the player; the answer is a `0x30C9` arm 1 for each, and `0xB25A` only for a refusal, which this path never has [F OpenVSRO, e404152d5] |

Of `0x30CA` only the job is used; nothing asks yet whether the owner is a murderer.
`0x70C0` stays unwired: the original's server ignores it [F OpenVSRO, e404152d5].
`0x706C CLIENT_PET_DESTROY` shares its number with `PartyMatchListRequest` above,
and one opcode maps to one type.

## Item mall (`packets/src/agent/mall.rs`)

A buy in the mall has no opcode of its own: it is sub-op 24 of `0x7034`, `{u16 group, u8 shop,
u8 tab, u8 slot, u16-length package name, u16 quantity, u64 points, u32 package id}`, answered on
`0xB034` with `{u16 group, u8 shop, u8 tab, u8 slot, u8 n, n × u8 bag slot, u16 quantity,
n × rent block}`. The new balance (`0x3153`) comes before it. All of it is
`[F OpenVSRO, e404152d5]`, no capture.

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x3154` | SilkNotice | S→C | wired | the account's silk changed: `{u8 reason, u8 kind, u32 amount}`, the kinds in the order of `0x3153`. The reason picks the line of the chat |
| `0x711A` | SilkHistoryRequest | C→S | wired | what silk the account got: `{u8 list, u8 period}`, list 1 its own and 2 its gift silk, period 1 to 4 a day, a week, a month and three months, `0xFF` the window closed before the answer |
| `0xB11A` | SilkHistoryResponse | S→C | wired | `{u8 list, u8 unread, u8 result}`, and with result 0 `{u16 n, n × {u32 amount, u32 packed date}}` |

## Player exchange / trade

The layouts were read from the original client's parser and builder; the trades recorded
against vSRO on 2026-08-20 have all twelve opcodes. Staging an item or gold is not here:
it rides `0x7034`/`0xB034`, sub-ops 4 (put an item in), 5 (take it back) and 13 (gold).

| Opcode | Name | Direction | Status | Notes |
|---|---|---|---|---|
| `0x3085` | ExchangeStarted | S→C | wired | window opened; partner uid |
| `0x3086` | ExchangePlayerConfirmed | S→C | wired | empty body |
| `0x3087` | ExchangeCompleted | S→C | wired | empty body |
| `0x3088` | ExchangeCanceled | S→C | wired | **fixed 2 bytes, not empty**: `u16 reason` — the original *does* read it and renders it as an exchange-failed message; the server writes exactly one field. A lost field, not a decode failure. [V] |
| `0x3089` | ExchangeGoldUpdate | S→C | wired | the leading byte is a **mode discriminator**, not an unknown: `1` = a staged **item** (`u8 slot` + the shared item block), `2` = staged **gold** (`u64`); other modes read nothing; decoded per mode (`Gold`, `Item`, `Other`). [V] |
| `0x308C` | ExchangeItemsUpdate | S→C | wired | everything one side has staged: number and item record per entry, for the side's owner with the bag slot in front; raw tail, resolver-decoded |
| `0x7082` | ExchangeConfirmRequest | C→S | wired | empty body |
| `0x7083` | ExchangeApproveRequest | C→S | wired | empty body |
| `0x7084` | ExchangeExitRequest | C→S | wired | empty body |
| `0xB082` | ExchangeConfirmResponse | S→C | wired |  |
| `0xB083` | ExchangeApproveResponse | S→C | wired |  |
| `0xB084` | ExchangeExitResponse | S→C | wired |  |

## Not yet wired

Major subsystems with **no** opcodes wired yet. These are the coverage frontier:

- **Guild** chat / war / storage / alliance — EP-15 (the guild record, log, update and notice edit are wired above)
- **Storage** — EP-17 (player exchange is wired above; own-side staging still missing)
- **Quest** — EP-21
- **Alchemy** (elixir/stone fusion) — P4/P5

Received and deliberately **ignored** by the original, so not wired here either
(kept out of the table above because `scripts/check_opcode_ledger.py` requires
every table row to exist in the `packets!` macro):

- **`0x2110`** — the original's receive loop has an explicit branch that skips the
  whole body without reading a byte, and the opcode is in none of its three
  registration tables. There is no layout to
  wire. Listed in `KNOWN_IGNORED_OPCODES` (`client/src/plugins/net/plugin.rs`) so a
  future capture is logged as known-and-ignored, not as an unhandled opcode, and does
  not attract a speculative layout.

---

_Generated for EP-04.2; keep in sync with `packets/src/lib.rs` via
`scripts/check_opcode_ledger.py` (wired into CI by EP-04.3)._
