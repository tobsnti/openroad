# ADR 0021: Positional sound and the distance curve

Date: 2026-12-30, the curve revised 2026-12-31
Status: Accepted

This ADR writes down what the client does; it decides nothing new.

## Context

The original works out itself how loud a sound of the world is, and does not leave it to
DirectSound [F OpenVSRO, e404152d5]. Its ear is at the point the camera looks at, which is
the character, and turns with the camera. A sound is at full level up to 100 units from
the ear and falls in decibels to 30 dB less at 300 units; from there on none starts. The
volume of the options and that of the sound itself squeeze this range. How many sounds
play at once is up to the sound card.

The sound tracks of the models (`.bsr` Sound entries) carry a file and 3D parameters of
DirectSound, 10 and 100 units for all of them. The game uses neither: a track is a name
to it, and `effectsound.txt` says what it sounds like.

openroad plays its sounds through Bevy's audio (rodio), which places a sound left or
right and lowers it by the inverse square of the distance, a curve that cannot be set.

## Decision

All in `client/src/plugins/animation_sounds.rs`:

1. **Every sound of an animation, a skill, a blow or a structure is heard from where
   its entity stands.** The sound is a child of its entity and follows it. Music, zone
   ambience and the UI stay at the ear.
2. **The ear stands where the character stands and turns with the camera**
   (`place_ear`), as in the original. Without a character (login, character selection)
   it is at the camera.
3. **The level comes from the distance, by the original's curve** (`rolloff`,
   `SOUND_FULL_DISTANCE`, `SOUND_CULL_DISTANCE`, `SOUND_FLOOR_DB`). Bevy's mixer is
   scaled so that every sound we hear lies within its full-level radius
   (`SPATIAL_SCALE`): it only places a sound left or right, and the level is ours
   alone. A playing sound follows its distance (`follow_distance`).
4. **The volume is a share of the level at every distance.** It does not squeeze the
   curve as in the original: all volumes of the client apply in one place
   (`audio_events::spawn_sound`).
5. **At most 32 of these sounds play at once, the nearest**
   (`MAX_ANIMATION_SOUNDS`). The character's own are always among them: he is where
   the ear is. The others do not start, or stop; they are not queued, because a step
   heard late is worse than one not heard. 32 is the voice count of the sound cards
   the original was written for, not a value from its data.

## Alternatives

- **DirectSound's curve with the 10 and 100 units of the tracks**, as the client had it
  until 2026-12-31: a sound was 20 dB down where the original still plays it in full.
- **The ear at the camera**: it is about 70 units behind the character, so his own steps
  would sound as far away as anybody's.
- **A queue for the sounds over 32**: a step that is heard late is worse than one
  that is not heard.

## Consequences

- A crowd far away costs nothing, and a crowd nearby at most 32 voices.
- With the volume turned down, a far sound gets quieter by as much as a near one; in the
  original it keeps more of its level.
- The tests in `animation_sounds.rs` hold the curve
  (`a_sound_is_full_up_to_100_units_and_30_db_down_at_300`,
  `nothing_starts_from_300_units_on_but_what_carries_farther`), the mixer
  (`the_mixer_leaves_the_loudness_to_the_rolloff`), the ear
  (`the_ear_is_at_the_character_and_looks_with_the_camera`) and the voices
  (`the_nearest_sounds_have_the_voices`).

## Amendment (2027-01-01): what was built

All of it is there as decided. Two things came with it:

- **The animations of a giant are heard from farther away** (`giants_carry_farther` in
  [`tracks.rs`](../../client/src/plugins/animation_sounds/tracks.rs)), as in the original.
- **A step and a hit differ a little in pitch each time** (`audio.pitch_spread` in
  [`config.example.yaml`](../../config.example.yaml)). That is an addition of ours, and 0.0 turns it
  off.
