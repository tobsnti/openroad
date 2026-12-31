# ADR 0048: Windows stand at the edges of the screen

Date: 2026-12-31
Status: Accepted

## Context

The original was made for screens around 1024 x 768. This client runs on screens of any
size, with an interface that is enlarged (`hud.hud_scale`), and the player can resize the
window at any time. A fixed point that is good on one screen puts a window over the
minimap, or outside, on another. The title bar is the only handle of a window: once it has
left the screen, the window cannot be fetched back.

## Decision

1. **A window has a rule, not a point.** Its `Stand`
   ([`window_positions.rs`](../../client/src/plugins/hud/window_positions.rs)) says right, left,
   left and halfway up, or middle. The rules are the original's
   `[F OpenVSRO, e404152d5]`. They are applied again when the screen changes.
2. **One rule is ours.** A window at the right also stays under the minimap and above the
   underbar. The original's rule covers the minimap on a small or enlarged screen.
3. **The player's place wins.** Once dragged, a window no longer follows its rule. For the
   windows the original remembers, the distance to the right and upper edge is saved when
   the title bar is let go.
4. **One system keeps every movable window within reach**, whatever moved it: a drag, the
   place it opens at, or a smaller screen. This has no switch.
5. **Snapping is an addition** and a key of the style
   ([ADR 0046](adr-0046-style-keys-for-deviations.md)). "Reset window places" forgets all
   saved places at once.

## Consequences

- A saved place needs no screen size next to it, and a window at the right stays there on a
  wider screen.
- A new window of the shared frame picks a `Stand` and needs no numbers.
- `wndpos.dat`, the original's file for places, is neither read nor written. It holds
  points from the upper left corner for one screen size.
- Windows of the window service take their place from the layout data
  ([rules](../ui-windows.md#where-a-window-stands)) and cannot be dragged yet.

## Alternatives

- **Fixed points, scaled with the screen.** Gaps would grow with the screen, and a window
  would still cover its neighbour on another aspect ratio.
- **Save a place for each screen size.** A player who changes the size often would place
  every window again each time.
