# ADR 0051: Water and buildings extend the standard material

Date: 2026-09-15 for water, 2026-12-27 for buildings
Status: Accepted

This ADR writes down what the client does; it decides nothing new.

## Context

Water needs refraction, moving ripples, reflection and a soft shore. A building needs its
light picture and the light of the hour. Bevy's `StandardMaterial` can do neither. It does
bring fog, lights, shadow maps, alpha modes, the depth prepass and transmission. A material
written from nothing would have to repeat all of that and follow every Bevy release.

## Decision

1. **Such a surface is an `ExtendedMaterial` over `StandardMaterial`.** The extension holds
   only what is new: its textures, its settings and a fragment shader. The shader fills
   Bevy's PBR input, changes it, and calls Bevy's lighting and fog.
2. **Water has two tiers with one material each.** The high tier uses the transmission of
   the base material. The low tier is a scrolling texture with alpha blending.
3. **The high tier marches its reflection itself.** Bevy's `ScreenSpaceReflections` need
   deferred rendering, which would drop the transmission.
4. **What changes every frame stays out of the materials.** Scrolling reads the shader
   clock. All buildings share one buffer with the light of the hour.

## Consequences

- Fog and shadow maps work on these surfaces without code of their own.
- A new hour rebuilds no material, so many buildings cost no more than one.
- The shaders depend on Bevy's shader interface. A Bevy update can break them, and the
  error comes only when the pipeline is built.
- Transmission copies the whole picture in every frame that shows water, however little
  of it is on screen. This is why the low tier must not use it.
- The same way serves rim, sheen and UV scroll (`client/src/assets/bmt`).

## Alternatives

- **A material of its own.** Right where nothing of the standard material is wanted: the
  sky, the clouds and the ground have one.
- **Bevy's `Lightmap` for buildings.** It holds the light in the picture alone, the same at
  every hour and on every side.
- **One water material with switches.** The tiers differ in render phase, not only in what
  the shader computes.
