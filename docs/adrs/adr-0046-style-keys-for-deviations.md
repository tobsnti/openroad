# ADR 0046: A deviation in look or feel is a key of the style

Date: 2026-12-31
Status: Accepted

## Context

[ADR 0009](adr-0009-clone-not-replica.md) allows a deliberate deviation from the original.
Many are matters of taste: windows that fade, edges that snap, softer particles. Some
players want the original without them. One switch for each, found one by one in a long
file, does not give them that. The quality presets cannot do it either: they say what a
machine can carry, not how the client looks.

## Decision

1. **One key, `style`, chooses the look:** `modern` (the default) or `original`.
2. **A style is a compiled-in layer of config keys**, in
   [`config/styles/`](../../client/src/plugins/config/styles). Each deviation it covers is an
   ordinary config key, so a player can also set it alone in `config.yaml`.
3. **Both files set the same keys.** `modern` has the addition on, `original` off, with a
   comment that says what the original does.
4. **A preset may switch an addition off, never on.** Where the two layers stand in the
   stack is in the amendment of
   [ADR 0012](adr-0012-graphics-presets-and-view-range.md).

Tests in [`style.rs`](../../client/src/plugins/config/style.rs) hold points 3 and 4. The one
exception to point 3 is `graphics.edge_smoothing`: set in `original`, it would undo the
`off` of the low presets.

## Consequences

- The file `original.yaml` is the readable list of what is switched off for the original's
  look.
- A new deviation of this kind costs one key, one line in each file and the `if` that reads
  it. Both paths have to keep working.
- A deviation that is a repair and not a taste gets no key. Windows that always stay within
  reach ([ADR 0048](adr-0048-windows-stand-at-edges.md)) are an example.
- The style is read at the start, so a change needs a restart.

## Alternatives

- **A Cargo feature for each deviation.** The player would need another build to compare.
- **`if style == original` in the code.** It saves the keys, but the player could take only
  all or nothing, and the list of deviations would be spread over the code.
- **Put the look into the presets.** Then a strong machine could not have the original's
  look at full detail.
