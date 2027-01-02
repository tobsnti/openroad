# What is new

One entry for each merge to `main`, the newest first. The pull request has the details,
in German.

## 2027-01-02 · [#662](https://github.com/tobsnti/openroad/pull/662) A bag in order, a flag of your own, and the trail of the white viper

- **Quests:** fourteen more, 645 in all. Look for a cure for Sochil's sick friend, follow the white viper from Jangan to Hotan, and flee
  from a trap together with ShinMoo. Whoever goes with you can die, and then the flight starts again. At the end your party fights ShinMoo,
  the black viper and the white viper, and each of you gets a ring with two blue values.
- **Your bag:** its title says how full it is, and a dot marks what is new. A button puts stacks of one item together and orders the rest.
  Ctrl and a right click lock an item, so that you cannot sell, drop or dismantle it by mistake. A search field darkens everything that
  you are not looking for, in the storage too.
- **In a fight:** the edge of the picture turns red while you have little life left, and a quick slot goes dark while its skill needs
  another weapon than the one in your hand, and blue while you lack the MP for it. If you die, the window says what struck last and how
  hard.
- **On the map:** a right click on the world map plants a flag of your own, which both maps show. `/mark` writes the place into the chat, and
  a click on such a place there takes over the flag.
- **In the chat:** Shift and a click on an item write its name, and whoever reads it can point at it to see what it is. A quiet chat fades
  until only its lines are left.
- **EXP bar:** point at the percentage to see how much you need for the next level and how fast you get there.
- **Options:** eighteen helpers like these can be switched one by one, in the Setting tab under Helpers. `style: original` has none of them.
- **The world:** birds circle over the land, and dust blows over the sand. The walls and towers of Hotan no longer vanish before the fog
  hides them, and chickens and some lanterns in Jangan no longer vanish while you look at them.
- **Fortresses:** gates, towers and the heart of a fortress stop the camera. It flew through them before.
- **Stalls:** somebody who opens a stall just as you come into view has the table and the title now.

## 2027-01-02 · [#659](https://github.com/tobsnti/openroad/pull/659) The tombs of the Pharaohs open for your party alone

- **Tombs of the Pharaohs:** from level 100 on, a party of two or more has each of the three tombs for itself. The leader goes through
  the gate first, the others follow. You may go into each of them twice a day, and it stays open for two hours.
- **Fortresses:** the manager sells blessings to the guild that holds the fortress and to its union. They make you hit harder, take less
  damage or run faster, for half an hour or an hour. You pay the gold, your guild pays the points.
- **Quests:** ten more, 631 in all. Treat Huhoan to drinks until he gives away his account book, but not one glass too many. Five others
  go on where you had to stop before.
- **Forgotten World:** the seven doors that could not be seen stand in their places now.
- **Pictures:** Shift+F12 or `/photo` lets the camera fly around your character without windows and names, and F focuses on what is in the
  middle. Butterflies fly over the meadows by day, fireflies in the evening, and leaves fall in autumn. The original has neither;
  `style: original` leaves the small animals out, and so does `graphics.ambient_life: false`.
- **Server:** it compiles for Windows. Nobody has run it there yet.

## 2027-01-02 · [#655](https://github.com/tobsnti/openroad/pull/655) The Forgotten World can be played to its end, and a fight costs the server less

- **Forgotten World:** its doors stand shut until the monsters before them are dead. Then they open, the next ones come, and
  everybody in there reads so. Outside, killing ordinary monsters from level 35 on may bring up a pillar; its ghosts drop the
  Dimension Holes that lead in. The server needs a new run of `tools/shard_export` for both; without it the doors stand open.
  Known: seven of the 33 doors cannot be seen yet. They hold and open like the others.
- **Quests:** nineteen more between Constantinople and Samarkand, 621 in all. Catch monsters alive with traps, call the Ladon with
  an apple and Ivy's guards with a horn, and go after Cerberus, Goria and Ivy with your party, each in a world of their own.
- **Server:** a fight costs it less: what a character wears and has learned is counted only after it changed. Whoever sends more
  packets than any player is cut off. A login holds for 30 seconds and does not get past a ban. If the world hangs, the server
  says where and ends after a minute; after a pause it makes up for one second at most.
- **Windows:** pictures that are drawn larger keep their edges, and `hud.sharp_pictures` switches it. Signs that the fonts lack,
  such as ☆, are drawn instead of an empty box. Words stay on their buttons, and the title of a stall keeps off the names.
- **Fortresses:** nobody turns back to the remains of a gate, and the map of every fortress has its name.
- **Bots:** two guilds of them fight for a fortress with the packets of a player. So far they broke the outer gate and the first
  tower of Hotan; they have not taken a fortress yet.

## 2027-01-02 · [#652](https://github.com/tobsnti/openroad/pull/652) The gates of Hotan can be reached, and every row of the party has its button

- **Fortresses:** you can walk over the bridges of Hotan up to its gates, break them and go through. Before, everybody stopped
  some steps in front of them, as the edge of the wall below counted too. A click into the hole of a fallen gate means the
  ground there and no longer the gate. On the land of a fortress the map key opens the map of that fortress. A guild that
  already holds one is told at once that it cannot build a command post in front of another.
- **Party:** every row has its button: "Banish" for the leader, "Leave" in your own row, and the leader dismisses the party at
  the top. The menu behind the right mouse button is gone from this window.
- **Town gates:** a gate that you travel through has no target window and no ring any more, as it has no life.
- **Windows:** the "+N" on the picture of an item follows one rule in every window, and `hud.item_plus` switches it. The tooltip
  of an item no longer flashes in the corner of the screen. The headers of the party matching keep apart.
- **Chat:** in the suit of a trader, hunter or thief your own line shows your alias, as the others read it.
- **Bots:** their scenes of the guild and of the academy run through to the end.

## 2027-01-01 · [#642](https://github.com/tobsnti/openroad/pull/642) Gates that hold, talks that stay open, and windows that fit

- **Forgotten World:** after a visit, a sign among your buffs shows how long you have to wait for the next one. The client knows
  the doors inside: shut, they stand in the way, open, they are gone. Our own server does not send any yet.
- **Fortresses:** the gates and hearts of Hotan and Bijeokdan stop attackers until they fall. Whoever builds a barricade or a
  command post first sees, pale on every free place, what would stand there, and picks one with a click. Not right yet: Hotan
  cannot be taken, because on its bridges the edge of the wall below stops everybody some steps before each gate.
- **Fights:** "Resist" stands over a target that shakes off a curse. A skill that needs a target and has none is answered at
  once.
- **Talks:** a talk with an NPC stays open also from behind a lantern or a wall, and a click on the ground ends it. While you
  change into a suit or a cape, no mount and no pet answers its scroll, and the scroll is kept.
- **Trade and stall:** the button reads "Approve" once you have confirmed your side, and "waiting" only comes after you have
  approved. In a stall the count beside the price is plain text.
- **Chat and party:** your own line stands in the chat when you call to everybody. In the suit of a trader, hunter or thief you
  are yourself again on the party list, on the map and in the chat. A party that cannot be put up says why.
- **Windows:** text that is too wide gets smaller instead of running over the edge, and all of it fits into a small window. The
  system menu opens in the middle, a stall beside the bag. The large world map shows no lines between its tiles, and the times
  of your buffs no longer run into each other. An invitation says how the party shares and who may invite.
- **Bots:** they buy, sell, repair and store, and reckon what they should be left with. Others cast every skill of the thirteen
  masteries and list what works and what does not.

## 2027-01-01 · [#628](https://github.com/tobsnti/openroad/pull/628) The Forgotten World, masks to hide behind, and a client that helps you play

- **Forgotten World:** a dimension hole opens a gate beside you. Click it to read for which levels it is and how hard, and step
  into a part of the Forgotten World that is yours or your party's. The leader calls the others in, and the teleporter leads
  back out.
- **Quests:** 98 for the Forgotten World, from level 35 to 110, and 24 in Egypt, with parts of the Pharaoh's tomb that
  open one after the other. Every quest now comes up at the level that your own files name for it.
- **Masks and shapes:** drink the essence of a monster and walk as that monster, take the looks of another player, or look like
  somebody else to everyone. The warlock's Scream Mask stuns, the rogue's Scorn ties an enemy to him, his Tag Point shows an
  enemy on the maps, and a cleric wakes the fallen in the shape of a beast.
- **Fortresses:** those of Hotan and Bijeokdan stand where the map has them. The guild that holds a
  fortress writes a greeting for it, sees the times of its wars, and mends gates and towers during one with a tool. Vibration
  Bombs stun whoever stands close.
- **Picture:** a third kind of light, `hybrid`, keeps the light of the original and adds real shadows of the characters around
  you. Grass on the meadows, clouds that drift, fog in the colour of the original, ice and stone that burst, coins that fall,
  and a storm when Cerberus is near. Edge smoothing, brightness, contrast and colour are options, and the world comes up with
  less stutter.
- **Sound:** rare finds ring, a whisper is heard, the Roc brings the music of his fight, steps and blows vary, and the sound of
  one region goes over into the next. While another window is in front, the game is loud, quiet or mute, as you like.
- **Making a character:** each people has its homeland behind it, and you see the clothes that you choose.
- **Controls:** a click on the ground leads around walls, `D` selects the next enemy, `G` gathers all that lies around, and a
  left click uses a quick slot. Speed, direction, reach and shaking of the camera are options. The gates of the towns set the
  place where you come back to. Whoever trades or keeps a stall stands still.
- **Windows:** they come to the front with a click, snap to edges, cannot get lost, and go back to their places with a button.
  Shift compares an item with what you wear, the wheel zooms the maps, a click on the party board selects a member, the target
  shows its life in percent, and the system messages have their filter.
- **New or as it was:** one option, Style, chooses between our look and controls and those of the original.
- **When something goes wrong:** a game that cannot start says why in a window, and a player who may not chat or trade reads
  until when.
- **Bots:** they found parties, guilds and academies, fight a guild war, and trade, rob and hunt between the towns. Sixteen
  of them have fought a whole battle for the flag.
- **Mended:** in the Battle Arena everybody gets down from the platform where the fight begins. With the settings `minimal` and
  `low` the picture of the world no longer stands still. Where you type a number or a text there is one field, not two.

## 2026-12-31 · [#616](https://github.com/tobsnti/openroad/pull/616) Guards, flags and a cave for the fortresses, and sleep, fear and poison for everybody

- **Fortresses:** the guild that holds a fortress posts guards in it, archers and spearmen in Jangan, daggers and chakrams in
  Hotan. In a war the master calls a monster of his level with a tablet, and a flag strengthens whoever of the guild stands
  near it. Each side wears its colour over its armour. Whoever breaks a tower, a gate or the heart, or fells a guard or an
  enemy, is paid at once, and the guild that holds the fortress at the end gets its reward. Twice a day it opens the Cave of
  Discipline, for itself and its union.
- **States:** root, sleep, fear, short sight, darkness, disease, panic, combustion and time bombs work on monsters, pets and
  players. A confused monster turns on whoever is nearest, a frightened one runs.
- **Skills of Europe:** the rogue's poison traps lie on the ground, the wizard's lies unseen and goes off under who comes near.
  Mirage, Phantasma and Discord Wave make monsters forget whom they were after, and a bard gets MP from the hits of a friend.
- **Fights:** a spell whose target is gone breaks off, and the character lowers its hands. A monster ends its blow before it
  turns to the next.
- **Sound:** every blow, voice and step sounds like who makes it and what he holds, a step also like the ground, and sand and
  snow keep the tracks. The New Year rockets are heard.
- **Arenas:** scrolls, job suits and the search for a party rest while you play in one, and the game says so.
- **Playing:** the size of the interface changes at once, everywhere. A refused job suit, trade or item says why. In the lobby
  the windows stand at the edges of the screen as they did in the original, and a sitting character keeps its head.
- **Bots:** they sign up for the Battle Arena and the flag war and play them to the reward, and they measure how long the
  server takes for a step.

## 2026-12-31 · [#613](https://github.com/tobsnti/openroad/pull/613) Europeans, arenas, and monsters that turn you to stone

- **Europe:** you can create and play the 26 European characters, each people with its own starting towns, masteries and
  first items. A new character starts at the map table: the camera flies there, and you choose the people by its idol.
  A character you delete sits down and waits, with the time it has left, and gets up when you take it back. The lobby has
  the original's field of view, so whoever you choose is seen whole. Seven test accounts hold 28 finished characters of
  both peoples, from level 1 to 110.
- **Arenas:** the Battle Arena and the flag war, from the registration with an NPC to the reward.
- **Fortresses:** the guild master hires helpers for the war, a smith and a trainer. The smith makes what the war needs,
  the trainer sells mounts and transports.
- **Monsters:** some hit several players with one blow, throw them down, strengthen whoever stands near them, or drink
  their blood. Some turn players into zombies, whom health potions hurt, and some turn them to stone.
- **Fights:** arrows and spells hit when you see them fly, and staffs, wands and crossbows as fast as they swing. Seth, the
  Roc and the undines aim at the spot where you stood as they drew breath, so step aside. A wizard teleports to where you
  point, a warrior sprints to the enemy. Rogues hide, wizards turn invisible, and other skills uncover them. Who arrives in
  the world is safe for a moment, and nobody hits the own party by accident.
- **Quests:** 480 of them. Some run out of time, some come only by day or by night, and some answers change what follows.
- **Items:** armour and jewels of the eleventh degree work as a set, and a whole set has its own look. The devil spirit
  wakes, gives values and skills, and turns who wears it into a demon.
- **Many players:** a connection needs no thread of its own any more, and the server says how long a step of the world takes.
- **Playing:** the pointer shows what lies under it: a hand over loot, an amulet over a gate, a bag over a stall.
  Ctrl and a click buy and sell at once, W goes to the next pet, the colour of a name tells friend from foe, and a ring lies
  under whoever you chose. The camera circles the character.

## 2026-12-31 · [#610](https://github.com/tobsnti/openroad/pull/610) Taxes and upgrades of a fortress, scenes, and snow on the roofs

- **Fortress war:** the towns pay taxes to their fortress; the master sets the rate and takes the gold. A guild
  upgrades and repairs its fortress on a plan of it. Who kills in the war rises in rank and has its blessing. A winch
  opens and closes a gate, and you can hide your friends or your enemies.
- **Quests:** 458 of them. Ten scenes tell them like small films. A snare catches ghosts, one ghost waits in a world of
  its own, the berserk has levels, some quests let you choose the reward, and NPCs say something as you pass.
- **Jobs:** the war for the shrines has its window and signs. The job guilds and the traders give errands, one button
  sells all that a transport carries, and in the suit of a job your alias stands everywhere.
- **Fights:** an ordinary shot has its arrow, an ordinary blow its cut. Monsters strengthen each other, turn on the next
  who hits them, and come back sooner where many hunt. Jars in the tomb burst with a curse or a blessing.
- **Items and companions:** potions and scrolls have to wait, and a clock runs on their picture. The devil spirit runs
  out and can be extended. A pet appears with light and sound, and the pets of others can be hidden.
- **World:** snow and the light of the day lie on roofs and paving, too. Water at its highest setting is drawn anew,
  effects are as large as in the original, and the flare of the sun is back. Music fades from one area to the next.
- **Windows:** they fade in and out, if you like. VSync and antialiasing apply at once, the video tab has new rows, and
  names hang over the heads of giants, too, and only near you.

## 2026-12-30 · [#606](https://github.com/tobsnti/openroad/pull/606) Fortresses on a timetable, crests, snow that stays, and feasts of the year

- **Fortress war:** the master of a guild signs it up at the official of the fortress, to attack or to defend, and
  the war comes when its plan says so. Guilds put up command posts and barricades where they want them, the
  master gives posts to members, who falls comes back on the own side after a countdown, and a guild returns to
  its own fortress from anywhere.
- **Crests:** a guild and a union have a picture of their own, beside the name, on the world map and on the
  flags at the gates of a fortress. The mercenaries of a guild fight, and are still there after a restart.
- **Quests:** 411 of them. A sign over the head of an NPC and on the maps says who has something for you. Some
  send you into a fight in a world of your own, some give you a thing to use, and some have you catch a
  monster and lead it to an NPC. Hearts of monsters earn skill points.
- **Jobs:** the shrines of the job guilds open for war by a timetable, traders buy special goods for a while, and
  who loses the connection in a job stands there a little longer.
- **Feasts:** at Christmas it snows, snowmen come up in place of champions, and the whole server shares tasks
  that bring more experience and a White Knight. At New Year there are fireworks over the town, and monsters
  leave some. Halloween has ghosts, candy and bombs that cover the whole screen.
- **Snow and light:** snow stays on the ground, and the sun throws shadows. Roofs and paving do not get the snow
  and the light of the day yet.
- **Items:** other looks for your character, more room in the storage, and a scroll that asks where it
  should bring you back to.
- **Companions:** pets and mounts burn, freeze and bleed like players. The window of a pet has its name and
  numbers on its bars, its commands go onto the quick bar, and a potion makes it learn twice as fast.
- **Fights:** a warrior taunts monsters away from others, and uniques such as Tiger Girl call their helpers.
  Seth and Haroeris turn into stronger shapes as they lose health, each with attacks of its own.
  Blows run as fast as the character strikes, monsters wear the model of their own line, and everybody fades
  into view and out of it.
- **Windows:** the help book lies on its sheet of paper. New are a bar for scrolls, gathering and the call of the
  guild, bars over the heads of those you watch, small icons for what party members wear, a master volume, and
  the choice of when the game warns of low HP and MP.

## 2026-12-29 · [#601](https://github.com/tobsnti/openroad/pull/601) Fortresses, a mall, and twice as many quests

- **Fortress war:** on the operator's command the fight for the fortresses begins. Heart, towers and gates
  stand in the world and can be broken. When the heart falls, the fortress goes to the guild that hurt it
  most. Signing up, a timetable, taxes and upgrades are still missing.
- **Quests:** 390 of them, up from 194: those in which you talk to people or bring them something came in, and
  you can give a quest up. New players get hints, and everybody a tip a minute.
- **Guilds:** two guilds declare war on each other, members vote for a new master when the old one stays
  away, a scroll calls the guild to its master, and mercenaries fight along for a while.
- **Academy:** members graduate, leaders keep what they saved up, the best academies stand on a list, and
  honor buys things in a shop of its own.
- **Item mall:** buy with the silk the operator grants, with a basket, a text about every item, and a list of
  when the account got its silk.
- **Murder:** who strikes the innocent gets a mark, and who kills them loses what the original takes.
- **Skills and items:** take skills and masteries back. Scrolls bring you back to life, to the last place, or
  more experience; pills lift curses; one item speaks to the whole server. Take alchemy material apart, and
  give costumes magic values.
- **Jobs and trade:** robbers and job fights teach the job. A scroll manages your consignments from afar.
- **World:** a place can have several worlds and a copy for one party. Snow falls on command, rain makes rings
  on the water.
- **Fights:** blades leave a trail of light, hard blows shake the view, and who has just fought stays on
  guard. Ctrl and a click attack a monster at once.
- **Monsters:** those that share a model wear their own colours now. 164 kinds looked like another one.

## 2026-12-29 · [#598](https://github.com/tobsnti/openroad/pull/598) Academies, the stall network, and blows that land

- **Combat:** monsters and players strike the moment they attack, and hundreds of monsters that stood still
  use their own moves. Every hit shows on the body that takes it: blood, stone, metal, sand.
- **Skills:** some blows reach those who lie on the ground, some push back. A swordsman turns the shield into
  attack, the curses of a warlock hit again and again, hits slow and bleed, monsters bring their states. A
  falcon strikes whom its archer fights, and a bow needs arrows. The passive skills of the Europeans count.
- **Academy:** found one, invite, see its members on the maps, write its notice, and look for members or a
  leader on its board.
- **Trade:** the stall network finds the goods of all stalls in a town and buys them from afar. Traders see
  their stars and may drive in safety, a party shares what a sale brings. Thieves have a way into their den.
- **Items:** the book of talismans. The merchant's blessing brings more gold for half an hour.
- **Characters:** who stands moves now and then, players, monsters and townsfolk. Clothes change at once.
- **Windows:** the window of a pet names its attack and defense. Who deletes a character in a guild is told
  first what to leave. Escape and Enter do one thing at a time.
- **Crowds:** a faster way to draw on a Mac. With 300 players it gave 57 pictures a second instead of 44 in
  one measured view, and 27 instead of 18 in another. In a crowd the nearest players have a name.

## 2026-12-28 · [#592](https://github.com/tobsnti/openroad/pull/592) Fights you can hear, windows you can read

- **Sound:** every skill has its sound, when it starts and when it lands. Hits, critical hits, blocks and
  walls are heard, and so is your own potion. With the 3D view finer or coarser than the window you hear
  the world again.
- **Pictures:** a clump of reeds near Donwhang no longer covers the screen. Its skeleton held garbage, and
  so did 61 others: some big monsters could not be seen at all, guild doors stood beside their houses.
- **Windows:** all words have the size of the original. Trades, stalls and the alchemy box tell what an item
  can do. The window of a pet has three pages, its bar the cells of its kind, and the community window a
  page for those you block.
- **Playing:** one click picks players and animals too. Walk into an area, and its name, a line about it and
  the level of its monsters come up. /ban hides what somebody says, eight words tell a pet what to do.
  A warning shows gear that is about to break.
- **Alchemy:** a tablet and four elements make a stone. Blue values that protect or bring luck do so.
- **Jobs:** the masters of the job guilds show the best of their job.
- **Players around you:** potions, pills and scrolls are seen on whoever uses them.
- **Launcher:** the news have headings and bold words.
- **Under the hood:** a crash writes a report. One program logs in hundreds of players that walk, talk, ride
  and fight, for tests and films.

## 2026-12-28 · [#587](https://github.com/tobsnti/openroad/pull/587) Robbers, costumes, taking gear apart

- **Trade:** whoever carries goods meets robbers on the road, and monsters go for the transport
  too. Goods know who bought them, so what was robbed can be loaded onto another transport.
  Thieves may attack traders, hunters go after thieves, and a job gives experience.
- **Market stalls:** the seller sits behind the stall, with its title in pink above the name.
- **Alchemy:** magic stones give equipment blue values. The third page takes equipment apart into
  elements and stones.
- **Loot:** weapons, armour and jewellery sometimes fall with blue values, and those against burn,
  shock, frost, poison and stun work.
- **Combat:** walls of ice and fire take the blows until they break. Lightning fighters jump to the
  place under the pointer, never through a wall. Who is stunned sways.
- **Characters:** costumes can be worn and hide the armour, some with wings to fly on or with a
  demon at the side. Who sits down is seen sitting, and berserk glows.
- **Client:** the pages of the options can be read and used, keys can be changed, lists and camera
  follow wheel and trackpad, Auto Run goes on, a gate opens from every side. Names and menus have
  the original's size, and the chat takes /trade, /party, /guild and /SitDown. Buildings show their
  baked light outside, too. You hear your own steps, and right is right.
- **Launcher:** Start opens the game.
- **Crowds:** the nearest players have a name and a voice first, and those at the back move with
  fewer pictures. An arrival, a blow at many and a party cost the server less. The test world takes
  hundreds of players from one machine.

## 2026-12-28 · [#584](https://github.com/tobsnti/openroad/pull/584) Fights between players, unions, trade

- **Fights between players:** put on a cape and take on whoever wears another colour, with
  skills, states and pills. Who falls may get up on the spot.
- **Unions:** guilds join forces, see each other on one page, know allies by their green guild
  name and share a chat. The guild page lists every member, and all its buttons work.
- **Jobs:** join the traders, thieves or hunters under an alias. Traders load a transport in
  one town and sell the goods in another, where they pay more.
- **Companions:** the wolf fights at your side, grows with you, gets hungry and can be healed.
  Items move between your bag and your pet's.
- **Skills:** nearly all of the Chinese ones work now, among them harmony, cures, the fire and
  the snow shield. Heavy blows knock their target off its feet or stun it. Bards play for their
  party.
- **Alchemy and loot:** an attribute stone gives a white value another roll. Equipment that
  falls has values of its own, and some of it a plus.
- **Dungeons:** torches light the rooms, monsters find the way through the doors, and the
  camera stays in the room with you.
- **Consignment:** leave goods with the storage keeper, search, buy and collect your gold.
- **Client:** the field of view of the original, names and numbers right above each creature,
  a loading screen until the buildings stand, also when you teleport, arrow keys to walk, and
  ten more quick slots with the space bar.
- **Fixed:** with the graphics presets `low` and `minimal` the world stayed empty.

## 2026-12-27 · [#581](https://github.com/tobsnti/openroad/pull/581) Dungeons, weather, 194 quests

- **Quests:** 194 instead of 27, also with items as a reward and shared in a party.
- **Alchemy:** elixirs strengthen weapons and armour, with the original's chances and losses.
- **Dungeons:** on foot through the gate and back out. Monsters in there walk, hunt and go home.
- **Healing and protection:** for yourself, for others, for groups and over time; blessings and auras.
- **Guild:** window, notice, points, levels up to 5 and a shared storage.
- **Companions:** a wolf and a pet that picks up loot.
- **World:** buildings stop you, it rains and snows, and the day is the same for everyone.
- **Capes:** five of them can be worn and seen. Fighting with them comes next.
- **Game masters:** commands and a console in the client.
- **Client:** exchange window, market stalls with chat, automatic potions, skill training
  window, the original's keys.

## 2026-12-27 · [#579](https://github.com/tobsnti/openroad/pull/579) Walls, 27 quests, area attacks

- Walls stop characters, and loot lies on the ground instead of inside it.
- 27 hunting quests, some of them repeatable, some with skill points.
- Fire, ice and lightning leave their states, monsters resist them, and attacks hit an area.

## 2026-12-25 · [#577](https://github.com/tobsnti/openroad/pull/577) The first two quests

- Two quests from start to finish. What a quest asks for is read from the player's own data.
- Shock, and the colours of the states.

## 2026-12-25 · [#575](https://github.com/tobsnti/openroad/pull/575) Ground and walls for monsters

- Monsters stand on the ground and walk around walls, by the same rules as the client.
- Weapon imbues burn, poison, freeze and slow what they hit.

## 2026-12-25 · [#573](https://github.com/tobsnti/openroad/pull/573) Chat and messages

- Only people write in the chat; what the game says has its own window, in the original's words.
- A sign for new letters, letters to the whole guild, and skill tooltips that name their effects.

## 2026-12-25 · [#571](https://github.com/tobsnti/openroad/pull/571) Imbues, party monsters, letters

- Weapon imbues strengthen hits. Party monsters appear, and everyone hears of unique monsters.
- A window for letters.

## 2026-12-25 · [#569](https://github.com/tobsnti/openroad/pull/569) Loot tables, champions, buffs

- Monsters drop what the original's tables say. Champions and giants are among them.
- Buffs change defence, attack and speed, and others see them. Characters write letters.

## 2026-12-25 · [#567](https://github.com/tobsnti/openroad/pull/567) Monsters, loot, horse, friends

- Monsters attack, go home and cost experience at death. Loot belongs to its owner for 30 s.
- Characters sit, walk, ride, whisper and have friends. Shop, repair and buying back work.

## 2026-12-25 · [#565](https://github.com/tobsnti/openroad/pull/565) The server moves in

- The game server becomes part of the repository, with the structure its features are built on.
