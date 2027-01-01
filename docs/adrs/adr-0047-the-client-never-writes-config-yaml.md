# ADR 0047: The client never writes config.yaml

Date: 2026-12-29
Status: Accepted

## Context

A value can be set in two ways: by hand in `config.yaml`, and with a click in the options
window. `config.yaml` is a file a person writes, with comments and with keys left out on
purpose, so that they follow the preset. A client that writes it back would lose the
comments and pin every key. A click still has to survive a restart, and the player must be
able to take it back.

## Decision

1. **`config.yaml` is read only.** What the player changes in the client goes into
   `user_settings.yaml`.
2. **A saved choice is laid over the config** at the start and on every change of the
   options. It wins over `config.yaml`.
3. **Only what was clicked is saved.** A row that was never touched shows the value in
   effect, wherever it comes from.
4. **A choice can be taken back.** The client remembers what the config said before the
   choice, and puts that back when the choice is removed.
5. **One list says which plain values can be chosen this way:** the enum `Extra` in
   [`settings/extras.rs`](../../client/src/plugins/settings/extras.rs). A choice is saved under
   the path of its config key. The rows of the original's video options keep their own
   numbers ([ADR 0012](adr-0012-graphics-presets-and-view-range.md), point 6).

## Consequences

- Deleting `user_settings.yaml` brings back exactly what `config.yaml` says, together with
  the defaults of everything else the player set in the client.
- An edit in `config.yaml` can seem to do nothing, because a saved choice covers it. The
  options window shows the value in effect.
- A new option in the window needs a config key and a variant of `Extra`, not a place of
  its own to save to.
- Systems read `ClientConfig` only. They do not know whether a file or a click set a value.

## Alternatives

- **Write the changed key back into `config.yaml`.** One file, but it needs an editor for
  YAML that keeps comments, and two writers for one file.
- **Save the whole config as the player's file.** Then a later change of a preset or a
  default would never reach that player.
