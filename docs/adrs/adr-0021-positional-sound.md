# ADR 0021: Positional sound and the distance curve

Date: 2026-12-30
Status: Proposed

This ADR writes down what the client does since 2026-12-27 (the ear and the curve) and
2026-12-28 (skills, blows and structures share the voices); it decides nothing new.

## Context

The original plays its sounds through DirectSound. A model's sound tracks
(`.bsr` Sound entries) carry DirectSound's 3D parameters, and they are the same in
the whole corpus: a minimum distance of 10 and a maximum distance of 100 units.
Inside the minimum a sound plays at full level. From there it falls with the inverse
of the distance, and at the maximum the curve stops falling: everything farther away
stays 20 dB down. Only 533 of the 22,051 sound buffers are marked 3D; the others are
panned in 2D. How many sounds play at once is up to the sound card.

openroad plays its sounds through Bevy's audio (rodio), which places a sound left or
right and lowers it by the inverse square of the distance, a curve that cannot be set.

## Decision

All in `client/src/plugins/animation_sounds.rs`:

1. **Every sound of an animation, a skill, a blow or a structure is heard from where
   its entity stands**, not only the 533 marked ones. The sound is a child of its
   entity and follows it. Music, zone ambience and the UI stay at the ear.
2. **The ear stands where the character stands and turns with the camera**
   (`place_ear`). The camera is about 70 units behind him: an ear there would hear
   his own steps as far away as everybody else's. Without a character (login,
   character selection) the ear is at the camera.
3. **The level comes from the distance, by DirectSound's curve with the data's own
   10 and 100** (`rolloff`, `SOUND_MIN_DISTANCE`, `SOUND_MAX_DISTANCE`). Bevy's mixer
   is scaled so that every sound we hear lies within its full-level radius
   (`SPATIAL_SCALE`): it only places a sound left or right, and the level is ours
   alone.
4. **Beyond 100 units a sound fades out, to nothing at 200**
   (`SOUND_CULL_DISTANCE`), and beyond 200 no sound starts. So none of them breaks
   off. A playing sound follows its distance (`follow_distance`).
5. **At most 32 of these sounds play at once, the nearest**
   (`MAX_ANIMATION_SOUNDS`). The character's own are always among them: he is where
   the ear is. The others do not start, or stop; they are not queued, because a step
   heard late is worse than one not heard. 32 is the voice count of the sound cards
   the original was written for, not a value from its data.

## Limits

- The 3D mark of a Sound entry lies in its config header, which the track scanner
  (`parse_sound_mods`) does not keep; it anchors on the innermost track. Honouring
  the mark needs the scanner to keep the header first.
- An entity without a place plays its sound at the ear.
- There is no switch back to the original's 2D sounds or to its distance curve.

## Alternatives

- **Only the 533 marked buffers in 3D**, as the original: waits on the scanner
  (Limits). A monster's step that comes from the monster is what a player expects.
- **DirectSound's curve without the fade**: a sound would break off at the distance
  where no sound starts any more. Without that distance, every step of a distant
  crowd would cost an entity, a decoder and a mixer voice.
- **The ear at the camera**: the character's own steps would sound as far away as
  anybody's.
- **A queue for the sounds over 32**: a step that is heard late is worse than one
  that is not heard.

## Consequences

- A crowd far away costs nothing, and a crowd nearby at most 32 voices.
- Sounds the original plays in 2D, a monster's steps among them, come from their
  place.
- Far sounds are quieter than in the original: from 100 units on they fade, where
  the original's stay at 20 dB down.
- The tests in `animation_sounds.rs` hold the curve
  (`a_sound_is_full_beside_him_and_falls_like_directsound`,
  `a_sound_fades_out_before_we_stop_playing_it`), the mixer
  (`the_mixer_leaves_the_loudness_to_the_rolloff`), the ear
  (`the_ear_is_at_the_character_and_looks_with_the_camera`) and the voices
  (`the_nearest_sounds_have_the_voices`).
