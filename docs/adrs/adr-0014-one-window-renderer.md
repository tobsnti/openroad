# ADR 0014: One window renderer for all windows

Date: 2026-12-22
Status: Proposed

## Context

Windows are built by hand today. Of 65 windows in the client, 48 position their
children with hand-written rectangles: about 630 rect constants and about 770
`Val::Px` literals in window-building code. Each window has its own layout code,
its own tooltip path and its own sound hookup. Every new window repeats this work,
and every constant is a number nobody can check against data.

The original client keeps window layout in data. Two formats cover it:

- `resinfo` files: about 3,700 control blocks. A set of 51 base classes in nine
  groups covers 94 % of them.
- 2DT files: 20 control types, positions stored in screen coordinates.

Both fit one tree model. In the current resinfo reader, `#ifdef` is not resolved
correctly: it yields 138 blocks too many and 13 duplicate sections.

## Decision

1. **One layout tree.** A Bevy-free crate `sro_layout` reads resinfo (with `#ifdef`
   resolved against `config/define.txt`), 2DT (screen coordinates converted to
   parent coordinates) and our own layout files into the same tree. Our own files
   use the resinfo text format and are written by us, not copied from the original.
   The window registry comes from `ginterface.txt`.
2. **One renderer.** A Bevy crate `sro_ui` builds Bevy UI from the tree: the
   widget set, skins with UV and nine-slice frames, scaling through `UiScale`
   from the original design space, and one window service (open, close, raise,
   always-on-top, remember position), one tooltip path, one sound path. `sro_ui`
   knows no feature, so a feature cannot leak into it. It extends the existing
   `hud/layout.rs` interface additively; that path stays as a re-export.
3. **A window is a description, not code.** `WindowSpec` = layout id + a pure
   `bind(&State, &mut Bind)` function that fills controls by name. All input goes
   out as one message, `UiCommand { control, kind }`, with kind click, drag, drop
   or text. Bind functions are testable without Bevy.
4. **Binding key.** resinfo controls bind by control name (unique per section after
   `#ifdef`). 2DT controls bind by ID path (grandparent, parent, ID, then n-th
   occurrence): names are empty in 1,616 of 2,312 records, so names cannot be a key.
   No mixing within one file.
5. **No exceptions.** Login and character selection get layout files in the repo
   too. Texts our own windows need are in a file with the format of
   `textuisystem.txt` (keys prefixed `ORUI_`), read by the same text service.
   `bsn!` is not used for windows.

Where we deviate from the original (our own layouts for pre-game windows, our own
texts), the reason is one source of truth and one code path for all windows
(ADR 0009).

## Consequences

- New windows cost a layout file plus a bind function. Rect constants and
  `Val::Px` in window code are counted by a ratchet that may only go down.
- The 169 existing window classes need their own logic moved into bind functions
  and the feature model. During the move old and new windows exist side by side.
- A window that needs a widget the renderer lacks adds a building block to the
  renderer first. A feature may carry its own block only with the reason stated in
  code. If a new `window.rs` grows to half the size of the old `ui.rs`, a block is
  missing.
- Tests: a headless test builds every layout file into a tree without error;
  bind functions are tested without Bevy. Visual checks are done by hand against
  the original UI; the images stay local and the PR text states the result in words.
- Target: after the first slice at least five windows run through the renderer;
  the rest follow per feature group.
- Reverting: a single window may keep its own code with the reason stated.
