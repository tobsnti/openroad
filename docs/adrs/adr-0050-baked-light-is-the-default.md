# ADR 0050: Baked light is the default, characters may shade it

Date: 2026-12-27, the mode `hybrid` 2026-12-31
Status: Accepted

This ADR writes down what the client does; it decides nothing new.

## Context

The files of the game bring finished light. The ground has a lightmap per region, and
nearly every part of a building has a light picture with the shadows on it and the lamps
next to it. Light computed at run time looks different and costs more. But baked light
knows nothing of what moves: characters have no real shadow in it.

## Decision

1. **`graphics.render_mode: vanilla` is the default.** The ground shows its tiles times the
   lightmap. A building shows its texture times its light picture times the light of the
   hour. The Sun casts nothing, and characters stand on round shadows, as in the original.
2. **`hybrid` adds shadows of characters to the same picture.** The Sun is there with
   illuminance 0. Bevy still renders its shadow maps, and it adds no light to anything.
   It stands where the baked shadows say it does.
3. **The shadow is a cap, not a factor.** Where a character stands in the sun's way, the
   baked light is limited to the sky's share of the hour's light. One shader function,
   `baked_shade.wesl`, does it for the ground and for buildings.
4. **The same ten characters** get a round shadow or a shadow in the maps. They are chosen
   once, in `shadow_circle.rs`. The list of casters is cut down to them; the meshes of
   buildings are not marked.
5. **`pbr` is the third mode.** It leaves the baked light out and lights the scene by the Sun.

## Consequences

- The default look is that of the original, and the default pays for no shadow map.
- A place that is already dark is not darkened twice. At night the shadow fades with the
  sun's part of the profile.
- In `hybrid` buildings cast no shadow on characters. Figures keep the ambient light.
- Inside dungeons `hybrid` has no shadow maps, and the round shadows come back.
- The sun of the buildings does not move. Nothing tells whether the original moves it, so
  this is a choice of the client (ADR 0009).
- A new material outdoors has to work in all three modes.

## Alternatives

- **Only light at run time.** It throws away the light the files bring and costs more on
  old GPUs. It stays as `pbr`.
- **Multiply the baked light by the shadow.** A baked shadow under a character's shadow
  would become darker than either.
- **Mark buildings with `NotShadowCaster`.** The camera and the nameplates read that marker
  to find what stands in the way, and would look through buildings.
