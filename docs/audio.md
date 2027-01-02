# Sound in the client

Every sound of the client starts in one function, `audio_events::spawn_sound`
(`client/src/plugins/audio_events.rs`). Where the file comes from stays with each
source: a row of `effectsound.txt` or of `skilleffect.txt`, the zone table.
The channel and the level are applied in that one place. The ratchet
`audio_player` (`scripts/ratchets.toml`) counts the places that start a sound;
besides `spawn_sound` itself, the three that are left are all in the intro scene
(`scenes/intro_v2`).

Every reason not to play returns without a word, so "nothing played" and "the
wrong thing played" look the same in a live run.
`RUST_LOG=client::plugins::audio_events=debug` logs each sound that starts, with
its channel and its level.

## Channels and volume

The sound pane of the options window has the original's three rows: music,
effects and environment (`options_audio.rs`). A sound plays on one of four
channels (`audio_events::Channel`):

| Channel | Row | Plays | Used by |
|---|---|---|---|
| `Effect` | effects | once | the UI, skills, blows, animations, the weather |
| `Ambient` | environment | once | a zone's ranged ambient |
| `AmbientBed` | environment | in a loop | a zone's ambience bed |
| `Music` | music | in a loop | the zone's music |

A sound's level is its row's volume times the master's, times the sound's own gain
(`AudioOptions::gain`, `audio_events::playback`). The gain is a share, never a
replacement: the volume column of a table row, or what a distance leaves. The
channel's level never goes above the file's own (`AudioOptions::gain` clamps it).

A muted row starts no one-shot. A loop on a muted row starts paused, so turning the
row back on resumes it; `follow_sound_pane` carries the sliders and boxes onto every
playing loop. The shipped values are those of the original's `SROptionSet.dat`:
music 30, effects 50, environment 50, all three on (`settings/options.rs`,
`default_bgm_volume` and the two after it; see
[`formats/sroptionset.md`](formats/sroptionset.md)).

## Where the sounds come from

### Events: `effectsound.txt`

The original names a handle at an event (`SND_WINDOW_OPEN`, `SND_LEVUP`, …), and
`effectsound.txt` turns it into a file and a volume
([`formats/textdata-effectsound.md`](formats/textdata-effectsound.md)). The client
does the same: a call site gives a `SoundAddress`, and `audio_events::play` answers
it from the table.

- A handle without a row plays nothing, and logs nothing: the original's data is
  silent there too.
- A row's volume scales the effects channel; it does not replace it.
- Of several rows at one address, one is picked at random (`pick_variant`).

The events that play one (`AudioEventsPlugin`):

| Event | Handle | Note |
|---|---|---|
| A window opens or closes | `UI / SND_WINDOW_OPEN`, `SND_WINDOW_CLOSE` | through the client's window order, so no window plays it itself |
| The own character gains a level | `UI / SND_LEVUP` | the rows are keyed by race; the three agree, and a test holds that |
| An item is repaired, or a broken one mended | `SND_REPAIR`, `SND_REVIVE` | several items at once are one sound |
| A worn item breaks, or nearly | `SND_EQBREAK`, `SND_EQDANGER` | the table has the two files crosswise; the client plays the rows as they are |
| A quest is finished | `SND_QUEST_END` | |
| A potion is drunk | `SND_POTION` | a scroll is silent |
| HP or MP falls to the warning | `SND_WARNING` | once per drop; `hud.low_vitals_caution_percent` sets the warning, `hud.low_vitals_caution_sound` mutes the beep |
| The own character puts on a weapon or a job's suit | `ITEM / SND_EQUIP` | by weapon class or job; armour and accessories play nothing yet |
| An item falls to the ground in sight | `ITEM / SND_DROPITEM` | gold, a rare find, an elixir or a stone of the alchemist; the rest has no row. As loud from afar as from near |

A click on a window's button goes the same way: `sro_ui` writes `UiSound` and the
client plays it through `audio_events::play` (see
[`ui-windows.md`](ui-windows.md#sounds)).

### Our own cues

Three things have a short sound that is ours (`cues.rs`, `audio.own_cues`), because
the original is silent there and nothing else tells the player at once: a whisper, a
click on ground where nobody can stand, and a picture taken with Print Screen.
`scripts/make_cues.py` computes the files in `assets/sounds/`; nothing of the
original's sounds is in them. A feature writes a `Cue`. Without the key a whisper
plays `SND_QUEST`, if `audio.call_sounds` is on.

### Animations

A model's `.bsr` file carries sound tracks: a name such as `SND_RUN1`, a keytime in
milliseconds, an animation group and type
([`formats/bsr-jmxvres.md`](formats/bsr-jmxvres.md)). `animation_sounds/tracks.rs` reads
the playing clip's playhead every frame, and a track is due when the playhead crosses its
keytime (`sound_track_is_due`). So a clip that loops, a run or a walk, plays its steps
once per lap. A rig that the distance froze (`PausedAnimationGraph`) plays nothing, nor
does a body that is not drawn. While the effects row is muted the playhead mark still
moves, so turning it back on does not replay what passed.

`effectsound.txt` says what the name sounds like for who plays the animation: a player's
step goes by the ground (`nav/ground.rs`) and his blow by the weapon, a monster's blow by
its kind and its attack, a voice by the kind of who has it. All addresses are in
[`formats/textdata-effectsound.md`](formats/textdata-effectsound.md#what-an-animation-sounds-like).
A name without a row is silent and is said once in the log. Only characters in the game
have such sounds, those of the lobby and of the windows do not
[F OpenVSRO, e404152d5].

### Skills, blows and structures

A due track is a `WorldSound` message, and so is what something makes and none of its
animations holds:

- a skill (`skills/sounds.rs`): from the rows of `skilleffect.txt`, one sound when
  what a row shows begins and one when what it sends arrives, all at who uses the
  skill. Not heard yet: the end of a buff (`DEACT`) and the way to a far target
  (`WAIT`).
- a blow (`combat/hit_sounds.rs`): from the rows of `effectsound.txt`, 0.1 s after
  the hit. A player sounds like its skill, a monster like its kind and its attack. A
  shield that blocks and a wall that holds are heard at who is hit.
- a structure's stage (`player/structure.rs`), from its sound class.

They all take a voice (below).

### Zones: music and ambience

`regioninfo.txt` names the sectors of a zone and `effectenvsnd.txt` what the zone
sounds like (`assets/textdata/zonesound.rs`,
[`formats/textdata-regioninfo-effectenvsnd.md`](formats/textdata-regioninfo-effectenvsnd.md)).

- Music (`zone_bgm.rs`): the zone's track from `Music.pk2` on the music channel. It
  is keyed by the zone's name, so a step into the next sector of the same zone keeps
  the track, and a new zone swaps it. A zone without a track keeps the one that
  plays, and says so once in the log. A creature can bring the music of its fight, as
  the Roc does: it plays as long as he is in sight (`presence.rs`), and then the zone's
  track begins anew.
- Ambience (`zone_ambience.rs`): the zone's day or night list on the environment
  channel. An entry `0~0` is a bed that loops; any other range `a~b` is a one-shot
  every `a` to `b` seconds. Day and night come from the world clock the sky uses. A
  new zone or a change of day and night rebuilds the list; a step does not. One bed
  goes over into the next in 2.5 s, as long as the music takes to go; a bed that both
  lists have plays on.

### Other one-shots

A few features start a sound of their own through `spawn_sound` or
`audio_events::play`: thunder while it rains (`environment/precipitation.rs`), a
bomb that hits (`hud/splat.rs`), orbs that are drawn in (`combat/orbs.rs`), the
alchemy fuse (`hud/alchemy/glow.rs`), `hud/collection` and `features/missions`.

## Sound in the room

The sounds of animations, skills, blows and structures are heard from where their
entity stands; music, ambience and the UI play at the ear. The ear stands where the
character stands and turns with the camera (`place_ear`); without a character, at
login and in the character selection, it is at the camera. The mixer only places a
sound left or right. How loud it is comes from the distance (`rolloff`), by the
original's curve: full up to 100 units, then falling in decibels to 30 dB less at 300
units. From there on no sound starts. A playing sound follows its distance
(`follow_distance`). A `SoundDistanceFactor` on an entity makes its sounds carry
farther. The animations of a giant have one: over a height of 200 units the distance
counts 40 / height times [F OpenVSRO, e404152d5]. At most 32 of these sounds play at
once, and the nearest have the voices (`MAX_ANIMATION_SOUNDS`). The decision and its deviations are
[ADR 0021](adrs/adr-0021-positional-sound.md).

## Deviations from the original

| What | Original | Ours | Why | Switch |
|---|---|---|---|---|
| Master volume | none | a fourth row, 0–100; 100 plays as the original | one control for all three | the row itself (`master_volume`, saved in `user_settings.yaml` only) |
| Volume scale | not known; the file stores 30/50/50 | 0–100 percent | fits the stored values; the clamp stops a hand-edited file going past the file's level | none |
| Volume of a sound in the room | squeezes the distance curve above −30 dB | a share of the level at every distance | ADR 0021 | none |
| Voices | the sound card's | 32, the nearest | ADR 0021 | none |
| Zone music changes | ten steps down in 2.5 s, then the next track [F OpenVSRO, e404152d5] | the same as a smooth ramp (`music_fade`) | a step of 3 dB is heard as a stair | none |
| Zone ambience changes | a hard cut, and day or night only with the next zone [F OpenVSRO, e404152d5] | the beds go over into each other, at dawn and dusk too | a cut in the wind is heard as a fault | `audio.ambience_fades` for the fade |
| Without the focus | silent [F OpenVSRO, e404152d5] | everything goes on | two clients, or a look at a browser | `audio.in_background` |
| A whisper | silent [F OpenVSRO, e404152d5] | has a sound; calls are heard in the background | who looks elsewhere misses it | `audio.call_sounds` |
| A click on ground nobody can stand on, a picture taken | silent [F OpenVSRO, e404152d5] | a cue of our own | nothing else says that the click or the key was taken | `audio.own_cues` |
| Pitch of steps and hits | always the file's [F OpenVSRO, e404152d5] | up to 4% off | the same file many times sounds like a machine | `audio.pitch_spread` |
| Zone without music | not known | the track that plays goes on | silence would look like a fault | none |
| Ambience | not known | at the ear | the table gives a zone, not a place | none |
| Wall without a sound | silent | the blow is heard | not given in the code (`hit_sounds.rs`) | none |
| Low-HP/MP beep | under 30 %, once the player switches it on [F OpenVSRO, e404152d5] | under `hud.low_vitals_caution_percent` (30, and 0, which is off, with style original) | a warning that has to be found first warns nobody | `hud.low_vitals_caution_sound` |

## Tests

| Module | What the tests hold |
|---|---|
| `audio_events` | A row's volume scales the channel; a muted row starts no one-shot and a paused loop; a handle without a row is silent; both clicks and all three repairs can be picked; the level-up rows agree; the warning beeps once per drop of each gauge; weapon classes and job suits find their equip row. |
| `animation_sounds::tracks` | A track plays at the clip's start and once per lap; a player's step sounds like the ground, his blow like the weapon, the skill or the berserk, a monster like its kind and its attack; a row rests for everybody; a giant is heard from farther away; the lobby is silent. |
| `animation_sounds` | A sound is full up to 100 units and 30 dB down at 300, and none starts from there on but what carries farther; what is on the right is heard on the right; the mixer leaves the level to the distance; the ear is at the character and looks with the camera; a skill keeps its voice while who uses it is there; the nearest sounds have the voices. |
| `zone_bgm` | A step inside a zone keeps the track, a new zone swaps it; a zone without a track keeps the music. The music of a fight is heard as long as who brings it is there. |
| `zone_ambience` | A bed is never scheduled; a ranged entry is due only inside its window; a new zone and the dawn rebuild, a step does not; one bed goes as the other comes, a shared one plays on, and without fades it is at once; day and night follow the sun; a muted environment pauses the bed and drops the one-shots. |
| `options_audio` | Three channels and no voice channel; each reads and writes its own field; muting one leaves the others playing; the master is a fourth group without a mute. |
| `combat::hit_sounds` | A player sounds like what it strikes with, a monster like its kind and its attack; a shield and a wall are heard at who is hit; a blow on many is heard once. |
| `skills::sounds` | A sound waits for its time and goes with who makes it. |
