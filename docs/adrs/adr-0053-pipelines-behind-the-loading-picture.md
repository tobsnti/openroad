# ADR 0053: Render pipelines are built behind the loading picture

Date: 2026-12-27, the look in every direction 2026-12-31
Status: Accepted

This ADR writes down what the client does; it decides nothing new.

## Context

Bevy builds a render pipeline when a camera first sees a mesh that needs it. The picture
stops for that time: single frames of 23 to 88 ms were measured when houses appeared after
loading. The first turn of the camera then paid again for everything behind the player.

## Decision

1. **The loading picture waits for the surroundings.** It goes when the ground, the player's
   body and every model within 600 units of the player stand. A model whose file is broken
   does not count. After 30 seconds the picture goes in any case.
2. **The world is drawn behind the loading picture.** Pipelines for what the camera sees are
   built there.
3. **One look in every direction.** In the frame in which the loading picture goes, the
   player's camera gets a frustum that holds everything, for one visibility check
   (`scenes/look_round.rs`). After the check the real frustum is back.
4. **It is the same camera.** A pipeline depends on the settings of the camera, such as MSAA
   and HDR. The camera of the game asks for exactly the pipelines it needs later.

## Consequences

- No list of materials or pipelines has to be kept. What stands around the player decides.
- Where pipelines are built within the frame (macOS), the loading picture stands until they
  are done.
- Loading takes longer. By how much is not measured.
- What appears later still brings its own pipelines: a new kind of effect, a monster, a
  region with other materials.
- The distance of 600 units is a choice of the client, not a value of the original.

## Alternatives

- **A list of all pipelines, built at the start.** It would have to follow every material and
  every setting, and it goes out of date silently.
- **A second camera that looks around.** Its settings could differ, and then it builds
  pipelines nobody uses.
- **Turn the camera behind the loading picture.** It takes several frames and moves what
  depends on the camera.
