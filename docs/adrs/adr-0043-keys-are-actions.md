# ADR 0043: Keys are actions, and rest while a field has the keyboard

Date: 2026-12-28
Status: Proposed

This ADR writes down what the client does; it decides nothing new.

## Context

The player can bind the actions of the original's key map to other keys. When this was
decided, 54 systems read the keyboard on their own. Each of them had to ask for the bound
key, and each had to know when the player is typing. A system that forgets the second
opens its window at a letter typed into the chat.

## Decision

All in [`core/keys.rs`](../../client/src/core/keys.rs):

1. **A feature names an action, not a key.** It adds the action by its id in
   `OptionSet.csv` with `add_key_action` and reads `KeyActionPressed`. For an action that
   lasts while the key is down it asks `KeyActionsHeld`.
2. **One system reads the keyboard for all of them** and asks the settings which key an
   action has.
3. **Keys that nobody can bind have names too**, in `FixedKey`.
4. **Nothing is pressed or held while a field has the keyboard.** `FieldFocus` in
   [`sro_ui/src/focus.rs`](../../sro_ui/src/focus.rs) says so: a text field has the focus,
   or the focus is inside an open modal window.
5. **Escape and Enter are no actions.** They go through one chain in `sro_ui::focus`, so
   that one press does one thing.

## Consequences

- A key bound anew works everywhere at once, and no feature has a guard for typing.
- An id that the key map does not have, or an action added twice, panics at the start.
- The ratchet `tasten_direkt` in
  [`scripts/ratchets.toml`](../../scripts/ratchets.toml) counts the systems that still
  read the keyboard themselves. It may only fall. Its `ohne` list names the files that
  may, such as the page where keys are bound.

## Alternatives

- **A shared run condition "nobody is typing" on every system**: it can be forgotten, and
  the system still has to look up its key.
- **Guarding text fields only**, as at first: in a modal window Tab moves the focus from
  the text field to a button, and the next letter would be a shortcut again.
