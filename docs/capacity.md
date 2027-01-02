# Server capacity

How many players one server carries, and what gives out first. The server steps its world 30
times a second on one thread ([`server/src/tick.rs`](../server/src/tick.rs)), so a step may take
33.3 ms.

In short, by the numbers below: each listener takes 1 000 connections. With more allowed, it is
the fights that fill the step, not the connections. Connected and in the full world, 1 000 players
who hunt take 3 ms of a step, and 3 000 who stand, walk and talk take 2. With 3 000 players of whom
1 800 hunt, measured without the network, the mean step takes 13 ms, and one in a hundred takes 20
to 25: that fits. How many more would fit has not been measured since the fights became cheaper.

## The step without the network

The first table is from before the fights became cheaper; what that changed follows below it.

Measured on 2027-01-01 with the example `step_times`
([`server/examples/step_times/`](../server/examples/step_times/main.rs)) on the server code of
3d9bbeade. One process, no sockets. The world is built from the user's own data and is five minutes
old, so the nests are full (about 50 000 monsters). The run had no `SRO_PK2_PATH`, so the ground was
flat and without walls. The players are spread as on a live server: market 12 %, towns 18 %, hunting
60 % in parties of 8, travelling 10 %. They are in guilds of 40, and the hunters wear four to five
buffs each at 3 000 players and more. Nobody has counted this mix on a real server; it is an
estimate. 1 800 steps warm up, 900 are measured. The time is the CPU time of the world thread, so
time spent waiting for a core is not in it.

| Players | Mean | Median | p99 | Longest | Mean, of the 33.3 ms |
|---:|---:|---:|---:|---:|---:|
| 100 | 0.88 ms | 0.82 ms | 2.06 ms | 3.80 ms | 2.6 % |
| 1 000 | 6.83 ms | 6.23 ms | 21.51 ms | 39.52 ms | 20.5 % |
| 3 000 | 17.30 ms | 15.59 ms | 56.12 ms | 111.33 ms | 51.9 % |
| 5 000 | 31.03 ms | 27.92 ms | 104.41 ms | 220.29 ms | 93.1 % |
| 10 000 | 59.59 ms | 52.57 ms | 212.88 ms | 435.32 ms | 178.8 % |

One run each, on an Apple M4 (4 performance and 6 efficiency cores, 16 GiB, macOS 27.2.1). A player
costs about 6 µs of the mean step, so that grows in a straight line and reaches 33.3 ms at about
5 400 players (read between 5 000 and 10 000). The p99 reaches it at about 1 700 (read between 1 000
and 3 000). So what gives out first is not the mean but single long steps: the longest is already too
long with 1 000 players, and then the world stands still for a moment.

Compared with the run of 2026-12-30 (0549d770e) the mean is a little over half, and the p99 is no
smaller. The two do not compare exactly: the example has since given its players the skills and buffs
of their level, and its world holds about four times as many monsters.

What costs the most at 5 000 players:

| Part | Time | Share |
|---|---:|---:|
| attacks and casts (`combat/attack.rs`) | 12.0 ms | 39 % |
| buffs (`buff/cast.rs`) | 2.9 ms | 9 % |
| what the monsters decide (`monster/mod.rs`) | 2.8 ms | 9 % |
| HP and MP that come back (`combat/recovery.rs`) | 2.3 ms | 7 % |
| party (`party/roster.rs`) | 2.0 ms | 6 % |
| monsters walk | 2.0 ms | 6 % |
| incoming packets | 1.9 ms | 6 % |
| sight | 0.9 ms | 3 % |

### What a fight costs before and after

Since 2027-01-02 the server keeps what the worn items and the passive skills of a character add up
to, instead of adding them up on each call, and reads the row of a skill once instead of in each
step. The same example, in the same flat world and on the same machine, with each commit in turn in
two rounds (89f654e76 before, 192fcbb53 after; the numbers of both rounds):

| Players | Of them hunt | | Mean | p99 | Longest |
|---:|---:|---|---:|---:|---:|
| 1 000 | 600 | before | 7.4 / 9.2 ms | 11.8 / 15.0 ms | 15.8 / 17.0 ms |
| 1 000 | 600 | after | 4.2 / 4.3 ms | 5.9 / 6.1 ms | 12.6 / 7.3 ms |
| 3 000 | 1 800 | before | 23.2 / 18.2 ms | 35.8 / 25.1 ms | 43.4 / 33.9 ms |
| 3 000 | 1 800 | after | 12.8 / 13.2 ms | 20.4 / 24.6 ms | 24.5 / 31.6 ms |

The machine was not equally busy in all of these runs. The walk of the monsters is the same work in
each of them, so it shows how busy it was. Divided by it, a step costs 40 % less with 3 000 players
and 23 % less with 1 000. At 3 000 players the attacks now take 18 % of the step, what the monsters
decide 18 %, the walk of the monsters 17 %, buffs 12 % and parties 6 %.

## With connections

### In the full world

Measured on 2027-01-02 with the bots of [`tools/swarm`](../tools/swarm/README.md) on the server code
of c9abba943, a release build. The world is built from the user's own data, with its ground and its
walls. It holds 10 700 monsters at the start and about 51 000 once the nests are full. Each bot logs
in through the real protocol and has a connection of its own. Server and bots ran on the same
machine, an Apple M4 (10 cores, 16 GiB, macOS 27.2.1). One run each, two minutes long after all bots
were in the world.

- **Hunting** (scene `jagdgruppe`): parties of four on the meadow south of Jangan, four players to a
  square of the server's sight, level 20 with armour, sword and shield. They strike the monsters
  around them until these have brought everybody experience, and share what falls.
- **Spread out** (scene `verteilt`): two players to a square, around the market place of Jangan.
  They stand, walk, sit, talk and play emotes.

| Scene | Players | Median | p99 | Longest | Memory | CPU | To each player | Log-in, median / p99 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Hunting | 100 | 0.42 ms | 1.27 ms | 3.52 ms | 476 MiB | 7 % | 172 B/s | 12 / 15 ms |
| Hunting | 400 | 0.79 ms | 1.47 ms | 5.08 ms | 527 MiB | 12 % | 238 B/s | 12 / 28 ms |
| Hunting | 1 000 | 3.21 ms | 4.52 ms | 27.50 ms | 602 MiB | 36 % | 283 B/s | 12 / 52 ms |
| Spread out | 1 000 | 0.94 ms | 2.81 ms | 11.47 ms | 533 MiB | 14 % | 245 B/s | 13 / 842 ms |
| Spread out | 2 000 | 1.61 ms | 3.65 ms | 374.50 ms | 532 MiB | 27 % | 276 B/s | 13 / 43 ms |
| Spread out | 3 000 | 2.13 ms | 4.65 ms | 11.71 ms | 591 MiB | 43 % | 267 B/s | 13 / 53 ms |

How each number is taken stands below the tables of the next section. No log-in failed and no
connection was turned away.

- One step of the run with 2 000 players took 374.5 ms. In those seconds the machine gave the server
  3 % of a core instead of 27 %, so it was not the server that was slow.
- While they hunt, the swarm asks the server once a second for all monsters, at its admin socket.
  No player does that, and it makes single steps longer.

### In an empty world

Measured on 2027-01-01 with the bots of [`tools/swarm`](../tools/swarm/README.md) on the server code
of c3b9ebd44, a release build. Each bot logs in through the real protocol and has a connection of
its own. Server and bots ran on the same machine: an Apple M4 (10 cores, 16 GiB, macOS 27.2.1), on
which Docker (colima) ran too. One run each; what came before all bots were in the world does not
count.

**The bots of the next two tables do not fight.** They stand, walk, sit, talk and play emotes for 60
seconds, and their world was empty and flat: no monsters, no NPCs, no walls. So the load is small,
and the tables show what connections and sight cost. They say nothing about 3 000 players who fight;
for those take the step without the network, above.

Spread out, two to a square of the server's sight (scene `verteilt`):

| Players | Median | p99 | Longest | Memory | CPU | To each player | Log-in, median / p99 |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 100 | 0.09 ms | 0.41 ms | 0.60 ms | 28 MiB | 1 % | 190 B/s | 11 / 19 ms |
| 500 | 0.22 ms | 1.15 ms | 1.97 ms | 45 MiB | 4 % | 217 B/s | 12 / 19 ms |
| 1 000 | 0.65 ms | 2.96 ms | 4.60 ms | 65 MiB | 19 % | 222 B/s | 12 / 18 ms |
| 2 000 | 0.94 ms | 3.91 ms | 4.97 ms | 107 MiB | 30 % | 232 B/s | 14 / 19 ms |
| 3 000 | 1.31 ms | 2.45 ms | 4.66 ms | 167 MiB | 37 % | 234 B/s | 12 / 19 ms |

All in one square, where each sees every other (scene `menge`):

| Players | Median | p99 | Longest | Memory | CPU | To each player | Log-in, median / p99 |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 100 | 0.06 ms | 0.40 ms | 0.54 ms | 28 MiB | 1 % | 138 B/s | 16 / 22 ms |
| 500 | 0.62 ms | 1.23 ms | 2.43 ms | 58 MiB | 24 % | 631 B/s | 12 / 20 ms |
| 1 000 | 0.32 ms | 1.57 ms | 2.89 ms | 118 MiB | 48 % | 1 245 B/s | 12 / 26 ms |

- The step is timed by the clock, so waiting for a core is in it. The server prints its times every
  five seconds. Median and p99 are the middle one of these, the longest is the longest of all.
- Memory is the largest footprint of the server, CPU its mean share of one core.
- Log-in is the time at the gateway. The bots came one every 50 ms.
- No log-in failed and no connection was turned away. `BENCH_CAPACITY` and `BENCH_PER_ADDRESS` were
  raised for this.
- With one run each, small differences mean little: 3 000 took a smaller p99 than 2 000.

Spread out, a player gets about as many bytes with 3 000 as with 500, since it has as many
neighbours. In the crowd the bytes grow with the number of players, for each of them.

The scenes in which bots play a part of the game, in an empty world or in a full one (11 537
monsters at the start, about 50 000 when the nests were full; no walls either):

| Scene | Bots | World | Median | p99 | Longest | Memory |
|---|---:|---|---:|---:|---:|---:|
| `gruppen`: parties through the board | 100 | empty | 0.15 ms | 0.37 ms | 0.49 ms | 28 MiB |
| `party`: parties by invitation | 100 | empty | 0.18 ms | 0.39 ms | 0.62 ms | 28 MiB |
| `arena`: matches of the Battle Arena | 100 | full | 0.73 ms | 1.60 ms | 18.60 ms | 307 MiB |
| `karawane`: traders, thieves and hunters | 140 | full | 0.99 ms | 2.22 ms | 6.63 ms | 312 MiB |
| `gilde`: two guilds, a union and a war | 8 | full | 0.28 ms | 0.53 ms | 1.01 ms | 319 MiB |
| `akademie`: an academy | 8 | full | 0.28 ms | 0.60 ms | 1.00 ms | 313 MiB |

In `gilde` and `akademie` some steps of the bots were refused and the scenes did not run to their
end, so those two rows cover only a part of them. Since 2027-01-02 both run to their end, with a p99
of 0.43 and 0.45 ms and a longest step of 0.96 and 1.14 ms. In `karawane`, two minutes long, no
trader had sold its load by the end.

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
