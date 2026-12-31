# ADR 0040: Scenes are states, and leaving one cleans up

Date: 2026-09-15 (first in this repository), written down 2026-12-31
Status: Proposed

This ADR writes down what the client does; it decides nothing new.

## Context

The client shows one thing at a time: the loading screen, the login with the character
selection, or the world. The player goes back and forth between them. A restart leads
from the world to the character list, and the next character enters the world in the
same process. Whatever the first one leaves behind, an entity or a resource, the second
one would see.

## Decision

1. **What is on the screen is one Bevy state**, `SceneState`
   ([`scenes/mod.rs`](../../client/src/scenes/mod.rs)). A system of a scene runs with
   `run_if(in_state(..))`.
2. **The steps inside a scene are a sub-state.** The login scene has `IntroV2State`
   ([`scenes/intro_v2/mod.rs`](../../client/src/scenes/intro_v2/mod.rs)), which exists
   only while the scene does.
3. **A screen is a scene of its own only if it has its own stage.** Character creation
   is a sub-state: it shares the terrain, the camera and the connection to the agent
   server with the character list.
4. **Whoever sets something up for a scene removes it when the scene ends.** An entity
   carries `DespawnOnExit(..)` or is removed in `OnExit(..)`; a resource is reset in
   `OnExit(..)`. There is no central clean-up that knows every feature.

## Consequences

- A feature's clean-up lies next to its setup and goes when the feature goes.
- Nothing finds a forgotten clean-up by itself. The features that hold state of a
  character test it, for example `leaving_the_world_drops_the_zone_weather` in
  [`weather.rs`](../../client/src/plugins/environment/weather.rs).
- A teleport stays in `GameWorld`, so nothing is cleaned up by `OnExit`.
- Workbenches without a server are further values of `SceneState`, and `SCENE=<name>`
  starts one.

## Alternatives

- **Character creation as a scene of its own**: the change would tear down the terrain,
  the camera and the connection, and build them again for the same picture.
