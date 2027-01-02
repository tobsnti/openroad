# swarm

Bots that log in to a server **on this machine** through the real protocol and stand in its world. They are programs, not players: they exist to put many characters into the world at once (load, sight, chat, walking) when a full client per player is too heavy.

## What a bot does
1. Gateway: shard list, `LoginRequest`; the answer carries the agent address and a token.
2. Agent: `AgentLoginRequest`, character list, `Join` of the first character, `GameReady` after the world arrived.
3. If its account has a `probe` in the world file, it sends those frames once (see **Probe**).
4. In the world, every beat (`beat_ms`, each varied by a third) it draws one action from the scene: stand, walk to a random spot within the radius, sit or stand up, say a line, play an emote.
5. A bot that sent nothing for 5 s sends a heartbeat (`0x2002`), as the client does: the server ends a connection that is silent for 60 s.

The handshake, the framing and the checksums are `sro_net`'s client role (the same code as the client); nothing is encrypted or checksummed here by hand. A bot refuses every address that is not a loopback address.

## Run
```
swarm run --welt <fixture.json> --bots 50 --verhalten platz --port 4011
```
- `--welt`: the world file the server got in `BENCH_FIXTURE`. The bots log in as the accounts in it whose user name starts with `--prefix` (default `schwarm`; `rot,blau` takes both), in name order; a `konto<suffix>` entry names only what differs from `konto`, as in the server.
- `--verhalten NAME` takes a scene that comes with the program (`szenen/`), `--scene FILE` one of your own.
- `--pause-ms` (default 50 = 20 log-ins a second) spaces the log-ins: the handshake has a time limit. `--hold` is how long the last bot acts.
- One line a second: `t=… in_world=… failed=… packets_in=… packets_out=… bytes_in=… bytes_out=…` (bytes on the wire of the agent connections, since the start), and in a fight `standing=[…]`, how many of each side live. At the end the first failures, how often each reason came (`failures <count>: <why>`; a failure in the log-in names its part, `probe`, `gateway`, `agent` or `join`, and one that ends a bot in the world starts with `in the world`), the actions drawn and the log-in times (min/median/p99/max).
- If the admin socket fails during the run, one line says why at once (`the monsters: …`, `the jobs: …` or `the skills: …`) and `failed` goes up by one: from then on the bots go by what it said last.
- The server must allow the connections: `BENCH_PER_ADDRESS` raises its limit of 64 per address, `BENCH_CAPACITY` that of 1 000 per listener.

## Scene file
Behaviour lives only there. `region`, `x`, `y`, `z` name the centre. Eight things may stand in it, alone or together:
- **Beat:** `radius` (and `radius_z`, the same along z, `radius` unless set), `beat_ms`, `[weights]` (`stand`, `walk`, `sit`, `say`, `emote`; relative), `say` (lines), `emotes` (codes). With `own_place = true` each bot walks about where the world file's `steht` put it, not about the centre, and stays in that region.
- **Cues:** `[[cue]]` entries with `at` (seconds after the start), `each` (bot *n* is `each * n` later), `who` (bot numbers) or `every`/`from`, and one of `emote`, `say` (lines; with `who`, the *k*-th line goes to the *k*-th of `who`), `sit`, `stand`. `start` is `"ready"` (the line `bereit`) or `"first_emote"` (the first `0x3091` a bot receives); `face_step` makes a bot take one step towards the centre once it is in the world, from where the world file's `steht` put it.
- **Fight:** `[fight]`, sides that strike each other until they fall (`szenen/schlacht.toml`), or that hunt.
  - `[[fight.side]]`: `prefix` of the account names, and any of these:
    - `cape` (1 red, 2 gray, 3 blue, 4 white, 5 yellow). It goes on in ten seconds, only where the server allows free battle and only while its wearer stands still; so give the bots 15 seconds before the start.
    - `hunts = true`: they strike monsters and no other side. Where these are the program asks the server's admin socket (`--admin SOCKET`).
    - `party = 8`: so many of them at a time are a party. The first asks the others in, one a second, and all strike the monsters nearest to it.
    - `teams = true`: they play the matches that they come into, of the Battle Arena or of Capture the Flag, and strike nobody outside of one (section »Matches«).
  - `[[fight.skills]]`: what the bots with one of the weapons `weapon` learn (`learn`, in this order), strike with (`strike`, each with the seconds until it can again) and lay on their weapon (`imbue`, with the seconds it lasts). Without `weapon` it is for all, with `every`/`from` for some of them. The numbers are ids of the server's own skill data. Who has no skill ready swings its weapon.
  - The bots set out `at` seconds after the start of the clock, each up to `spread` seconds later, and strike every `beat_ms` (shortest and longest). Each takes the nearest foe that lives, and rather one whom fewer strike. Who is struck by somebody that is no bot strikes back.
- **Ablauf:** `[[ablauf]]`, roles whose bots take `steps` one after another, over and over (`szenen/party.toml`: every fourth bot founds a party, asks the next two in and talks in it; the others come in, talk and leave).
  - A role has a `name` and takes bots as a cue does (`who`, or `every`/`from`); a bot plays the first role that takes it, and bot *n* begins `at + each * n` seconds after the start of the clock.
  - Steps: `{ found = k }` founds a party with bot *n + k*, `{ invite = k }` asks bot *n + k* into the own party, `{ say = "…" }`, `{ say_party = "…" }`, `{ whisper = { to = k, say = "…" } }`, `"leave"`, `{ wait = 0x3065 }` (until a packet of that opcode comes in) and `{ pause = seconds }`.
  - Steps for a match: `{ until = { opcode = 0x34D2, lead = [2, 0], within = 3600 } }` waits, so many seconds at most, until a packet comes in that begins with these bytes. `{ arena = { kind = "random", game = "score" } }` registers for the round of the Battle Arena that is open: `kind` is `random` for the bot alone or `party` for the party that it leads, `game` is `score` or `flag`. `"flag_war"` registers for the round of Capture the Flag.
  - Steps in a party: `{ party = { post = "…" } }` puts an entry on the board of parties, `{ party = "take_down" }` takes it down, `{ party = { apply = -k } }` looks for the entry of bot *n - k* and comes in through it, `{ party = { expel = k } }` throws bot *n + k* out. The others wait until something is so: `{ party = { holds = 4 } }` (so many are in it; 0 once the server says that the bot is out of its party), `{ party = { leads = k } }` (bot *n + k* leads it), `{ party = "expelled" }` (the bot itself was thrown out), `{ party = { gains = 3 } }` (so many monsters that it did not strike brought it experience), `{ party = "gets" }` (it got something that another picked up). `{ party = "shares" }` picks up what the monsters of the party drop until each in it has got something, and needs `--admin SOCKET`.
  - Steps in an academy: `{ academy = { post = { title = "…", seeks = 3 } } }` (1 seeks apprentices, 2 guardians, 3 both; the server refuses a role that is full), `take_down`, `apply`, `expel` and `holds` as in a party, `{ academy = { found = 2013 } }` (at the NPC of this model, needs `--admin SOCKET`), `{ academy = { notice = "…" } }`, `{ academy = { invite = k } }`, `{ academy = "leave" }`, `{ academy = { graduate = 4 } }` (with this mark, 0 to 4), `{ academy = { graduated = k } }` (bot *n + k* did), `{ academy = { honor = 20 } }` (the bot has so many points of honor), and `{ say_academy = "…" }`.
  - Steps in a guild: `{ guild = { found = 2021 } }` founds one with the name of the bot at the NPC of this model, so a step that names a bot names its guild too. At this NPC are also `rise` (a level more), `leave`, `disband`, `prize` (what a war has brought) and `{ hand_over = { to = k, at = 2021 } }` (bot *n + k* becomes the master); all of them need `--admin SOCKET`. The others are `{ guild = { invite = k } }`, `joined = -k` (it is in the guild of bot *n - k*), `donate = 1350` (skill points), `notice = "…"` and `reads = "…"`, `rights = { of = k, are = 5 }` (the bits of `GuildPermissions`), `post = { to = k, post = 2 }`, `expel = k`, `ally = k` (asks the guild of bot *n + k* into a union), `"leave_union"`, `war = { on = k, goal = 1, stake = 1000 }`, `yield = k` (gives that war up), `won = k`, `lost = k`, and `sees = { members = 4, points = 5400 }`, which waits until the bot counts so many `members`, `level`, `points`, `given`, `rights`, `post`, `allies`, `wars` or `gold`; 0 is true only of what the server has shown it some of before. `{ say_guild = "…" }` and `{ say_union = "…" }` talk.
  - `{ exp = 33000000 }` gives the bot so much experience and needs `--admin SOCKET`. `{ refused = { code = 0x6821, step = … } }` is done when the server refuses the step with this code.
  - A bot takes its next step once the answer to the last one came, or 35 seconds went by, 300 where monsters have to fall and 100 where a war has to end. Asked into a party, an academy, a guild, a union or a war it says yes, to any other question no.
  - At the end one line per step: `ablauf <role> step <i>: done <n> (ms p50 … p99 …) not done {…}`. Not done counts the server's refusals by their code, the steps without an answer and those that name a bot that is not in the world.
- **Jobs:** `[jobs]`, bots with a job (section »Jobs«).
- **Skills:** `[skills]`, bots that cast every skill (section »Skills«).
- **Shops:** `[shops]`, the code names of the merchants all bots go to: `store` (sells what stacks), `smith` (sells weapons and repairs) and `warehouse` (`szenen/laden.toml`, section »Shops«).
- **Siege:** `[siege]`, a fortress that one guild of bots holds and another one takes (section »Fortresses«). What they do for it are steps of an ablauf.
- **World:** `[world]`, a world with copies that a party goes into (section »Worlds with copies«). What they do in it are steps of an ablauf.

## World file
The file the server gets in `BENCH_FIXTURE`. The swarm reads, per `konto<suffix>` entry, `name` and `passwort` (what an entry does not name it takes from `konto`), the `steht` of the matching `charakter<suffix>` (region, x, y, z: where the character stands) and the optional `probe`.

`swarm welt --bots N [--per-square 2] [--vorlage FILE] > world.json` makes one for N bots: the accounts `schwarm001`, … (as many digits as N has, three at least) with the characters `Bot001`, …, laid over the `konto` and `charakter` of the template. Without `--vorlage` that is the bench's (`server/tests/bench.rs`): `test`/`test` with a character of model 1907 at level 10 on Jangan's square. The bots stand in the squares of the server's sight (320 units a side), `--per-square` to a square, the squares in a block around the template's character; the same numbers give the same file. Two to a square is a town spread out (scene `verteilt`); as many to a square as there are bots is a crowd in which everyone sees everyone (scene `menge`). Where the bots are not to be alike, the template has a list `reihe`: the bots take its entries by turns, each laid over the bot's own `charakter` (`szenen/akademie.json`).

`swarm welt --scene FILE [--vorlage FILE] > world.json` makes the characters of a scene with `[jobs]` or `[skills]`, as many as it says.

## Matches
Any number of matches at a time: the server makes them of all who registered. A round of the Battle Arena for 320 bots, who are twenty matches:
```
swarm welt --bots 320 --vorlage level20.json > world.json
swarm run --welt world.json --bots 320 --scene szenen/arena.toml --admin <BENCH_ADMIN of the server> --hold 1800
```
Once the program prints `bereit`, write `arena random` to the server's admin socket, and a few seconds later `arena random now`. The scenes that come with the program are `szenen/arena.toml` (alone), `szenen/arena_party.toml` (parties of eight) and `szenen/flaggenkrieg.toml` (Capture the Flag); each says what to write.
- The characters need level 20, and the points, the weapon and the clothing that go with it: with only a sword a bot has 291 life, and in a match for points it falls to the monsters before it strikes once. So the template has, for instance, `"level": 20, "str": 96, "int": 39` and in `"ausruestung"` a row for each piece, such as `{"platz": 6, "codename": "ITEM_CH_SWORD_03_B", "plus": 0}`: places 0 to 5 are head, chest, shoulders, hands, legs and feet, 6 is the weapon and 7 the shield.
- The program asks the admin socket every second who fights in which match and what stands there. From that each bot knows what to do: to every flag that a team wants goes the one of the team who is nearest to it, who carries a flag takes it to a flagpole of the team, and the others go where the teams meet and strike whom they find. While the gate of the team is shut they look for its key and strike the monsters that have it. Who falls asks to come back.
- The server walks a character straight on only, so `src/ways.toml` has for each of the seven maps the points between which the way is free. Who does not get on goes around by another point.
- What the bots check: every step of these scenes waits for the packet of the server that belongs to it, from the opening of the round over the way into the arena and the reward to the way home. What did not come stands under `not done`. That does not say that anybody fought: bots that cannot leave their start place finish the scene too. So look as well, in every match, whether somebody lost life and whether somebody carried a flag (`players` at the admin socket) and whether there were points (the server's packets, `OPENROAD_WIRE_LOG`).

## Jobs
Traders take goods from one market to the other and back, over and over, thieves lie in wait for them, and hunters go with them (`szenen/karawane.toml`):
```
swarm welt --scene szenen/karawane.toml > world.json
swarm run --welt world.json --scene szenen/karawane.toml --admin <BENCH_ADMIN of the server> --hold 1800
```
How many bots there are, what their accounts are called and what they wear and carry stands in the scene alone; `run` takes `--bots` and `--prefix` from it unless they are given. `--prefix haendler --bots 60` is the caravan without thieves and hunters.
- `[jobs]`: `markets`, two NPCs who sell goods, by their rows in the character data; `fence`, the one who buys what thieves took; `way`, the points `[region, x, y, z]` from the first market to the second, with a free straight way between each two and 30 units beside it; `load`, how many pieces a trader takes along; `each`, how many seconds after the one before it a bot of a side begins.
- `ferry`: `{ from = 27, men = [a, b], lands = [c, d] }` takes them from point 27 to point 28 and back. `men` are the ferrymen on this side and on the other one, `lands` the rows of the teleport data where one comes ashore on either.
- `[[jobs.side]]`: `job` (`trader` if none is named, `thief`, `hunter`), `prefix` of the account names, `bots`, `at` (where they stand at first, in rows) and any number of `[[jobs.side.figure]]`, what the world file says of a character, in turn for one after the other. Each needs the suit of its job. The first slots of the bag hold scrolls: that which calls an animal for traders and thieves, and for thieves behind it that to the den and the one back.
- A trader calls its animal, buys, rides from point to point, takes the ferry, sells and buys again. Who loses its goods calls another animal and begins again at the nearer market.
- A thief calls its animal where it stood at first, gets off and waits. It strikes laden traders, hunters and who struck it, up to 320 units away. When goods from the animal of a bot lie on the ground, its own animal takes one stack; then it reads the scroll to the den, sells to the fence, sends its animal away and reads the scroll back.
- Hunter number n goes with trader number n, over the ferry too, and strikes thieves and who struck the two of them.
- Thieves and hunters strike with what `[fight]` gives them: a `[[fight.side]]` with their `prefix` and nothing else, and `[[fight.skills]]`. Whom the server does not let one strike it leaves alone for 6 seconds.
- Who falls gets up in town and goes back by the way.
- A bot takes its next step once the server's answer came; after a refusal it waits 6 seconds, and without an answer it tries again after 10. Who gets no farther goes a little aside first.
- The program asks the admin socket every second where the characters are and what lies on the ground.
- At the end one line per job and step: `jobs <Job> <Step>: done <n> (ms p50 … p99 …) not done {…}`, with the refusals by their code. `Deliver` is a whole load, from where its first piece came until its last one is sold; `its animal is gone` counts the loads that got lost.

## Fortresses
Two guilds of 15 bots: the first holds the fortress, the second takes it. From the town they go to a gate before it, and inside to the outer gate, the towers and the heart, and strike down one after another:
```
swarm welt --bots 30 --per-square 15 --vorlage szenen/festung_hotan.json > world.json
swarm run --welt world.json --bots 30 --scene szenen/festung_hotan.toml --admin <BENCH_ADMIN of the server> --hold 3300
```
The others are `szenen/festung_jangan.toml`, `szenen/festung_bijeokdan.toml` and `szenen/festung_jangan_barrikaden.toml`, each with a template of its own. The server needs the text data of the game and its `Data.pk2`: without the one it has no fortress, without the other no walls.
- `[siege]`: `fortress`, a row of `siegefortress.txt`; `guild`, how many bots are a guild, the first of them its master; `official`, the model of the NPC that takes the applications; `doors`, the buildings before the fortress that lead into it; `targets`, what is struck, in this order and the heart last; `barricades`, what else nobody may get through while it stands. Each `[[siege.ways]]` has points and the links between them, where the straight way is free: one for the ground before the fortress, one for that inside.
- Steps: `{ siege = "holds" }` gives the fortress to the guild of the bot, by the admin socket. With `returns` the bot goes into it, as who holds it may. `applies` goes to the official and signs the guild up, `goes` to the nearest gate before the fortress. `set_down` puts the bot there, where the town is too far away. `{ siege = { begins = 40 } }` begins a war of 40 minutes once all others are at `war`, and that lasts until the fortress has fallen.
- Steps for barricades: `{ siege = { crosses = 111 } }` walks over the place of one that is not built yet, and back. `builds` has the war aide hired and, once all places were crossed, the barricades of `[siege.works]` built. `{ siege = { stops_at = 111 } }` walks against the one that stands, which has to hold the bot.
- A bot plans the shortest way along the links and goes from point to point. Whom it finds within ten metres of the other guild it strikes first. Who attacks strikes a barricade that stops it too; who holds the fortress waits at what falls next. Who is held on the way tries again and then goes to one point after another around it. Who falls gets up in town and comes again.
- At the end: `siege 3 halt: region … x … z …` for each place where a bot did not get on, with where it was going, how often and which bots. `siege 3 held …` and `siege 3 WENT THROUGH …` name what held bots and what did not. `siege 3 fell: …` has the seconds from the beginning of the war, and the last line says `TAKEN by guild …` or `NOT TAKEN`. Once the fortress was taken, the bots stop without waiting for the end of `--hold`. Unless the fortress was taken and nobody went through what stood, the program ends with 1.

## Worlds with copies
A party of four goes into the first tomb of a pharaoh, or through a hole into the village of Togui in the Forgotten World:
```
swarm welt --bots 4 --vorlage szenen/grab.json > world.json
swarm run --welt world.json --bots 4 --scene szenen/grab.toml --admin <BENCH_ADMIN of the server> --hold 2700
```
The other one is `szenen/togui.toml`, with a template of its own. The server needs the text data of the game and its `Data.pk2`.

- `[world]`: `party`, how many bots are a party, the first of them its leader; `hole`, what the leader uses to open one; `gate`, `out` and `caller`, the gate, the way out and the NPC that calls the others in, each with its model, what it is asked for and where it stands; `bosses`, the models whose end is that of a fight; `doors`, by their numbers in `eventzonedata.txt`, with a place before and one behind each; `ways`, points and the links between them, where the straight way is free.
- Steps, each `{ world = … }`: `"opens"` uses the hole, `"enters"` goes through the gate. `"returns"` does so too, and has to come into the copy that the bot left. `"calls"` calls the others in one after another, `"together"` waits until the whole party is in one copy. `{ fights = 600 }` strikes what comes until a boss falls, for 600 seconds at most; who dies goes in again. `{ clears = 236 }` strikes what there is until that door opens, `holds` walks against it while it is shut, `passes` goes through it. `"leaves"` goes out, and `{ empty = 330 }` waits until nobody was in that copy for so long.
- The bots are stronger than players of their level, so that four of them do what a full party does.
- At the end: how many bosses fell and how often a bot died, and `world amiss: …` for all that was not as it has to be: a bot got through a door that was shut, or not every bot did each of its steps. The program ends with 1 then. It stops without waiting for the end of `--hold` once every bot is at the end of its steps.

## Skills
Three bots for each mastery cast every skill that a character of the level can have from it, and the program lists what the server made of it (`szenen/faehigkeiten.toml`, all seven masteries of the Chinese and all six of the Europeans):
```
swarm welt --scene szenen/faehigkeiten.toml > world.json
swarm run --welt world.json --scene szenen/faehigkeiten.toml --admin <BENCH_ADMIN of the server> --hold 1800
```
Which skills those are and what each needs the program reads from the game's own data, where the server reads it too: `OPENROAD_TEXTDATA_DIR`. Nothing of that stands in the scene.
- `[skills]`: `level`, `strength` and `intellect` of all, `potion` (the row of a potion that gives a share of the MP), `monster` and `monsters` (the row of a monster, and how many of them stand at each school).
- `[[skills.school]]`: `mastery`, `model`, `at` (`[region, x, y, z]`, where free battle is allowed) and `weapon`, a list with one weapon of each kind: `kind` as the skill data number them, `item`, and with it `shield` or `arrows`.
- The bot `skill<mastery>a` casts, `…b` is its friend, in its party and with little HP, and `…c` a foe with another cape. `--prefix skill257,skill513 --bots 6` takes two of the schools.
- Each skill is tried without the MP, with a wrong weapon, without a target, on the bot itself, its friend, a monster and the foe in a free battle, on a place on the ground if it leaps, again while it rests, and on the friend after it died if it is for the dead.
- A try counts once the server has answered and the bot has seen what came of it: HP that somebody lost or got, a buff, a bad state, a leap, or the code of the refusal. What does not come out as the data ask for is tried up to three times.
- At the end one line per skill: `skills <mastery> <id> <name>: Poor refused 3004; Monster hurts 5120; …`, with a `!` before what came out otherwise, `no answer` where the server said nothing, and `?` before what was not tried; and one per mastery with the numbers.

## Shops
Every bot goes to the potion merchant, the smith and the warehouse of Jangan, all of them at the same time:
```
swarm welt --bots 50 --vorlage szenen/laden.json > world.json
OPENROAD_TEXTDATA_DIR=<the server's> swarm run --welt world.json --bots 50 --verhalten laden --admin <BENCH_ADMIN of the server> --hold 180
```
- It buys one piece, a whole stack and as many shields as its bag holds, sells, buys back what it sold, has one thing and then all repaired, and puts things and gold into the warehouse, moves them there and takes them out. In between it asks for what the server has to refuse: a ware it has too little gold for, a thing too many for a full bag, a merchant too far away and so on.
- It keeps a book of its gold, its bag and its warehouse, reckoned from the tables in `OPENROAD_TEXTDATA_DIR`. A step is done when exactly those packets came that the book expects, a refusal with its code. Any other packet, or none for ten seconds, is a fault. The program names the step and the packet, the bot has its character sent anew and goes on with the next part.
- Before the first step the server puts every bot on a place of its own near the scene's centre, and after the last one where it stands (`teleport` of the admin socket). Each time it sends all that the character has, and at the end that has to be what the book says.
- At the end one line per step and answer (`shops buy: refused 0x180F 50 (ms p50 … p99 …)`), one per bot with its bill (`bill of …`) and the number of bots whose bill is right. If one has none or a step went wrong, the program ends with 1.
- What a repair costs is only checked to lie within bounds. A store that takes a tax, or a server with other sell prices than the tables, makes the bills wrong.

## Probe
A `probe` is a string of frames a bot sends once, right after the world has arrived, in the notation of the client's `NETCHECK_PROBE`:
- `<opcode>:<body>`: a frame, opcode and body in hex (`7021:0102`).
- `wait:<opcode>:<seconds>`: holds the frames behind it until a packet of that opcode has come in since the frame before it went out, or the seconds are up, and then goes on either way. A wait that comes first counts what arrived since the log-in.
- `{mount}` inside a body: the number of the bot's own animal, the first four bytes of the last `0x30C8` it received. The frame waits until one has come.
- `drop` (the id of the item that fell last, in the client's notation) is not known to a bot; a probe that uses it is refused.

Bot *n* is the *n*-th account (from 0) in name order. When every bot is in the world, or has given up, the program prints `bereit <bots in the world>`.

## Measured
A server on the same machine (a development build, 33.3 ms steps, 12 047 monsters in the world), 20 bots logging in 50 ms apart and walking, sitting, talking and playing emotes about the court of Jangan (`--verhalten hof`) for 30 seconds:
- All 20 were in the world 1.0 to 1.2 s after the first connection; no log-in failed. Per bot, gateway 20 / 28 / 114 ms and agent 0 / 3 / 118 ms (minimum / median / maximum).
- The server's step took 0.10 ms at the median and 0.2 to 0.5 ms at the 99th percentile, at most 1.7 ms, of 33.3 ms; its step thread was 0 to 1 % busy. About 210 packets a second came in at the bots.
- The swarm process held 9 MB and used less than 1 % of a core. Memory of the server is not given: under memory pressure the system compresses it, and the resident size then says little.
Runs with 100 to 3 000 bots are in [`docs/capacity.md`](../../docs/capacity.md).

The Battle Arena (`szenen/arena.toml`) on 2027-01-01, server 6caaa4c1c, with the game's whole world: 16 bots of level 20 with sword, shield and armour (1 398 life), in two matches of four against four at a time.
- All 16 came from registering to the way home. They were told their reward 285 s after they had come in, and 15 s later they were home.
- The match for flags ended 1002 to 2. Seven times a flag came to a flagpole, five bots carried one, and bots fell 4 times. The winners had 5 Arena Coins and 9 400 skill experience each, the others 1 and 1 410.
- The match for points ended 6 to 18. Bots fell 24 times, 4 times to another bot, for 6 points each. The winners had 5 Arena Coins and 7 050 skill experience each, the others 1 and 1 410.
- The server's step took 0.3 to 1.7 ms in the mean and up to 9.7 ms at the 99th percentile, of 33.3 ms. The longest took 745 ms. That is time by the clock, so waiting for a core is in it, and the machine built and tested other things during the run; whether that was the cause is not known.
- Earlier that day the same bots had only a sword (291 life). The match for flags ended 1015 to 16, with five flags at a flagpole and 31 falls. The match for points ended 0 to 0: the monsters killed every bot before it struck once, 103 times in all.
