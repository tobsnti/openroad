# Server features

What the server does with a client's request is a function in the module of that request.
The module registers the function with the registrar (`server/src/registrar/`), and the
world calls it. The reasons are in [ADR 0015](adrs/adr-0015-server-runtime.md) and
[ADR 0016](adrs/adr-0016-feature-modules.md).

A feature is a folder, `server/src/features/<name>/`: `mod.rs` with its one `register`, a
file for each subject, and `tests.rs`. `features/login/` is the example. The modules that
still lie in `server/src/` move there one by one.

The folder's files are private. What another module may use is named in `api.rs`
(`features/combat/api.rs`), and the world, the sight and the other parts of the server that
are no feature use nothing of a feature.

One feature uses another only through that one's `api`, and the uses do not go round in a
circle. Every feature may use `combat`, `inventory`, `movement`, `progress` and `travel`;
the uses of any other feature only become fewer. `make features` checks all of it. Where a
feature may not use another, a hook of the registrar or a type of the core takes the place
of the use.

## How a module registers its handlers

1. Write the handler. The type of its third parameter is the packet, and the packet fixes
   the opcode. The signature follows from what the client is owed:

   | The client | Handler | Method |
   |---|---|---|
   | gets the frames the handler sends | `fn(&mut World, SessionId, P) -> Result<(), Reason>` | `handle` |
   | expects no answer | `fn(&mut World, SessionId, P)` | `handle_silent` |
   | waits, locked, for one answer | `fn(&mut World, SessionId, P) -> A`, and `fn() -> A` for the refusal | `handle_locked` |

   A `Reason` says why the server did not act. It is reported to the operator, not to the
   client.

2. Register it with the session phases in which it is called.
   `server/src/features/npc/talk.rs`:

   ```rust
   pub(crate) fn register(r: &mut Registrar) {
       r.handle(select, Phases::GAME);
       // Outside the game the client was shown no NPC, which `talk` refuses.
       r.handle_locked(talk, talk_refusal, Phases::ANY);
       r.handle(close, Phases::GAME);
   }
   ```

3. A new module gets one line in `register` of `server/src/features/mod.rs`:

   ```rust
   login::register(r);
   ```

The packet needs a `c2s` row in the opcode table (`packets/src/lib.rs`). Without it the
registration does not compile.

### An opcode several features share

The first byte of 0x7034 says what it is: moving an item, buying, selling, trading. Each of
these sub-kinds belongs to a feature of its own, so each is a type of its own, with
`SubKind` naming the opcode's type and the byte (`packets/src/agent/inventory.rs`), and
`handle_sub` registers a handler for one of them.

For 0x7034 use `operation` of `server/src/features/inventory/api.rs` instead. It stops the
character, refuses the dead and sends the one answer (0xB034), so the handler is only the
operation: it returns what was done or the code of the refusal, as in
`server/src/features/npc/selling.rs`:

```rust
operation(r, sell); // fn(&mut World, uid: u32, StoreSellRequest) -> Result<InventoryOperationResult, u16>
```

## What happens before the handler is called

The registrar reads the body strictly: a field that cannot be read or a byte left over is
a refusal. Then it checks the session's phase, and in the game whether the state of the
character allows the request. If one of them fails, the handler is not called and the
reason is reported; a locked request is also answered with its refusal, so the client is
never left waiting.

Two handlers for one opcode, or for one sub-kind of it, panic when the server starts; the
test in `server/src/features/mod.rs` finds that before.

## When the state of a character forbids a request

The dead do not walk, and who trades does not talk to an NPC. These rules are the original
server's and are data: `server/data/msgfilter.tsv` says for each value of a dimension
(`life`, `occupation`, `logout` and others) which opcodes it refuses. All dimensions are
asked, and one refusal is enough. A handler does not check them again.

A dimension is a function of the module that knows the state. It gives the original's
number for it. `server/src/features/login/logout.rs`:

```rust
r.dimension("logout", |world, uid| {
    let counts = world.state::<Countdowns>().0.contains_key(&uid);
    if counts { COUNTS_DOWN } else { IN_WORLD }
});
```

A character has one occupation at a time: a trade, a stall, an NPC, a market search. Each
is another module's, so each registers `occupation` with its own values and gives 0 while
the character is not busy with it. Whether somebody else is busy a handler asks with
`world.occupation(uid)`. The state of its body, such as untouchable, is given the same way as
`body` and asked with `world.body_state(uid)`; whoever sees the character is shown it.
Whether it stands, goes or sits is `movement`, which has one module: another feature asks with
`motion` of `server/src/features/movement/api.rs`.

What the client is told depends on the opcode alone (`server/data/msgfilter_antwort.tsv`):
nothing, a code, or what the module says that handles the request
(`r.refusal::<P>(..)`, as in `server/src/features/combat/attack.rs`).

## What a module keeps, and what it does with time

What a module has to remember is a type of its own, registered with `state`. `World` and
`Player` get no field for it. What happens without a request is a function registered with
`timer`; it is called on every step. `server/src/features/login/logout.rs`:

```rust
pub(crate) fn register(r: &mut Registrar) {
    r.state::<Countdowns>();
    r.handle(request, Phases::GAME);
    r.handle(cancel, Phases::GAME);
    r.timer(Stage::Timers, tend);
}

/// The step on which each countdown ends, by the character's uid.
#[derive(Default)]
struct Countdowns(BTreeMap<u32, u64>);
```

- Handlers and timers reach it with `world.state::<Countdowns>()` and
  `world.state_mut::<Countdowns>()`. The type is private, so no other module can.
- A step runs its stages in the order of `Stage` (`server/src/tick.rs`): `Movement`,
  `Combat`, `World`, `Timers`, `Ai`, `Deadlines`. This order is a contract. Between two
  timers of one stage no order is promised.
- Time is counted in steps (`world.steps()`, 30 a second). Keep the step on which something
  is due, not a number to count down.
- A teleport gives a character a new uid, and no uid is given twice. So what is kept by uid
  can outlive the character but never meets another one; `world.session_of(uid)` is then
  `None`. What has to survive a teleport is kept by the character's `id`, as a drop keeps its
  owner.
- What a module has to know about a character it asks with a named function of `World`, such
  as `world.jid(uid)`, and does not read the fields of `Player`. The comment of
  such a function names who uses it.

## What is stored, and when

A module that changes a character has nothing to do for storing it. `server/src/shop.rs`:

```rust
let character = &mut world.player_mut(uid).ok_or(Reason::NotHandled)?.character;
// ...
character.gold -= cost;
character.bag.extend(stacks);
```

When the action ends, the world compares each character it touched with what the store has
of it and writes the rows that differ, all in one transaction (`server/src/persist/`,
[ADR 0018](adrs/adr-0018-persistence.md)). An action is one request's handler, one step with
all its timers, or the end of one session with what `on_leave` does.

- **What belongs together is done in one action.** A trade changes both characters in the
  same handler. Then the store never has one half of it, whenever the server dies.
- An item has a serial number and keeps it wherever it goes: into another slot, to another
  character, into the storage. So it goes as a whole, `Item { slot, ..item }`. A new one is
  made with `Item::new`, and `item.split(slot, count)` takes some off a stack, which are a new
  item too. New items get their numbers when the action ends. The store refuses an item that is
  there twice and a second one in a slot, and then the server ends.
- How far an item is worn down (`Item::wear`) changes through `set_wear` of
  `server/src/durability.rs` alone, which tells the client. What counts a worn item asks
  `is_broken` there first.
- Whoever changes a character's gold tells its client (0x304E) with `tell_gold` of
  `server/src/features/inventory/api.rs`.
- An item that the server gives, such as the reward of a quest, goes into the first free slot of
  the bag with `give` of the same file. It tells the client and writes the item log.
- An item that nobody has when an action ends is not in the store, and a crash loses it. So what
  is only offered stays with its owner until the action that hands it over.
- The storage of the account that plays a character is `world.storage(uid)`, and it is changed
  through `world.storage_mut(uid)`.
- A storage that an NPC opens is a `Stored` of `server/src/features/inventory/api.rs`: the
  account's (`server/src/features/npc/storage.rs`) and a guild's
  (`server/src/features/guild/storage.rs`). Its module says who has it open, how many slots it
  has and which item goes in for which fee. Putting in, taking out, moving and the gold come with
  the trait, with the checks and codes of the original.
- A module whose items lie in something else, such as the bag of a pet, asks `landing`, `in_slot`
  and `rearrange` of the same file where an item lands and what moves.
- What passes from one character to another goes into the item log too, a line for each side,
  in the change set of the action. `inventory::api::hand_over` does it for a deal between two
  characters: it moves items and gold and writes the lines under the original's numbers, which
  the module gives it as a `Deed`. For anything else there are
  `world.log_item(number, (giver, taker), &mut item)` and `world.log_gold`.
- What passes between a character and a guild has one line, with
  `world.log_item_of_guild(number, (uid, guild), &mut item)` or `world.log_gold_of_guild`. Where
  no number of the original is known, the module takes one that it gives to nothing and says so
  (`server/src/features/guild/storage.rs`).
- A module with a log of its own keeps the lines of the running action as its state and hands
  them out in `Persist::changed`, as the jobs do (`server/src/features/jobs/log.rs`).
- A character's place, HP and MP are no reason to write. They go along with the next change
  that is, when the character leaves, and once a minute.
- What a module keeps, such as a party, a countdown or an open question, ends with the process,
  unless the module says otherwise (below).
- A new field of `Character` needs a column (`server/src/persist/tables.rs`) and its place in
  `Character::lasting`, which says whether it is written at once. Reading it back and
  `lasting` do not compile without it; a test writes and reads a character with every field
  set.
- No module can reach the store. What it needs to load it asks with a question that waits
  behind everything written before it, as the login does with `World::load`. The answer is
  an action of its own.

### Tables of a module's own

What a module keeps ends with the process, unless it registers its state with `persist`
instead of `state`:

```rust
r.persist::<Guilds>("guild", &[include_str!("migrations/0001_guilds.sql")]);
```

- The state says how it is read when the server starts (`Persist::load`) and which rows stand
  for what the running action touched, before and now (`Persist::changed`). `Kept<Guild>`, records
  by their numbers, does the second: its `get_mut`, `insert` and `remove` note what they touch,
  and `Record::add_rows` names the rows of one guild, those of its members included. What is
  kept of an item goes by its serial number: `Kept<Pet, u64>`.
- That is all. The rows go into the change set of the action, next to those of the characters. So
  a guild is founded exactly if its founder paid for it.
- The tables, their rows and `Persist` stand in the module's `tables.rs`. It is the only file of a
  module that may read the store, and the ratchet `direkte_store_aufrufe` keeps it so.
- The tables belong to the module. They may refer to the core's (`REFERENCES characters`), and
  the core and the other modules do not know them. The files stand in its folder. One that was
  applied to a database is never edited, or the server does not start on it: a change is a new
  file at the end. `"guild"` is the name the database knows them by, so it stays as well.
- `world.next_number("guild")` numbers the module's own things. No number comes twice.
- Name, model and level of a character are the core's alone. A module that shows characters which
  are not in the game reads them with `tables::read_known` when it is loaded and keeps them in
  memory.
- All items lie in one table of the core, so the store sees one that is in two places, whoever has
  it. A module's record that has items, as a guild does, writes them with `tables::add_items` and
  reads them with `tables::read_items`, under a place of its own (`GUILD_STORAGE`) and its number.
  A new place is a constant beside that one and a migration of the core for the check on
  `items.place`.

`server/src/persist/tests.rs` has a small module of this kind.

### In a test

A test that wants to see the store takes it out of the world with `World::take_store` and
does the orders by hand (`server/src/persist/tests.rs`).

## When the world starts

A module that puts something into the world registers a function with `on_start`. It is
called once, when the world has its NPCs and gate buildings and nobody is in it yet. That is
how the nests get their first monsters (`server/src/features/monster/life.rs`).

## When a character comes or leaves

A module that has something to do for a character that comes into the game registers a
function with `on_enter`. It gets the character's unique id after its client has loaded the
world (0x3012), at the login and after every teleport. The character is in the game by
then, and its client was sent what stands around it and gets what the function sends. A
risen character lives again there (`server/src/features/combat/death.rs`).

Whoever has just come is untouchable: nobody strikes it, and it can neither strike nor cast.
That lasts 6.2 s, in the war for a fortress 11 s, and 15 s in the hall in front of the shrines.
Whoever stands up after its death is untouchable for as long. Nothing but time ends it, and
whoever sees the character is told of both ends (`spare_at_first` of
`server/src/features/combat/death.rs`).

A module that keeps something for a character registers a function with `on_leave`. It gets
the character's unique id while `world.player(uid)` still has the character, and
`world.session_of(uid)` says how it leaves:

| `world.session_of(uid)` | The character | Its client |
|---|---|---|
| its session | teleports: it comes back under another unique id and keeps its `id` | gets what the function sends |
| `None` | is gone: its session has ended | gets nothing any more |

Who loses its client in the game has its session for a while longer. It stands there like
anybody else, and what is sent to it goes nowhere. The one module that says how long registers a
function with `on_hang_up` and closes the session (`server/src/features/login/logout.rs`).

What the function changes of the character is stored with it. A session can also end on
the way into the game, so the function has to take a unique id it does not know. A party
keeps its member through a teleport and loses it with the session
(`server/src/features/party/roster.rs`). The buff of a scroll lasts through both: `on_leave`
notes how long it still runs, and `on_enter` starts it again for the rest
(`server/src/features/buff/scroll.rs`).

`on_interrupt` is for a character that stays but has to drop what it is at with others: it
dies, or its client asks to log out. A trade ends with either, as it does with a leaving
(`server/src/features/exchange/mod.rs`).

`on_stir` is for what lasts only while a character keeps still: it sets out, asks for an action
(0x7074), moves an item (0x7034), or gives or takes a hit. An attack it asks for stirs it at the
request and again at every hit, so the function has to take that nothing is left to end
(`server/src/outfit.rs`).

`on_erase` is for a character that is gone for good, 7 days after its player deleted it in the
lobby. The function gets the character as the store had it; its account is not connected. Rows of
a module that name the character (`REFERENCES characters`) have to go in the function. With one
that is left the store refuses the change set, and the server ends
(`server/src/features/lobby/mod.rs`).

`member_class` says what a character is in a guild, an academy or a party, by its `id`: 0 nothing,
1 a member, 2 who leads it. The lobby shows it in its list for a guild and an academy, and refuses
to delete whoever is in one (`server/src/features/guild/leave.rs`,
`server/src/features/academy/roster.rs`). A party keeps nobody from being deleted. The arena asks
who leads one, as only that character may register it
(`server/src/features/arena/battle/entry.rs`).

A character need not be in the game to be found by its name: `World::character_named` gives its
`id` until it is erased. The lobby goes by it, so that no name is given twice
(`server/src/features/lobby/creation.rs`).

One that is in the game is asked for with `World::player_of` by that `id`, and with
`World::player_named` by its name. Both give its unique id with it. `World::players()` goes through
everybody, so no request and no step does that to find one of them (`server/src/players.rs`).

## When a monster comes up, is hurt or killed, or a character dies

A module that has something to do then registers a function.

- `on_appear`: it gets the unique id of the monster. Whoever sees it was shown it. Who brings one up
  calls `world.appeared(uid)`. That is how everyone hears of a unique monster
  (`server/src/features/monster/unique.rs`).
- `on_kill`: it gets the unique ids of the character whose hit killed it and of the monster.
  The monster is still in the world, and its `hurt_by` says who took how much of its HP. That
  is how EXP is given (`server/src/features/progress/kill.rs`), how the monster drops its loot
  (`server/src/features/loot/drop.rs`) and how the next one of its nest comes
  (`server/src/features/monster/life.rs`). No order is promised between these functions. One
  that needs an order notes the kill and acts at a later stage of the step, as the loot does.
- `on_hurt`: it gets the damage as well, once for all the hits of an attack that the monster
  survives. That is how a monster fights back (`server/src/features/monster/fight.rs`).
- `on_death`: a blow killed the character whose unique id it gets first. Then come the unique id
  of the monster or the character that struck it, and what it died of, as 0x3011 calls it. The
  character is still in the world, and what it was at is over. That is how it may lose something
  from its bag (`server/src/features/loot/loss.rs`), and how a foe of its job gains EXP and
  learns for the job by it (`server/src/features/jobs/rival.rs`).
- `on_companion_death`: a blow killed a companion, or the mount under its rider. It gets the
  unique ids of the character it belonged to and of the monster or the character that struck it.
- `on_earn`: the character whose unique id it gets earned that many skill points with its
  SP-EXP, by a kill or a quest. That is how its guild gets as many
  (`server/src/features/guild/points.rs`).
- `on_unlearn`: a potion took a level of a skill back from the character whose unique id it gets,
  or all of it (`server/src/features/progress/withdraw.rs`). The second number is the id of the
  skill that the character knows no more. That is how the buffs of that skill end
  (`server/src/features/buff/cast.rs`).

Who hunts together counts as one there. The party says who that is, with
`r.hunters(hunters); // fn(&World, uid: u32) -> Option<Vec<u32>>`, and any module asks the world:
`world.hunters(uid)` gives the unique ids of the characters in the game that hunt together with
`uid`, itself among them, and only its own where it hunts alone. Who shares what it picks up is
asked in the same way: `r.sharers(sharers)` and `world.sharers(uid)`
(`server/src/features/loot/pickup.rs`). So is who gains EXP by a monster's death, each with a
factor: `r.gainers(gainers)` and `world.gainers(uid, killer)`
(`server/src/features/progress/kill.rs`). `progress::api::shares(world, monster)` says what part
of the EXP each of them has, for a feature that gives EXP to something of theirs, as
`server/src/features/cos/growth.rs` does to a pet.

Who is an enemy of whom is asked of the world too: `r.foes(cause, foes)` and `world.foes(a, b)`.
Each module that has a strife says who is in it and who is whose enemy there: the war for a fortress
(`server/src/features/siege/war.rs`), the matches of two teams
(`server/src/features/arena/matches/fight.rs`), the capes (`server/src/features/capes/mod.rs`), the
job suits, a thief's against a trader's and a hunter's (`server/src/features/jobs/rival.rs`), and
two guilds at war (`server/src/features/guild/war/fight.rs`). `foes` gives `None` for two that do
not share the strife. Of all that two share only the strongest counts, in this order. The matches
and the capes have the same `cause`, free battle. There the module that registers first counts, so
`arena` stands before `capes` in `server/src/features/mod.rs`. Who is on one side in it is
not attacked, and two whose own strongest strifes differ do not help each other outside of a party
(`world.shuns(a, b)`), as one in a suit and one without. `cause` is what one dies of by the other,
as 0x3011 calls it, and what `on_death` gets.
Whether two enemies may fight where they stand is a matter of the regions of both:
`world.refdata().is_battlefield(region)`. A module that spares an enemy all the same says so with
`r.bars_attack(barred)`, which gives the code the attack is refused with, as the jobs do for a
trader on a safe trade (`server/src/features/jobs/safe_trade.rs`).

A module that keeps a character in the game says so with `r.bars_logout(barred)`, which gives the
code its logout is refused with, as the capes do in a fight. One that keeps it
from a place says so with `r.bars_gate(barred)`: no teleporter sends it to that teleport point
(`server/src/features/jobs/den.rs`). One that keeps it from changing the suit of its job says so
with `r.bars_suit(barred)`, as a party does (`server/src/features/party/mod.rs`). What the user's
data asks of who goes there (`LinkRestriction`: a level, an item, no suit, no transport) comes on
top, and is checked in `server/src/features/travel/teleport.rs`. One that keeps it out of the
matches of two teams says so with `r.bars_match(barred)`, as a cape does, and a war of its guild.

### The structures of a fortress

The heart, a tower or a gate of a fortress is a monster with a `structure`. It has HP and is
struck like one, but it never moves, and it is not dead when its last HP is gone: it stays, and its
state says that it is destroyed. The module that has the structures says so with
`r.structures(barred, struck)` (`server/src/features/siege/`):

- `barred` gives the code a character is refused with that may not strike the structure, `None` if
  it may. It is asked before every basic attack.
- `struck` is called when a hit has taken HP of the structure, with how many, and when one has
  killed a guard.

Players build two of them with an item while there is war (`siege/build.rs`): a guild that holds a
fortress a barricade, one that attacks its command post. A destroyed one is gone, and its place is
free again.

What a war has damaged or destroyed stays so after it (`siege/structures.rs`), until the guild that
holds the fortress has the battle aide in it repair that (`siege/upgrade.rs`, 0x705E). It costs
gold. He also builds a structure up to its next step, for gold and points of the guild, and builds
barricades in peace. When a guild takes the fortress in the war, each structure is one step back
and whole, and when the war ends with a new holder, the first ones stand there again.

Nobody can strike one while there is no war. A war for all fortresses comes when its plan says
(`server/data/fortress_plan.tsv`, every Saturday from 18:00 to 20:00 UTC, or the file that
`OPENROAD_FORTRESS_PLAN` names), for the guilds that have applied for it (0x705E), which they can
do at any time by that plan. The admin command `war <minutes>` begins a war at once, and
`war end` ends it before its time. `applications <on|off>` lets guilds apply, and
`apply <fortress> <uid>` has the guild of a character in the game apply whatever it lacks.

The guild that holds a fortress has the taxes of its town (`siege/taxes.rs`). Its master sets them
from -20 to 20 percent and takes out what came in, at the manager and after the war (Saturday from
20:05 to Sunday 12:00 UTC by the plan, or `taxes <on|off>`). Whoever sells something for gold asks
`World::tax` for what comes on top of a price and brings it in with `World::take_tax`.

The war aide, the smith and the trainer in a fortress work only for the guild that holds it, and
once its master has hired them at the manager (`siege/helpers.rs`). `talk::options_for` says what an
NPC offers a character, and asks `World::serves` for it. The module that has the fortresses
answers with `r.fortress_npcs(percent, income, serves)`.

That guild also opens the cave of the fortress at the manager, twice a day (`siege/cave.rs`). It is a
copy of a world, so `travel::open` and `travel::way_in` do the rest. Whoever of the guild or of its
union goes in pays gold and points of the own guild once for each time that the cave is open.

The manager sells blessings to the same characters (`siege/blessing.rs`): a buff for 30 or 60
minutes, for gold and points of the own guild. Nobody has two. Such a buff lasts like that of a
scroll, through a teleport and a logout. Whoever has one to put on a character asks
`World::may_put_buff` and then `World::put_buff`. The module that has the buffs answers with
`r.lasting_buffs(has, may, put)` (`server/src/features/buff/scroll.rs`).

It posts guards in the fortress too, outside of a war (`siege/guards.rs`). Each is a monster with a
`guard`. It stays over a restart, and in the war it goes for whoever may strike it. What a guild
puts there in the war goes again after a while (`siege/flags.rs`): the monster of a tablet, and a
flag, which takes no skill and helps its guild. A defensive position helps the guild that holds the
fortress. For that help a skill object lies there (`siege/auras.rs`), like the ground buff of a
player, but for one guild only.

Whoever dies in a fortress in the war comes back to its side (`siege/rise.rs`): the guild that holds
it and its union by the gates in it, an attacker around the command post of its guild or else before
the fortress. The module that has the war says so with `r.fortress_war(in_war, comes_back, part)`.
The dead lie for 15 s, and after 180 s they come back by themselves
(`server/src/features/combat/death.rs`).

`part` is what a guild has to do with the war: it holds a fortress or has applied for one. As long
as the war is on, such a guild takes nobody in, loses nobody, keeps its master and stays in its
union or out of one. In peace too it is not disbanded (`server/src/features/guild/`).

In the war nobody in a fortress uses a return scroll, logs out or changes its cape. Whose connection
ends there is at its return point when it comes back. A member of the guild that holds a fortress
goes back to it from anywhere, once in ten minutes (0x705D, `siege/portal.rs`).

Who kills others in the war gets ranks by it (`siege/ranks.rs`), as `siegefortressbattlerank.txt` has
them, and with each the buff of its skill (`r.earned_buffs(skills, earned)`). Its party around it
shares its kills. The ranks and the numbers of all kills and deaths end with the war.

What a war brings is in three tables of the original's server database (`docs/shard-export.md`).
Without them it brings nothing. Whoever has brought down so many towers, gates, hearts, flags,
command posts, guards or characters gets an item or SP-EXP for it at once (`siege/deeds.rs`). It
counts for the character that did the most damage, and its party around it shares in it. When the
war ends, the guild that holds a fortress gets what there is for that one (`siege/reward.rs`): an
item for its master, if that one is in the game, and SP-EXP for everybody of its union in the
fortress.

## What the operator can do

The operator of the server writes a line to the admin socket (`BENCH_ADMIN`), or into the console
if that is `-`, as it has to be on Windows:

```text
notice <text>
say <character> <text key>
festival [<name> <on|off|calendar>]
mission <number> <uid>
scene <uid> <name> <seconds>
berserk <uid> <level>
penalty <account> <login|trade|speech> <minutes> [<reason>]
arena <random|party|guild|job> [now]
flagwar [now]
```

`notice` is read by everyone in the game, as a game master's notice is.

`say` has every NPC and monster of that number in `characterdata` say a text of the players' own
files. Whoever sees one reads it in the chat and over its head, such as the Tiger Girl's
`say 1954 SN_TALK_QNO_RM_OLDWOMAN_6_17`.

`festival` begins and ends what goes on only at some time of the year. Alone it names all festivals
and says which of them go on.

| Name | Days | What it does |
|---|---|---|
| `snow` | 24 December to 1 January | It snows everywhere. `snow on` is short for `festival snow on`. |
| `winter` | 1 December to 29 February | Where it rains, it snows, but not around Alexandria. |
| `fireworks` | 31 December and 1 January | One monster in ten leaves a firework, which its owner can light (right click). |
| `snowmen` | 15 December to 12 January | A snowman comes up in place of every other champion. Any hit takes 1 of his 11 HP. He may leave a snowflake or a pine, and So-Ok has a gift for ten flakes and a pine. |
| `halloween` | 20 October to 3 November | So does a ghost, who falls after 13 hits. He may leave a candy, and So-Ok has a gift for each. Most are bombs: whom one hits in a town has egg, paint, dust or a cobweb all over the screen for two seconds. |

With `calendar` a festival begins and ends by itself on its days, which are those of UTC.
`OPENROAD_FESTIVALS=snow,winter` does that from the start of the server. Without it no festival
begins by itself, as in the original. A module adds one with `r.festival(..)`: a name, its days and
what it does when it begins and when it ends (`server/src/features/sky/mod.rs`).

While `snowmen` goes on, all players have four missions together. The client is told of them (0x34F2).
It tells when one begins, is done or ends. A small window at the top right counts the snowmen, and a mark
at the edge of the screen closes it and opens it again. More experience has a sign next to the buffs.

| Number | What counts | How many it takes | What it brings |
|---|---|---|---|
| 30001 | gifts of So-Ok | 1, and 1 more for each player | half as much EXP and SP-EXP again for everybody, for 30 minutes |
| 30002 | snowmen that fell | 10, and 10 more for each player | the same, along with that of 30001 |
| 30003 | that 30002 was done | 2 | the White Knight |
| 30004 | that 30003 was done | 3 | the Princess |

The two come up near who did the last of it, for the level of that character, and attack nobody of
themselves. Each goes when the next one comes, or with the festival. `mission` ends the wait: the
mission `<number>` is done, as if the character `<uid>` had done the rest (`players` names them).

`scene` has the client of a player play a scene: one of the files in `script/q_script` of the
player's own Media, such as `roc_entrance`. Nobody strikes the character for so many seconds. A
quest does the same with `combat::api::play_scene`.

`berserk` gives the berserk of a player a level from 1 to 6, as the quests of the Hwan chain do, or
takes it away with 0.

`penalty` keeps an account from logging in, from trading or from speaking for a while:

- It counts at once, and 0 minutes end it. Who may not log in is thrown out too, and the gateway
  tells its client the reason and the end (0xA102).
- What a penalty bars stands in `server/src/features/penalty/mod.rs` alone. The features behind it
  know nothing of it: `r.bars_request::<P>(barred)` has a module asked right before the handler of
  the request `P`. What it gives is sent instead (0x3405), with the answer that the client waits
  for. A request that lets a player speak to others or pass goods on gets a line there.
- `world.silenced(uid)` is for words that come along with something else. The stall opens with a
  title of the server's then (`server/src/features/stall/owner.rs`).
- The sentences lie in the table `sentences` and outlast the process.

`arena` opens a round of that kind of the Battle Arena outside its hours, and `flagwar` one of
Capture the Flag. With `now` the round that is open takes no more players, and its teams come in a
minute later.

## The sale of the special goods

The goods 3-3-8-2, fifteen of them, are sold only in the periods of the day that
`server/data/special_goods_sale.tsv` lists: each has a start in UTC and a length in seconds. A
period is only announced for its first 30 minutes, and then the goods are on sale until it ends. Who
bought some waits ten minutes from the end of its talk for more, and its client is told for how
many seconds (0x320C), also as it comes into the game in the lock. Everybody in the game is told when
a period begins, when the goods are on sale and when it is over (0x300C). Five of the traders ask for
a quest to be done first, for every good they take or give (`server/src/features/npc/special.rs`).

- The quest module says whether a quest is still to do: `r.quest_to_do(to_do)`, a function from the
  character and the code name of the quest to a bool, true for a quest that the module gives and
  the character did not finish. Of several modules one is enough. A quest that none gives holds
  nobody up. None of the five is given yet, so these traders deal with everybody.
- The lock is kept in memory. A restart of the server ends it.

## The war for the shrines of Egypt

`server/data/shrine_openings.tsv` lists the periods of the day in which the shrines open. They work
like those of the sale above: 30 minutes of notice, then a shrine is open until the period ends.
`server/src/timetable.rs` reads both tables. It is there for whatever else comes round every day.

- Two shrines are open for one side of the job guilds: the traders and the hunters, or the thieves.
  It is the side that earned more points for the shrine since it opened last. If both have as many,
  the shrine is open for all. Then both begin with none again. The third shrine is always open for
  all.
- Everybody in the game is told when a shrine opens and for whom, and when it closes (0x300C).
  Whoever is in the hall in front of them, the world `INS_TEMPLE_DEFAULT`, is also told 30, 10 and
  5 minutes before one opens.
- A member of a job guild that was at level 105 sees how both sides stand (0x74DF), at a master of
  its own side, or with a sign on its screen (0x34E1). The sign is there in the hall and the
  shrines, and wherever the character is as long as it has a quest that brings points.
- The table `shrines` keeps the points, and whom the last opening was for. When the server starts,
  what opened in the meantime is decided at once.
- A shrine open is two temples, or one: copies of the worlds `INS_TEMPLE_ANUB` and `_ISIS`, of
  `INS_TEMPLE_HARO`, and of `INS_TEMPLE_SELK` and `_NEIT`, which are up for as long as it is open.
  In the hall a gate (`INS_TEMPLE_TELEPORT`) stands for each, and one stands in each copy that
  leads back. Where they stand and lead is in the settings of the worlds (`ENTER_GATE_*` and
  `LEAVE_GATE_*` of `gameworldconfigdata.txt`, read in `server/src/gameworld.rs`). Who may go
  through the gates into a temple is the side that the shrine is open for, as everybody may go
  out, and another is refused with 0x1C2F. A server that starts in the middle of an opening puts
  its temples up again. The monsters in them are those of the nests of their worlds, which the
  server has only with `refgame_world.tsv` (`docs/shard-export.md`). It is all in
  `server/src/features/jobs/shrines/worlds.rs`, with the gates built on `r.passage` (see above).
- The way into the hall is the link of the user's data from a gate in the desert, one for the
  traders and the hunters and one for the thieves, with its level of 105 and its ban on a
  transport. On top, the hall asks for a job suit, the one of the gate's side, no mount and no
  cape (0x1C2E, 0x1C30, 0x1C2B, 0x1C2F), and it takes nobody of a side that is 70 of each 100 of
  those in the hall and the temples, once they are 30 (0x1C2D). A gate in the desert tells whoever
  selects it how many of each side are there, in the two numbers that its client reads first
  (`server/src/features/jobs/shrines/hall.rs`, with `r.bars_gate` and `r.greeting`).
- Whoever leaves the game in a temple comes back in the desert, by the gate of the side of its job.
  In the hall that is so for who has no suit on. The original looks at it only when the character
  comes back: if its temple is still open, it is in there again, and it is not in the hall if its
  side is too many there.
- In the temple of Haroeris stands its boss, `MOB_SD_HAROERIS`, once for each opening. When it
  dies, a copy of `INS_TEMPLE_SETH` opens, with a gate to it in the temple of Haroeris
  (`INS_TEMPLE_SETH_TELEPORT`) for everybody, and one in it that leads back to the hall. The
  gate tells whoever selects it how many are in the copy and how many may be, in the two numbers
  that its client reads first. The copy ends with the opening, as the others do.
- Thirty of the quests of the job guilds bring points for the shrine of Anubis or that of Haroeris.
  What one earns goes to the side of the suit that its character wears: `credit` adds it to the
  points of the shrine for the traders and the hunters, or for the thieves. The character is told
  what it earned (0x304E, kind 16, which its client shows as a message). The others are not told,
  as their clients ask for the points by themselves. The shrine of Selkis has none, as nobody
  fights for it.
- The quest module and the war hear of each other through the registrar only.
  `r.on_shrine_points(credit)` gets the points of a quest that is paid,
  `r.on_shrine_quest(show_sign)` is called when a character took such a quest or has it no more,
  and `r.shrine_quest(has)` says whether it has one. Who has one cannot leave its guild (0x482E).

## The Battle Arena and Capture the Flag

In both games two teams meet in a copy of a world of their own. They are one feature with three
parts, `server/src/features/arena/`:

- `battle/` is the Battle Arena. `server/data/arena_rounds.tsv` says when a round of each kind
  opens every day, in UTC. The teams are drawn by lot, or they are two parties, two guilds, or the
  two sides of the jobs. Players register at the Arena Manager (`entry.rs`). Then the teams are
  made up of characters of about the same level (`teams.rs`), and each two of them have an arena
  (`game.rs`). There are two games. In one they get points for monsters and for each other. In the
  other a flag on a flagpole of a team is a thousand points, and a foe that fell is one. At the end
  there are Arena Coins (`reward.rs`).
- `flag_war/` is Capture the Flag, every two hours and from level 20 on. The team wins whose
  flagpole has the flag at the end.
- `matches/` is what both have in common: who is in a match and in which team, who is a foe of whom
  there, and where those who fell come back (`fight.rs`). The flags are there too: the flagpoles,
  who carries a flag, and the one on the ground (`flags.rs`). It knows nothing of rounds or rewards.
  Where the flagpoles stand is in `flag_war/game.rs` for Capture the Flag, and for the Battle Arena
  in the user's `refgameworldnpc.tsv` (`server/src/arena.rs`).

A game of two teams more has its own rounds and `Rules`, and uses three functions of `matches`:
`open` takes a copy of the world for the two teams, `gather` brings them there, and `close` sends
everybody back to where it was.

What the arena has to know of the other features they say through the registrar:

- `r.bars_match(barred)` keeps a character out of a match as long as it is at something else that
  is a fight: it wears a cape (`server/src/features/capes/mod.rs`), or its guild is at war
  (`server/src/features/guild/war/mod.rs`). It hears that it is busy.
- `r.on_draft(hook)` is called before a character comes into a match in a team that was drawn. That
  is how it leaves its party (`server/src/features/party/leave.rs`).
- The buff of who carries a flag is one of `r.earned_buffs(skills, earned)`. That is looked at once
  a second, so the buff comes and goes up to a second after the flag.

What who is in a match may not do meanwhile stands in `bars.rs`: the registrar asks there
before the handler of such a request (`r.bars_request`). `refdata.is_arena(layer)` says whether a
place is in the Battle Arena. Only what a flag forbids stands in `flags.rs`: who carries one
neither attacks nor casts, and who takes or places one does nothing else. The latter is a
dimension of its state (`flagpole`).

Nothing of a round is stored. A restart of the server ends the matches, and who was in one is back
where it came from. The worlds are those of the user's data (`docs/shard-export.md`). Without them
no round opens.

## Items for a quest or an event

An item with the TypeIDs 3, 3, 9 is for one character. A party does not share it, and nobody can
pick it up unless a module says so. A module that asks for such items registers three functions:

```rust
r.drops(drops);       // fn(&mut World, killer: u32, monster: u32) -> Vec<(u32, Item)>
r.wants(wants);       // fn(&World, uid: u32, ref_id: u32) -> bool
r.on_items(on_items); // fn(&mut World, uid: u32, ref_id: u32, more: i32)
```

- `drops` gives what falls from a killed monster besides its loot, each item with the unique id of
  the character it is kept for (`server/src/features/loot/drop.rs`).
- `wants` says whether the character needs one more of an item. Otherwise its client is told so
  (0x1874) when it clicks the item, and the item stays (`server/src/features/loot/pickup.rs`).
- `on_items` is called when the character has more or fewer of an item in its bag, before its
  client is told of the item: it picked it up, sold it, bought it back, or moved it into its
  storage or out of it. So a quest can count what the bag holds and need not keep a number.

## How others see a character

When a character comes into the sight of a client, the client is sent its record (0x3015).
`server/src/sight.rs` writes what every character has. A module that knows more of it, such
as its guild or its stall, fills that in:

```rust
r.look(look); // fn(&World, uid: u32, &mut SpawnedEntity)
```

- Each module fills in fields of its own; no order is promised between them.
- It is called for whoever comes near later. A client that sees the character already hears
  of a change from the module's own packets.
- `sight::shown_name(world, uid)` is the name in that record, which the others read over the
  character's head: in the suit of a job its alias. A list that names a character it does not
  want to give away takes this one, as that of a party does.

A companion has such a record too, and `r.companion_look(look)` is asked of its unique id. So
the potion of growth puts its skill among the buffs of the pet it works on. For a monster it is
`r.monster_look(look)`, by which the buffs it has from its own kind are shown.

An item has such a record too, wherever a client is shown it: in the bag, the storage, an
exchange, a stall or the hand of who picks it up. `server/src/held.rs` writes what the store
keeps of every item. A module that keeps more of one, such as the companion behind a summoner,
fills that in:

```rust
r.item_look(look); // fn(&World, &Item, &mut InventoryItem)
```

- The item's `serial` tells it from every other one, also when it changes hands.

### As whom it goes about

A rogue goes about as a monster or as another character, and a warlock as somebody whom every
client makes up by itself (`server/src/features/buff/disguise.rs`). Only the looks are somebody
else's: whom it fights, who may strike it and what it earns go by the character it is. The core
has three calls for it (`Registrar::disguise`):

- `world.disguise(uid)` says that it goes about as somebody else, and whether as a monster.
- `world.goes_as(uid)` names the model of that monster. Then the character has the speed and the
  blow of that one, and casts no skill.
- `world.unmask(uid)` makes it itself again.

What an essence does is registered with `r.item_spent(kind, may, used)`: one of it is used up, and
the functions get the item itself, which remembers of which monster it was made (`Item::mask`).

### Its guild

A module that is not the guilds' own asks `world.guild_of(uid)` for the number of a character's
guild and `world.known_guild(number)` for what others know of one: its name, its master, its
union, its members and the crests of both (`Registrar::guilds`). The fortresses do, which keep the
number of the guild that holds each (`server/src/features/siege/`). The post that a member has in
the war for one is kept by the guild, and `world.set_siege_post(guild, character, post)` changes
it. `world.spend_guild_points(guild, uid, points, reason)` takes points of the guild, and its
history says who has spent them for what. The admin command `fortress <id> <uid>` gives a fortress
to the guild of a character in the game, with its first structures, all whole, and all clients are
told (0x385F).

## What a character's own client is told of it

On its way into the world, at the login and after every teleport, the client of a character is
sent its record (0x3013). `server/src/features/travel/loading.rs` writes what is stored with the
character. A module that keeps more of it, such as whose whispers it does not hear, puts that in.
`server/src/features/chat/blocked.rs`:

```rust
r.record(
    |record| Some(&mut record.extras.as_mut()?.blocked_whispers),
    names, // fn(&World, &Character) -> Vec<String>
);
```

- The first function names the field, the second gives what goes there. So each module fills in
  its own field and no other. The field may be anywhere in the record.
- The character is not in the world yet, so it has no unique id.

## What a character can talk about with an NPC

An NPC that has something to say to a character offers it a talk, option 02 of its selection
(0xB045), and lists its topics in one menu (0x30D4). A module gives the topics it has:

```rust
r.topics(topics); // fn(&World, uid: u32, npc: u32) -> Vec<Entry>, with crate::talk::Entry
```

- `Entry::new(text, then, about)` is a line of the menu: the key of its text, and the function
  that is called when the character chooses it, `then(world, uid, about)`. `about` is a number
  for the module, such as that of a quest.
- `then` goes on with `talk::say(world, uid, text, entries)`, the next text with its own
  entries, or ends the talk with `talk::dismiss(world, uid)`.
- `server/src/talk.rs` sends the menus, keeps what can be chosen and forgets it when the talk
  ends. A module keeps nothing for that.
- The topics of all modules stand in the same menu. A shop, a warehouse or a guild is no topic:
  it has an option of its own.

What else a character hears as it selects an NPC, and what comes of leaving it:

```rust
r.greeting(greeting); // fn(&World, uid: u32, npc: u32) -> Vec<u8>
r.on_talk_end(on_talk_end); // fn(&mut World, uid: u32, npc: u32)
r.on_npcs(on_npcs); // fn(&mut World, uid: u32)
```

- The bytes of all modules end the answer to the selection.
- `on_talk_end` is called when a talk ends, or the time at a menu such as a store, and before
  the character hears of it. Who only selected the NPC did neither.
- `on_npcs` is called when the client of a character was just shown an NPC, as it came into the
  game or near to one (`server/src/features/quest/marks.rs`).

## Which quests there are

What a quest asks and gives stands in the user's own files. `server/src/quests/read.rs` reads it,
and `server/src/features/quest/` plays every quest by the same rules: no quest has code of its own.
A line of its journal is a `Task`: kills of monsters or of characters, pieces of what monsters drop
or of what the use of an item gives, a monster to catch, a visit to an NPC, a trial, or a collection
of talismans.

To give another quest that asks for one of these:

1. Add its code name to `server/data/quests.tsv`, with `-` in the other columns. Its NPC and its
   items go by that name, or the NPC by its own name in the text. The description names the
   monsters. If it names none, the quest sends to the other NPC that the description names, and that
   one pays for it. The items of the quest are then what the first one hands over for it.
2. If it sends to several, or back, add a row for each visit to `server/data/quest_visits.tsv`: what
   the NPC takes and gives, and the numbers of what it says. If it sends into a world of its own,
   add a row to `server/data/quest_trials.tsv`: who fights there, where and for how long. If the
   character has to use an item for it, add a row to `server/data/quest_tools.tsv`: who has that
   item, where it works and what comes of it.
3. Run the test `the_users_quests_can_be_given` with the user's files (`OPENROAD_TEXTDATA_DIR`,
   `--ignored`). It fails if the texts leave something open, such as which monsters count, or if
   what they name is not in the world. It also fails if the quest follows one that is not in the
   list. The server does not start with such a quest, either.
4. Read what the NPCs say in the user's files. The server goes by the number of these texts, so the
   usual number of them in another order needs an entry. A list has the usual ten texts, or thirteen
   (see below).
5. Fill the column of whatever the texts have wrong. The head of each file says how.
6. Play the quest from its offer to its reward.

Only what a character did for a quest is stored: its kills, to whom it went, and the minutes that it
has left. How far a quest is follows from that and from the items in the bag (`Journal::counts` in
`journal.rs`), so there is no second place that could disagree. `news.rs` has what the client is
told when that changes, and `matter` in `talk.rs` says what an NPC has to do with a quest of a
character: the topic of its talk and what it says follow from it.

A kill counts for the character whose last hit it was (`hunt.rs`). Whether it was an ordinary
monster, a champion or a giant matters only where the list tells them apart. Without the tables of
[shard-export.md](shard-export.md) no champion comes up, and such a quest is not given. What a quest
asks for falls from its monsters (`gather.rs`), for the same character and only as long as it needs
more. `server/data/quest_drops.tsv` says how often, where the number of the original is known. For
the others it is our own choice (`CHANCE`). A monster drops one thing for a quest at most, unless
that list says otherwise. The NPC takes every piece of it before it pays.

The quests of the job guilds hunt in the shrines of Egypt. Where a line asks for any monster of a
shrine, it means those that the user's data puts there (`gameworld::SHRINES`). Where it names members
of the guilds instead, the quest is for kills of characters: a dead one counts by the suit it
wears and by its level, in the shrines and in the hall in front of them, whatever job who killed it
has (`slain` in `hunt.rs`). The regions are our choice, since the original has them in its scripts.
All of them but the visits also bring points for a shrine (`shrine_points` of the `Quest`). What
becomes of these is told above, with the war for the shrines.

The user's files name the level from which on an NPC gives a quest (column 14 of
`questcontentsdata.txt`). Where they do not, it is ten levels below that of the quest (`EARLY` in
`read.rs`). For some `server/data/quest_takers.tsv` has another level, a country that the character
has to be from, or the job whose suit it has to wear. The guild that the character is in does not
matter, and it may take the suit off once it has the quest. Nobody gets one who has 33 already
(`MOST` in `journal.rs`).

What an NPC has to do with the quests of a character stands over its head in the client (0x30D6,
0x30D7): it pays for one, gives one or is to be seen for one, waits for one to be done, or has one
that is still too hard. `marks.rs` works the mark out from `matter`, one for each NPC, and sends what
changed at the end of a step. Whatever changes what `matter` says of a character calls
`marks::look_again`. The maps of the client show the NPCs that the journal names for the quest which
the player has selected (`target_npcs` in `journal::record`).

An NPC that a quest sends to has nothing to say without what it is to be brought (`visit.rs`). What
it takes makes room in the bag for what it gives. Whoever has too little room keeps all of it and
can come back. With a quest that sends to several, in any order, the last one can say something else
than the others (`Visit::last`), and so can each of them to one who was with all (`Visit::after`).

A quest can send to an NPC and ask for kills besides. Four special traders give such a quest
(`QNO_TRADE_*`): the trader hands over a box with it, a second NPC takes the box and gives a receipt,
and the character kills 20 monsters. Then it goes back to the trader, who pays in transport animals
and in nothing else. Only who wears the suit of a trader gets one, from the level that
`quest_takers.tsv` names. A special trader sells his goods to who has done his quest
(`features/npc/special.rs`). `NPC_AM_SPECIAL` has no such quest in the user's data, so he sells to
everybody.

An NPC says what is left of such a quest: one text while the visit and the kills are, another while
only the kills are, and another while only the visit is (`Text::RunningHunt`, `Text::RunningWay`).
Where the bag is too full for what the NPC hands over with the quest, he says `Text::NoRoomParcel`,
and not the words for the reward (`Text::NoRoom`). These three texts come after the usual ten in the
list of `quests.tsv`. A list of ten has none of them, and the NPC says the same as always.

For a trial (`trial.rs`) the NPC sends the character into a copy of a world, where a strong monster
comes up and others help it. The world has the code name of the quest with `INS_` before it. The
clock starts when the client has loaded the copy. The trial is passed when the strong monster is
dead, or when the character still lives when the time is up. Where nobody fights, the client plays a
scene, and the trial is passed when it is over. Whoever dies there can ask the NPC again. Without
the tables of the worlds ([shard-export.md](shard-export.md)) such a quest is not given.

Such a trial can be for a party (`party.rs`, `server/data/quest_parties.tsv`). Its leader uses a key at
one of the places for it and goes there at once, and the clients of the others near it ask whether
they come along (0x3080, kind 7). The foe and the characters speak before they fight. When the foe is
dead, all who are there have passed, and the copy closes a minute later. Who leaves the party has to
go after five seconds.

Where the list has no key, the NPC sends the party there when its leader has spoken with it. To who
is alone, does not lead the party or has goods for another town with it, the NPC says why not. Some
have an answer for a leader that would rather not go (`enter` in `quest_trials.tsv`).

Several foes can come there one after the other: the quest has a row for each of them in
`quest_trials.tsv` and in `quest_parties.tsv`, in their order. The next one comes in the same copy, or
in another world. All who still live go there a minute after the last one died, and the dead come
back to where the living are. The quest is done when the last foe is dead. In the same copy one time
can be for all of them: whose row has none (`lasts`) gets what the ones before it left.

Somebody can go with the character through a trial (`trial/escort.rs`,
`server/data/quest_escorts.tsv`). It is a companion of the character, which follows it and can die.
The trial is passed when they are where the way ends, and what the companion says there is over.
Without the companion the trial is lost.

A trial can lead into the next one (`then` in `quest_trials.tsv`): the character gets what the first
one pays, takes the second and goes into another copy at once. Such a quest is only there, so no NPC
offers it. Who leaves the copy before the end gives it up, and can ask for the first one again.

For some trials the NPC hands over snares. Who steps into one there is not caught: it stands still
for a while (`stands` in `quest_trials.tsv`), and the snare is gone.

If the strong monster is a ghost (`calm` in `quest_trials.tsv`), the character has to kill it in
Berserk. It has something else then instead of what the NPC handed over with the quest. Who kills it
without Berserk, or still waits when the time is up, can ask the NPC again. The client plays a scene
until the ghost comes up (0x3CA2), and nobody strikes the character meanwhile.

The items that a quest pays in can have blue values, and the character can get only those for its own
country (`server/data/quest_gifts.tsv`).

A quest can give the berserk of the character a level (column 16 of its row in `refqusetreward.txt`).
The quests know nothing of what that does: a module that wants to hear of it asks for it
(`r.on_berserk_level`), as with the points for a shrine. `features/berserk/level.rs` keeps it, tells
everyone who sees the character (0x30DF) and takes something off each hit on it while it is in
berserk. Two of a party that shares its EXP and its items hit harder still while they are close to
each other, both in berserk and both with a level (`features/berserk/united.rs`).

The Pharaoh's tombs open one after the other (`tombs.rs`): the first from level 100 on, the first two
or all three for who finished a certain quest. The gate to them tells the client how many are open
(`r.greeting`), and the client greys the other ways out. The server sends nobody into a tomb that is
not open, either (`r.bars_gate`).

Some pieces come only of a tool (`tools.rs`): an item that monsters drop or that the NPC hands over
with the quest, and that the character uses. It gives a piece, at once or after a time that the
client shows as a bar (0x30DA) and the player can stop (0x70DB), or it calls the monsters that have
the piece. Some work on a monster that the character has selected, and not at a place. The player
reads why it cannot be used: at another place, on another monster, or with all the pieces in the
bag. The tool is gone when it is used, unless the NPC hands it over only once.

A tool can be a snare (`snare.rs`): its skill names the monsters that it is for (`qest`). It lies
where the character stood until one of these steps into it that fights nobody else. Only then it
gives a piece, something else or nothing, and the monster is gone if it gave something (0x330F).
The snare is gone in any case, and also when its time is up or the character is too far from it. It
cannot lie in the reach of another one or near a monster.

A tool can also get the character another one (`Goal::first`): the scissors of the witch cut a golden
apple, and that calls the monster with the piece. At each place a tool can be for something else, it
can need other things that are gone then, too, and a monster that it called can have a piece for
everybody in the party who is near.

Some quests want a monster alive (`catch.rs`, `server/data/quest_catches.tsv`). The NPC hands over
traps, and the character throws one at the monster that it has selected. The trap is gone then,
whether it holds or not (0x30DC). A caught monster follows the character, which has some minutes to
bring it to the NPC. When the time is up, or one of the two dies, it is gone, and the character can
catch another. It does not come along to another place. Who has no traps left gets new ones, with
some quests only once a day of the world.

Some quests want a collection of talismans to be complete in the collection book, and their line
names it, such as that of the Burning Abyss. The book alone keeps what is in it. The quest asks the
module of the book (`r.collections`) and hears of a collection that is complete (`r.on_collected`).
A character that has it already is done with the quest as soon as it takes it.

In a party that shares its EXP and its items, the members near the killer take turns, for each quest
on its own (`turns.rs`). A turn is over once a kill counted or a piece fell. Who needs nothing more
is passed over. With other quests, such as those of the Forgotten World, a kill counts for everyone
near who has the quest, and each of them has a chance of its own for a piece (`Quest::share`,
`server/data/quest_shares.tsv`). Some quests are only for such a party: their NPC says so
(`Text::Alone`), or the kills count in no other.

An NPC pays for a quest once each time it is done (`reward.rs`). Items take slots of
their own in the bag. If it has too few free slots for all of them, the NPC says so and pays
nothing, and the character can come back later. With some quests the character chooses one of the
items, and gets nothing without a choice.

Some NPCs trade: they have a quest only for who has one of the pieces already (an item in `after`),
take as many of them as the quest asks for and pay for them. The pieces are the character's own, so
whatever it has more of them stays in the bag, and all of them do when it gives the quest up
(`Quest::trades`).

What an NPC hands over with a hunt can become the proof of it, as soon as nothing is left to hunt
(`Quest::proof`, line 0 in `quest_tools.tsv`).

A character can give up a quest (`abandon.rs`). What it did for it is forgotten, and what it has for
it goes out of the bag.

How often a character can do a quest stands in its description, or else in a line of its own
(`Quest::times`). The server keeps how often it was done and sends both with every record of the
quest. Some NPCs offer a quest with other words to a character who has done it before.

Many quests of the Forgotten World can be done again and again, but only once a day
(`Quest::is_daily`). The server keeps the day on which each was last done, a day of the calendar in
UTC. Until the next one the NPC says that it is enough for today (`Text::Today`). Who gives such a
quest up can take it again at once.

Some quests come after others (`Quest::after`). An NPC offers one of them as soon as the character
has done every quest before it. Such a quest can ask for more of what the one before it asked for:
then it has no item of its own. Where the user's files are wrong about what comes before,
`quest_takers.tsv` has it (`after`), also how often one has to be done, that one of several is
enough, or that one has to be closed. Who gives up some of the last quests of a chain has to do those
before them again (`Quest::reopens`), and a chain can start over once its last quest is paid
(`Quest::starts_over`).

The player can answer some offers with more than yes and no. `server/data/quest_answers.tsv` has
what the character says, what the NPC says to that, and which quest it closes to the character. If
that is the one offered, the answer is a no. With any other it is a yes, and of two ways that a
chain can go the character has chosen one. A quest that is closed counts as given up.

Some quests are there only for another: as long as that one runs, or until it is done, or for who has
a certain item (`~`, `<` and an item in `after`). An NPC can hand over once more what it paid for such
a quest, once a day of the world (`refill.rs`, `server/data/quest_refills.tsv`).

One quest is a game in the talk with its NPC (`bet.rs`, `server/data/quest_bets.tsv`). The character
treats it to drinks, and each time it can take another amount. When it has had just that much, it
trades what it guards, for an item or for gold. With a drink too many or a question too early the game
is lost, and with it what the NPC drank. A game lasts as long as the talk.

For some quests a character has only so many minutes (`hours.rs`, `server/data/quest_times.tsv`).
They pass while it is in the world, and its client is told every ten how many are left (0x30D5).
Then the quest goes like one that the character gave up, and the player reads why. With one quest
the time starts with the piece that it asks for, which is worth nothing when it is over. Who has
such a piece must walk: no gate building, return scroll or call takes the character away, only a
ferryman does. The quest module says so (`r.must_walk`), and others ask `world.must_walk(uid)`.

The same list has the quests that are given only by day or only by night, by the clock of the world,
and only to so many characters each time. Who gives one up leaves its place to another. The places
are not stored: they are all free when the server starts.

## What a character rides

`world.mount(uid)` is what a character sits on (`server/src/mount.rs`): an entity of its own
for the clients, with a unique id, a model and HP. It has no place, because it is always
where its rider is.

- Whoever is shown the rider is shown the mount first, and both are taken back together.
- In the saddle the mount walks. A frame about a character's way or its speed names
  `world.mover(uid)`: the mount, or the character itself.
- `movement::api::mount` puts a character into the saddle of a new mount, and `dismount` out
  of it: the mount is gone then. `go` and `face` move the mount for its rider. When all this
  happens is up to a feature, for the horse `server/src/features/cos/`.
- A mount can also stay when its rider gets off, as a transport does
  (`server/src/features/cos/transport.rs`). `movement::api::get_off` lets the character out of
  the saddle, and `world.unsaddle(uid, companion)` puts the mount beside it, on its own legs and
  under the same unique id. `world.saddle(uid)` and `movement::api::get_on` are the way back.
- A monster's blow at a rider hits the mount (`server/src/features/combat/blow.rs`). A mount
  without HP is gone. `movement::api::tell_mount_hp` tells the rider what is left.
- `world.cargo(uid)` is the bag of a character's transport, ridden or not. Its `scale` says how
  much the trade goods in it count for that character, and `stage()` makes 0 to 5 of that.
  `has_special_goods(refdata)` says whether goods of the special sale are among them.

Who has trade goods on a transport is robbed (`server/src/features/monster/raid.rs`). Robbers
are monsters with a side (`MonsterRef::side`), and `outfit::is_robbed_by` is the one rule for
whom they go for and who may strike them. Special goods bring more of them, and no safe trade
goes with them (`server/src/features/jobs/safe_trade.rs`).

## What runs beside a character

`server/src/companion.rs` keeps what belongs to a character and gets about on its own legs, such
as a pet: the original's COS that nobody rides. It has a unique id, a place and a way, and
clients see it as they see a monster.

- `world.add_companion(Companion { .. })` puts one into the world, and `remove_companion` takes
  it out. Whoever sees the place is told.
- `world.send_companion(uid, goal, speed)` lets it run to a place, or up to the first wall on
  the way. `bring_companion` puts it somewhere at once.
- Who calls it, where it goes and what it does is up to a feature, for the pets
  `server/src/features/cos/`. What outlasts it, such as its name, is that feature's as well.
- `Companion::task` says what it is about. It follows its owner, goes for an item on the ground,
  fights a monster or a foe, or lies there dead. A module that moves one looks at this first, and only acts
  on its own task: `server/src/features/cos/follow.rs` on the first,
  `server/src/features/loot/fetch.rs` on the second, `server/src/features/cos/battle.rs` on the
  last two. Before `Companion::rests_until` it does not go after its owner again.
- One that fights hits and is hit as a monster is, by `combat::api::strike`. What it hits and
  kills counts for its owner, but the monster goes after the companion. Nothing goes for one
  before `Companion::spared_until`.
- The foes of its owner may strike it as they may strike him, but nobody strikes a grab pet
  (`server/src/features/combat/target.rs`). A client tells whose foe a transport is by the job in
  its record, which is there while its owner wears the suit.
- `r.companion_bag(stow)` says how something gets into the bag of one, and
  `world.stow_in_companion(uid, item)` puts it there. That is how the loot fills the bag of a
  pet without knowing the pets. The item needs its serial number before (`world.number(&mut item)`).
- `r.cargo(of, of_mut)` says what a transport pet carries. `world.cargo(uid)` shows the bag of the
  one that the character `uid` has in the game, with how much it holds and whether the pet is near
  enough to its owner. `world.cargo_mut(uid)` gives what lies in it, to change it. That is how the
  traders buy and sell goods (`server/src/features/npc/trade.rs`), how goods get up from the ground
  (`server/src/features/loot/goods.rs`), and how a gate or a scroll knows that somebody has a
  transport out, all without knowing the pets.
- `Item::bought_by` is the character that bought a good. It decides who may pick the good up and
  who may sell it to a trader, and what two characters bought does not become one stack
  (`Item::stacks_with`). Only the fence in the den of the thieves (`placed::ROBBED_GOODS`) takes
  it from anybody. A client reads there the alias that character has now.
- `placed::lay(world, what, dropper, from, jid)` lets something fall to the ground near a place,
  for the player `jid` first or for anybody. The loot does so with what a monster leaves, and the
  transports with their goods.
- `Companion::summoner` is the serial number of the item that called it. As long as it is out,
  its owner cannot part with that item. So whoever takes an item from a character for good asks
  `world.is_out(&item)` first, as the exchange, the stall, the storage and the NPC do that buys.
- The soldiers of a guild are companions of the kind `Fellow`
  (`server/src/features/cos/mercenary.rs`). The master reads a scroll, and `r.mercenaries(allowed)`
  is how its guild says how many may come (`server/src/features/guild/soldiers.rs`). They stay as
  long as the scroll says, and no more may be called for 20 minutes after the call. Both outlast
  a restart, in the table `cos_squads`. They strike the foe in their sight by the rules of the
  pets, and `world.is_mercenary(uid)` is the one question by which a monster leaves them alone.

## The ground and its walls

`world.refdata().ground` is the land with its walls and the objects on it
(`server/src/ground.rs`). The rules are those the client walks by, the crate `sro_nav`.
`ground.way(from, to)` says how high the end of a straight way is, or where the way stops
before a wall. A monster or a character asks once, when it sets out: who sees it is told where
it wants to go (0xB021) and, if a wall stops it, where it stands then (0xB023). On its way, its
position has the height of a straight line. `ground.place(walk, at)` puts it on the ground, for
a frame or before it takes another way.

A dungeon is a region of its own, 0x8000 and its number, with coordinates from its middle out.
It has no land, only rooms: objects that one walks on, as on a bridge. A way there leads from
room to room and stops where none is. In world coordinates (`server/src/walk.rs`) a dungeon lies
beyond the land, so distances and headings are the same there as anywhere.

Everywhere one sees the square of 320 units one is in and the eight around it, in a dungeon on
every floor. How many squares it is in each direction is `RING` in `server/src/sight.rs`.

Whoever comes into the world is put on the ground nearest to its height (`ground.nearest(at)` in
`server/src/features/travel/loading.rs`): the places of the user's data are not all on it. Where
a teleporter brings everyone, and where a new character starts, it stands up to 30 units away
from the place, or on it if there is a wall between (`around` in the same file).

Some pieces of the ground have a name in the user's data: the gates one walks through, and
places in the fortresses. `on_zone` gets the unique id of a character that walked into one, and
the name. That is how a gate takes it on (`server/src/features/travel/gates.rs`).

A character sees what it could walk straight up to. An attack on anything else is refused
(0xB070 `02 10 30`, `sees` in `server/src/features/combat/attack.rs`). A monster strikes through
a wall, as in the original.

A skill may bring who casts it to another place (`AttackSkill::leaps`): to one on the ground that
the client asks for, or up to the target it charges at. `end` in
`server/src/features/combat/leap.rs` says where that is: no further than the skill reaches, and
before the first wall or shut gate on the way. A charge hits before it brings anyone there. So it
is told in one frame, and what follows from the hit comes after the new place.

A dungeon may have floors above each other. Nobody goes for, hits or picks up what is on
another one than its own (`on_one_floor` in `server/src/walk.rs`). Everybody is still shown it.
A monster lets go of a target that got there, unless its straight way leads after it, as on a
ramp (`gets_to` in `server/src/features/monster/fight.rs`).

The server reads the ground at its start from the user's `Data.pk2`, for the regions in
`refregion.txt`: nobody gets into another one. It finds the archive and its key as the client
does, in `SRO_PK2_PATH`, `SRO_PK2_KEY` and `SRO_PK2_SALT`. Without `SRO_PK2_PATH` no ground is
known: every way is free then and keeps its height.

A test lays its own ground with `Ground::flat`.

## Worlds that lie over each other

Part of a place is its layer (`server/src/layer.rs`, [ADR 0019](adrs/adr-0019-world-layers.md)):
the world that all share, or a copy of a dungeon that a group has for itself. Who is in
another layer is nowhere near, though it may stand at the same coordinates.

- `walk::distance` and `air_distance` are infinite between two layers, `on_one_floor` is false,
  and the sight (`server/src/sight.rs`) has squares of its own in each. A module that asks one of
  these needs to know nothing of layers. Measure between two bodies with them, not with `span` or
  `apart` on `in_world(..)`: a point in world coordinates has no layer.
- Write a place from the user's data as `Position::at(region, x, y, z)`, with `.facing(heading)`
  if it has one, and a place that follows from another as `Position { x, ..other }`.
- `place.in_layer(Layer::copy(world, copy))` puts something into a copy. A character gets there by
  `travel::api::start_teleport`, as anywhere else.
- No layer is stored. `character.lasting_place()` is where the character went in, and there it
  comes back after a logout, a crash or a restart. Whoever remembers a place of a character
  for later takes this one.

### The copies of a world

`server/src/features/travel/copies.rs` opens and ends copies of the worlds that the user's data
has (`server/src/gameworld.rs`, [shard-export.md](shard-export.md)). A module that needs one uses
these functions through `travel/api.rs`:

- `open(world, id, lasts, lasts_empty)` opens the next free copy and gives its layer, or nothing
  if as many are open as there may be. Both times are in milliseconds. A dungeon has them in its
  row, `refdata().worlds[&id]`; an arena or a quest brings its own.
- `may_enter(world, uid, layer)` says whether the character may go in, or gives the code for its
  client, and `way_in(world, layer)` where it comes in.
- `close(world, layer)` ends a copy before its time is up.

When its time is up, everybody in a copy goes back to where it was, and then the copy is gone with
its monsters, its NPCs and what lies on its ground. A module that keeps something for each copy
sets it up in `r.on_open(hook)` and drops it in `r.on_close(hook)`; both get the layer.

What goes on in a copy is in the user's data too: when the monsters before a door are dead, it
opens and the next ones wake. `server/src/trigger.rs` reads these triggers, and
`server/src/features/monster/trigger.rs` counts the dead of each copy and does what follows. A
kind of event, condition or action that the server does not know yet gets a variant in
`server/src/trigger.rs`; until then a trigger that waits for it is left out. The world that all
share has triggers as well: an ordinary monster that dies there may bring a pillar, whose helpers
drop the Dimension Holes.

The doors of a world stand in each copy of it on their own, shut at first (`server/src/door.rs`),
but open if the user's data lacks the tables of the triggers, as nothing would ever open them.
`world.switch_door(layer, name, is_open)` opens or shuts the one with this name in
`eventzonedata.txt`, both for those who walk there and for those who see it (0x351E).

Who may go in is in the world's data too (`entry` and `lock` in `server/src/gameworld.rs`), and
`server/src/features/travel/entry.rs` holds everybody to it. Who came into a copy of a world with a
`lock` waits for so long before it may go into another copy of the worlds of that group. Its
client is told how long at every arrival (0x320C). The wait is stored, the copy is not: after a
restart of the server nobody can go back into its old one.

Some worlds take nobody without a party, as the tombs of the Pharaohs do (`in_party` in `entry`).
Nobody is called there. Whoever leads the party goes through the gate first, which opens a copy,
and the others follow on their own. `server/src/features/travel/party_worlds.rs` finds the copy for
each of them, counts how often a character went in on that day, and sends home whoever is in no
party any more. A gate that leads to a teleport point in such a world needs nothing else. Each copy
has its own gate buildings and nests, and the same nests sleep in the world that all share.

Two NPCs are for those in a copy. One shows the way out, back to where the character came in from
(`server/src/features/travel/exit.rs`). At the other the leader of a party calls its members in,
one at a time (`server/src/features/travel/party_call.rs`). `options` in `server/src/placed.rs`
knows both by their code names, so a world whose data has one of them needs nothing more.

### A gate that a character opens

`world.add_gate(gate)` sets up a gate anywhere, shows it to whoever sees that place, and gives its
unique id. `world.remove_gate(uid)` takes it away again. With `opened` (`Opened` in
`server/src/placed.rs`) it is there for one character only: all are shown that one's name, and
nobody else gets through (`server/src/features/npc/teleporter.rs`). `to` is where it leads, which
may be in a copy of a world. A Dimension Hole (`server/src/features/travel/holes.rs`) opens such a
copy and such a gate, which goes when the copy closes.

A gate that a module puts up for others, such as those of the shrines, has no `opened`. The module
says where it leads and who gets through with `r.passage(passage)`, a function from the character
and the gate to a `Passage`, or to `None` for a gate that is not its own. The `ways` are the places
that the client is told of when it selects the gate, and it asks for one of them by its number.
`barred` is the code that a character is refused with, if the module does not let it through. A
copy of a world that a way leads into has its own say (`travel::api::may_enter`).

## Calling characters to a place

A scroll that calls others to its user belongs to the feature that knows whom it calls, such as
the guild. That feature asks `travel::api::may_call(world, uid)` whether the place allows it, and
then `travel::api::call(world, uid, &called, seconds)` asks each of `called` (0x7030). What they
answer, for how long that counts and how they get there is in
`server/src/features/travel/recall.rs`.

## Using an item

`server/src/features/inventory/use_item.rs` answers 0x704C and takes one from the stack. What
the item does is up to the module that has items of its TypeIDs:

```rust
r.item_use((3, 3, 1, 1), may, used);
// may:  fn(&World, uid: u32, ref_id: u32) -> Result<(), u16>
// used: fn(&mut World, uid: u32, ref_id: u32)
```

- `may` says whether the character can use it now. Otherwise its client is told the code, and
  the item stays.
- `used` is called after the answers, when the character has one less.
- An item that is not used up is registered with `r.item_stays` instead. Both functions get
  the `Item` then, with its slot and its serial number: what calls a companion stands for that
  one companion.
- An item that is used on another one, or on somebody, is registered with `r.item_on`. Both
  functions get the number that the client names, a slot or a unique id, whatever there is with
  it: what makes the rent of a pet longer names the item that calls the pet, as the potion of
  growth does, and what heals a pet the pet itself.
- An item for which the player also chooses or writes something is registered with
  `r.item_with`. Both functions get the whole request then, behind the item's number: the words
  for all players are in it (`server/src/features/chat/global.rs`), the picture of a crest
  (`server/src/features/guild/crest.rs`), or the looks that the character gets
  (`server/src/features/lobby/looks.rs`).
- An item that is thrown at another character is registered with `r.thrown(ref_id, at)`, by its
  own number and not by its kind: `at` gives the unique id of the one it hits, whose client shows
  the rest (`server/src/features/hunt/bomb.rs`).
- An item whose module has its own words for why it cannot be used now is registered with
  `r.item_tells`. Its `may` gets the world to send them, and says besides whether one of the item is
  used up. The refusal is `ITEM_USE_ERROR_QUEST` then, for which the client shows no text of its own.
- An item whose skill lays a snare (`RefData::snare`) is registered with `r.snares`, whose functions
  are those of `r.item_tells`. It has the TypeIDs of some scrolls (3, 3, 13, 1), and goes before them.
- Every kind has one module. An item of a kind that no module has cannot be used. Return
  scrolls do not go this way: they start working before the answer.
- 0x305C names the one on whom the client shows the item at work: who uses it, the COS that it is
  used on, or who is hit.
- The dead use no item but the scroll that raises them (3, 3, 13, 6), which `combat` has
  (`server/src/features/combat/death.rs`): its `may` refuses the living.

How long the character waits until it can use an item again is in one place,
`server/src/waits.rs`. An item whose row says so (`COOLTIME`) needs nothing from its module:
`use_item.rs` asks before `may` and begins the wait after the use. The row names a group, whose
items wait together, or the item alone. A kind whose items hold each other up besides, as the
potions do, asks in its `may` and begins in its `used`:

```rust
const HP: Waiting = Waiting::Kind((3, 3, 1, 1));
waits::may_use(world, uid, HP)?;    // the refusal of an item that waits
waits::begin(world, uid, HP, 1_100); // milliseconds
```

- A wait of less than five minutes ends with the visit of the character. A longer one is stored,
  and the client is told what is left of it whenever the character comes into the world (0x3077).
- Skills wait in the same place. A module that casts one goes through `server/src/casting.rs`:
  `casting::refusal` before, `casting::cool` with the cast. A buff that goes on by itself, as that
  of a scroll does after a teleport, does not wait anew.
- A wait that the client shows as a penalty (0x320C) stays with the module whose it is, which
  calls `waits::tell_penalty` when it begins and when the character comes into the world.

### A devil's spirit

A devil's spirit (TypeIDs 3, 1, 14) sleeps until a click awakens it. Then its time runs, worn or
not. The only thing that is kept is when that time is over, `Item::awake_until`, and all else is
asked of it: `server/src/spirit.rs` says for how long a spirit is awake yet, and what the one that
a character wears gives. So nothing has to be taken back in the second when it ends.

- `RefData::gifts` has the blue values and the skills that an item gives for its plus. The values
  come in with `r.boosts`. A skill that is lent is cast as a learned one, and its buff ends with
  the spirit, for its row names that as gear (`'reqi'`).
- `server/src/features/spirit` awakens a spirit, makes its time longer with another item, and
  tells who wears one that is over (0x3078).
- One that sleeps cannot be put on, and one that is awake is neither traded nor sold at a stall.

### The sets of items

Who wears several pieces of a set gets more out of them. Nothing of that is kept:
`server/src/sets.rs` counts the worn pieces of each set whenever the values of a character are
asked for.

- `RefData::set` has what a set gives from how many pieces on (`sro_textdata::setitem`). Those of
  degree 11 raise the plus with which their own pieces count, and from four on those of armor
  are against nine states too. The sets of weapons, of shields and of the Roc give nothing.
- `makeitem 25445 1` to `makeitem 25450 1` make such a set of armor.

## A worn slot that is a module's

Slots 0 to 12 of the inventory are worn, and `server/src/features/inventory/wearing.rs` says
what goes into them. A module that decides over one of them itself has it with

```rust
r.worn_slot(8, change);
// change: fn(&mut World, uid: u32, request: InventoryMoveRequest) -> Result<(), u16>
```

- `change` is given every move into the slot and out of it (0x7034 op 0), after the checks that
  all operations share. With a code it refuses the move, and the client is told at once.
- With `Ok(())` the move is in the module's hand, and the client waits for its answer. The module
  gives it with `inventory::api::finish_move(world, uid, request)`: the move, which is done and
  told then as any other change, or the code of a refusal.
- `inventory::api::exchange` says before that whether the character may wear the item: by its sex,
  its level and its race, and whether it is broken. Whether it belongs into the slot is the
  module's to say.
- A slot has one module.

## Asking another player

Every invitation goes through one popup, 0x3080, to a party, a trade, a guild, a union or an
academy. Its answer names neither the asker nor the kind, so `server/src/question.rs` keeps
the open questions, and a feature asks with

```rust
question::ask(world, target, petition, ended)
```

- `petition` is what the target's client is sent: the kind, the asker's unique id, for a
  party its setup, and for an academy the name of its leader.
- `ended` is a function of the feature, `fn(&mut World, Question, End)`. It is called once:
  with the answer byte, with the client's refusal code, or after 30 s without an answer. What
  a byte or a code means is the feature's: a founding takes any byte but 0 for a yes, a trade
  only 1.
- A character is asked one thing at a time. A second question gives `Err(2)`, the original's
  code for the asker.
- Until the end the asker is told nothing. Asker and target may both be gone by then:
  `world.session_of` is `None` for one that logged out or teleported.
- `question::busy_with(world, uid)` lists what keeps a character busy: the question it is
  asked, and a founding or a trade it asks for. Who asks into its own party, guild, union or
  academy stays free.
- `question::withdraw(world, target)` takes a question back. `ended` is not called then.
- `question::within_reach(world, uid, target)` is what a party, a guild and an academy check
  alike before they ask: the asker's client was shown the target, it is a player in the game,
  and it is near.

## A change of clothes that takes time

A cape of the free battle or the suit of a job goes on or off in ten seconds, for which its
character has to keep still. Everybody who sees it gets a bar for them (0x3041), and is told
when the change is broken off (0x3042). `server/src/outfit.rs` does this, and a feature begins
a change with

```rust
outfit::begin(world, uid, outfit::CAPE, done)
```

- `done` is an `FnOnce(&mut World, u32)` that is called when the time is up, with the unique id
  the character has by then: a change outlasts a teleport. It is not called when the change is
  broken off or the character logs out.
- A character is at one change at a time. `outfit::changes(world, uid)` says whether it is at
  one, which the feature asks before it begins another.
- What stirs the character breaks the change off, and so does `outfit::break_off(world, uid)`.
- `outfit::in_suit(character)` says whether a character wears the suit of its job, and
  `outfit::worn_suit(refdata, character)` or `outfit::job_of(world, uid)` of which. On the wire
  that is `outfit::job_state(job)`. A cape and a suit exclude each other, and more is closed to
  who wears one.
- A suit that was just put on does not come off for ten more seconds: 0x1847
  (`server/src/features/jobs/suit.rs`).

## A chat channel

A line of the chat (0x7025) goes into a channel: the local one, a party's, a guild's, a
union's, an academy's. `server/src/features/chat/` handles the request for all of them, and
the feature that has the channel says who hears it. `server/src/features/party/roster.rs`:

```rust
r.channel(chat_type::PARTY, hearers); // fn(&World, uid: u32) -> Result<Vec<SessionId>, u16>
```

- `uid` is the speaker. It hears its own line, so its session is one of the hearers.
- A session that loads the world must not be one: the original client crashes on a chat
  frame before its 0x3012. `world.players()` and `world.player_of(id)` give only characters in
  the game.
- An `Err` is the code the speaker is told where it may not speak (0xB025 `{2, code}`),
  such as 0x200A without a party.
- The line itself is the chat's: it cuts what is longer than 128 characters.

The local channel, the whisper and the notice are the chat's own. Who says too much in the
local channel is not heard there for 10 s (`server/src/features/chat/flood.rs`), unless it is
a game master. What a game master says there goes out as type 3, and only a game master may
give a notice (type 7), which everyone in the game hears.

## Game masters

An account has a level: 0 is a player's, 1 to 6 are a game master's. It lies in the table
`gm_levels`, and whoever has to know it asks `world.gm_level(account)`. The admin command
`gm <uid> <level>` gives one to the account of a character in the game. It counts at once; the
client learns of it (0x3013) when the character enters a world the next time.

`server/src/features/gm/` carries out the commands (0x7010). `level.rs` says how high the level
has to be for each `[F OpenVSRO, e404152d5]`. Every command is answered (0xB010), and each leaves
a line in the log, a refused one too: `gm: account 1 (level 2) as 17: GoTown: 1 0x0002`.

| Command | Level | What it does |
|---|---|---|
| 1 FindUser | 2 | tells the region and the place of a character |
| 2 GoTown | 1 | takes the game master to its return point |
| 3 ToTown | 2 | takes a character to its own return point |
| 4 WorldStatus | 2 | counts the characters, the monsters and NPCs, and the items on the ground |
| 5 Stat | 2 | tells the level, STR, INT, HP and MP of a character |
| 6 LoadMonster | 2 | calls up to 250 monsters to the game master, of the rarity asked for |
| 7 MakeItem | 5 | lays an item at its feet: equipment up to +12, of anything else at most a stack |
| 8 MoveToUser | 1 | takes the game master to a character |
| 12 Zoe | 5 | calls monsters and kills them, with their loot and EXP |
| 13 Ban | 2 | ends the connection of a character; its account may come back at once |
| 14 Invisible | 1 | makes the game master invisible, or visible again |
| 15 Invincible | 1 | makes the game master invincible, or vulnerable again |
| 16 PosTo | 1 | takes the game master to a place in a region of `refregion.txt` |
| 17 RecallUser | 2 | takes a character to the game master or to a place |
| 20 MobKill | 2 | kills a monster, for the game master or for nobody |

- An account whose level is too low is told 0x1403, and so is every account for a number that is
  no command. For a command that this server does not carry out it is 5.
- A game master comes into every world invisible. Invisible and invincible are states of the body
  (`world.body_state`), as berserk is: no monster attacks who is in one. The clients are shown an
  invisible character as ever, and theirs is not to draw it.
- A command is a function that returns an `Outcome`, with its line in `carry_out`: what it found
  out and who leaves for another place, or the code of the refusal (`gm_error`).

## Silk

Silk pays for what the item mall sells. An account has three kinds of it, its own, gift silk and
points, in the table `mall_silk`. No money buys it: the admin command
`silk <uid> <own> <gift> <points>` grants it to the account of a character in the game, whose client
hears of it at once. All 101 goods of the user's data cost own silk; the other two are only shown.

`server/src/features/mall/` has the silk, the buying (sub-kind 24 of 0x7034) and the list of what
was granted (0x711A). `RefData::mall` says what the mall is called on the wire: a buy names a shop by
its place in `refmappingshopgroup.txt`.

## Tests

A test needs no socket: it gives the world a frame with `World::receive`, lets time pass
with `World::step` and looks at the answers with `World::take_frames`
(`server/src/features/login/tests/`). `server/src/features/testing.rs` has a world with
characters in the game, for a test of several players, and `testing/client.rs` has what the
clients of several features send and get alike. They are not untouchable, although their clients
were told so. A test of that uses `untouchable_for` of `testing/fight.rs`.
