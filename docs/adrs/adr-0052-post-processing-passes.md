# ADR 0052: Picture controls and edge smoothing are passes of their own

Date: 2026-10-23 for sharpening, 2026-12-31 for smoothing and picture controls
Status: Accepted

This ADR writes down what the client does; it decides nothing new.

## Context

Players want to set brightness, contrast and saturation, and to choose how edges are
smoothed. These settings must not change the windows. They must cost nothing when unused,
because the client also runs on old GPUs (ADR 0011).

Bevy's `ColorGrading` works inside tonemapping. The client has no tonemapping curve by
default, and the shaders of the effects never apply one. Effects would keep their colours
while the world around them changes.

## Decision

1. **Work on the finished world.** Each setting is a full-screen pass on the world camera,
   after everything is drawn: edge smoothing, then sharpening, then picture controls.
2. **`graphics.edge_smoothing` is one key:** `off`, `fxaa` or `smaa`. Two at once cannot
   be set.
3. **`graphics.sharpening`** is Bevy's contrast adaptive sharpening. It brings back detail
   that smoothing blurs.
4. **`graphics.picture`** is one pass of the client for all three values
   (`camera/picture.rs`).
5. **Neutral means no pass.** At 1.0, 1.0 and 1.0 the camera carries no component for it.
6. **The UI camera draws later** and has none of these passes.

## Consequences

- All settings apply at once, without a restart.
- Ground, figures and effects change alike. Windows and HUD keep their colours.
- Each pass that is on costs time per pixel. Presets and styles choose the smoothing by what
  the machine can carry (ADR 0012).
- With a render scale below 1.0 the passes run before the picture is stretched, so part of
  the sharpening is softened again.
- The original has no post-processing. This is a wanted deviation (ADR 0009).

## Alternatives

- **`ColorGrading`.** Needs a curve and misses the effects, see above.
- **The values in every material.** Every shader would have to know them, also those of Bevy.
- **Only MSAA.** It smooths the edges of meshes, not those inside cut-out textures, and it
  costs memory. It stays as a setting of its own.
