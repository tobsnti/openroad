# Server capacity

How many players one server carries, and what gives out first. The server steps its world 30
times a second on one thread ([`server/src/tick.rs`](../server/src/tick.rs)), so a step may take
33.3 ms.

In short, by the numbers below: each listener takes 1 000 connections. With more allowed, one
step in a hundred is too long from about 1 700 players, and the mean step is too long from
about 3 000.

## The step without the network

Measured on 2026-12-30 with the example `step_times`
([`server/examples/step_times/`](../server/examples/step_times/main.rs)) on the server code of
0549d770e. One process, no sockets. The world is built from the user's own data (about 12 100
monsters). The players are spread as on a live server — market 12 %, towns 18 %, hunting 60 % in
parties of 8, travelling 10 % — and are in guilds of 40. Nobody has counted this mix on a real
server; it is an estimate. 900 steps warm up, 900 are measured. The time is the CPU time of the
world thread, so time spent waiting for a core is not in it.

| Players | Mean | Median | p99 | Longest | Of the 33.3 ms |
|---:|---:|---:|---:|---:|---:|
| 100 | 1.15 ms | 0.90 ms | 2.54 ms | 3.23 ms | 3.4 % |
| 1 000 | 12.31 ms | 12.30 ms | 20.27 ms | 26.93 ms | 36.9 % |
| 5 000 | 53.43 ms | 52.76 ms | 99.13 ms | 130.54 ms | 160.3 % |
| 10 000 | 110.55 ms | 114.35 ms | 194.55 ms | 297.81 ms | 331.6 % |

One run each, on an Apple M4 (4 performance and 6 efficiency cores, 16 GiB, macOS 27.2.1) that
ran much else at the same time (load about 30). A player costs 11 to 12 µs of a step, so the
step grows in a straight line: the mean reaches 33.3 ms at about 3 000 players and the p99 at
about 1 700 (read between 1 000 and 5 000).

These numbers are too favourable: the players then knew three attacks and wore no buff, while a
real character on level 60 knows 62 skills and wears up to nine buffs, which makes
`World::boosts` and the buffs (`server/src/features/buff/cast.rs`) cost more than measured. The
example gives its players the skills and buffs of their level since, so it prints other numbers
today.

What costs the most at 5 000 players:

| Part | Time | Share |
|---|---:|---:|
| combat (`combat/attack.rs`) | 31.1 ms | 58 % |
| party (`party/roster.rs`) | 8.3 ms | 16 % |
| incoming packets | 2.1 ms | 4 % |
| sight | 1.7 ms | 3 % |

A profile of 1 000 players who all hunt (macOS `sample`) names two causes:
- Every attacker looks its skill up again in every step, also in the middle of a swing, only to
  ask whether its weapon broke (46 % of the profile). Each lookup goes through
  `SkillDataRow::params()` (`sro_textdata/src/skilldata.rs`), which reads up to 49 columns,
  each with a hash lookup.
- A player's boosts are added up anew from eight modules on every call (`World::boosts`, 26 %).
  Most calls come from the party, which asks for each member in every step (`tell_changes`,
  20 %).

## Connection limits

- **Per listener.** The gateway tells clients a capacity of 1 000, the number a vSRO gateway
  sends (`gateway()` in `server/src/main.rs`). The same number caps the connections each
  listener — gateway and agent — holds at once; the next one is closed at once (`listen()` in
  `server/src/runtime.rs`). `BENCH_CAPACITY` sets another number.
- **Per address.** One IP address may hold 64 connections (`PER_ADDRESS` in
  `server/src/runtime.rs`). `BENCH_PER_ADDRESS` sets another number, for example for bots that
  all come from one machine.
- **File descriptors.** Each connection takes one, so raise `ulimit -n` for many. It takes no
  thread: the connections are tasks on a fixed number of them
  ([ADR 0020](adrs/adr-0020-connections-without-threads.md)). What an idle connection costs
  prints `cargo run --release -p server --example idle_connections`.
