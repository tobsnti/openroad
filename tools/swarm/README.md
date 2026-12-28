# swarm

Bots that log in to a server **on this machine** through the real protocol and stand in its world. They are programs, not players: they exist to put many characters into the world at once (load, sight, chat, walking) when a full client per player is too heavy.

## What a bot does
1. Gateway: shard list, `LoginRequest`; the answer carries the agent address and a token.
2. Agent: `AgentLoginRequest`, character list, `Join` of the first character, `GameReady` after the world arrived.
3. If its account has a `probe` in the world file, it sends those frames once (the notation of `NETCHECK_PROBE`: `<opcode>:<body>` and `wait:<opcode>:<seconds>`; `drop` is not known to a bot and is refused).
4. In the world, every beat (`beat_ms`, each varied by a third) it draws one action from the scene: stand, walk to a random spot within the radius, sit or stand up, say a line, play an emote.

The handshake, the framing and the checksums are `sro_net`'s client role (the same code as the client); nothing is encrypted or checksummed here by hand. A bot refuses every address that is not a loopback address.

## Run
```
swarm run --welt <fixture.json> --bots 50 --verhalten platz --port 4011
```
- `--welt`: the world file the server got in `BENCH_FIXTURE`. The bots log in as the accounts in it whose user name starts with `--prefix` (default `schwarm`), in name order; a `konto<suffix>` entry names only what differs from `konto`, as in the server.
- `--verhalten NAME` takes a scene that comes with the program (`szenen/`), `--scene FILE` one of your own.
- `--pause-ms` (default 50 = 20 log-ins a second) spaces the log-ins: the handshake has a time limit. `--hold` is how long the last bot acts.
- One line a second: `t=… in_world=… failed=… packets_in=… packets_out=…`; at the end the actions drawn and the log-in times (min/median/max).
- The server must allow the connections: `BENCH_PER_ADDRESS` raises its limit of 64 per address.

## Scene file
Behaviour lives only there. `region`, `x`, `y`, `z` name the centre. Two things may stand in it, alone or together:
- **Beat:** `radius` (and `radius_z`, the same along z, `radius` unless set), `beat_ms`, `[weights]` (`stand`, `walk`, `sit`, `say`, `emote`; relative), `say` (lines), `emotes` (codes).
- **Cues:** `[[cue]]` entries with `at` (seconds after the start), `each` (bot *n* is `each * n` later), `who` (bot numbers) or `every`/`from`, and one of `emote`, `say` (lines; with `who`, the *k*-th line goes to the *k*-th of `who`), `sit`, `stand`. `start` is `"ready"` (the line `bereit`) or `"first_emote"` (the first `0x3091` a bot receives); `face_step` makes a bot take one step towards the centre once it is in the world, from where the world file's `steht` put it.

Bot *n* is the *n*-th account (from 0) in name order. When every bot is in the world, or has given up, the program prints `bereit <bots in the world>`.
