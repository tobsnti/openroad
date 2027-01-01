# ADR 0045: A window says what it shows, the service writes what changed

Date: 2026-12-28
Status: Accepted

## Context

[ADR 0014](adr-0014-one-window-renderer.md) makes a window a description: a layout from
the data and a pure function `bind`. It leaves open how the result of `bind` gets onto
the screen. Windows built in code do this by hand. Each has systems that look for their
own nodes and update them, or it is torn down and built anew. A state that one of those
systems forgets stays on the screen.

## Decision

1. **`bind` describes the whole window for a state.** It names each control by its name in
   the layout and says what the control shows. It does not see the previous state, the ECS
   or the network.
2. **One generic system writes it.** `apply_bind`
   ([`sro_ui/src/apply.rs`](../../sro_ui/src/apply.rs)) is registered by `add_window`. It
   runs `bind` when the state changed, when the window was just built, and when a grid has
   just made its cells.
3. **Only differences are written.** The root keeps the last result (`LastBind`). An
   operation equal to the one at the same place in the last result is skipped.
4. **`bind` names the same controls in the same order for every state.** So the place in
   the list is the comparison, and no search is needed.
5. **A wrong name is reported, not fatal.** A name the layout does not have warns once per
   window and name.

## Consequences

- A window is tested without an app: a state in, a list of operations out.
- A feature changes its state and is done. It does not have to know whether its window is
  open.
- Any change of the state resource runs the whole `bind`. State that changes every frame
  should not share a resource with a large window.
- A control that `bind` names for one state only keeps its last look in the others. So
  `bind` has to set it in every state.
- `Bind` has operations for rows, a selection and a text key that `apply_bind` does not
  write yet. It warns when one is used.

## Alternatives

- **Each window updates its own nodes.** That is what the windows built in code do. It
  repeats the lookup in each window, and a forgotten case shows old data.
- **Build the window anew on each change.** Simple, but it loses hover, focus and a drag
  that is under way.
- **Write every operation each time.** Correct as well, but every write marks a component
  as changed, and Bevy then lays out text and nodes that look the same as before.
