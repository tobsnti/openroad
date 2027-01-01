# ADR 0054: The ground streams in pieces, with a budget per frame

Date: 2026-09-16, last changed 2026-12-08
Status: Accepted

This ADR writes down what the client does; it decides nothing new.

## Context

The world is far larger than what fits in memory, and the original has no loading picture
between its regions. When the player crosses a region line, a whole row of regions comes
and another one goes. Done in one frame, this stopped the picture for 208 ms. A busy region
holds about a thousand entities.

## Decision

1. **A ring of regions around the camera is loaded.** Its size follows the view range
   (ADR 0012).
2. **Every step has a budget per frame:** building ground meshes, placing objects, tearing
   regions down, and uploading to the GPU. The first three are in `graphics.streaming`.
   What does not fit waits for the next frame.
3. **Tearing down counts entities, not regions.** A region that goes is hidden at once and
   then removed one object at a time, 512 entities per frame by default.
4. **Regions go one ring later than they come.** Walking to and fro over a line builds
   nothing anew. Decoded files are kept for 30 seconds more.
5. **Ground tiles lie in texture arrays.** The shader picks a layer. All regions share the
   arrays.

## Consequences

- With budgets for placing and removing, the worst frame at a region line fell from 208 to
  58 ms. Counting entities later cut the ECS part of it from 1.6 to 3.1 ms down to 0.8 to
  1.3 ms. See `docs/perf-remote.md`.
- Objects appear over several frames. The fog has to hide the edge of the ring.
- An object on the border belongs to several regions. When one of them goes, its neighbours
  place their shared objects again.
- All tiles of an array need one size and format. The loader brings the few others to it.
- The client starts on GPUs that cannot index single textures per pixel (ADR 0011).

## Alternatives

- **Budget by region count.** It was used before. Two towns could still fall on one frame.
- **Binding arrays for the tiles.** They were used before. GPUs older than about 2016 do not
  have them, and the client could not start there.
- **Load everything at the start.** Too much memory, and a long wait.
