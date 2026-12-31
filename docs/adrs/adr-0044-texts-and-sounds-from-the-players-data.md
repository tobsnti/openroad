# ADR 0044: Texts and sounds come from the player's data

Date: 2026-09-29 (sounds), 2026-11-12 (refusals)
Status: Accepted

This ADR writes down what the client does; it decides nothing new. The places of
windows follow the same idea and have their own decision,
[ADR 0014](adr-0014-one-window-renderer.md).

## Context

The original keeps its texts and the choice of its sounds in tables, and its code names
only a key. The player has these tables in his own installation, in his language. A
sentence or a file name written into our code is a copy that nobody can check, and it
stays in one language.

## Decision

1. **Code names a key, and the data has the text.** The texts of the interface come from
   `textuisystem.txt` through the resource `Tables`
   ([`textdata.rs`](../../client/src/plugins/textdata.rs)).
2. **A server's refusal is a category and a code.** Whoever receives one writes the
   message `Refusal`. The rows in
   [`error_text.rs`](../../client/src/plugins/error_text.rs) turn it into a text key and a
   place on the screen. A code without a row shows nothing, as in the original.
3. **An event names a sound handle**, and `effectsound.txt` gives the file and its volume
   ([`audio_events.rs`](../../client/src/plugins/audio_events.rs)). A handle without a row
   is silent.
4. **A key stands with a short English text of our own**, for a player whose data does not
   have the key.

## Consequences

- The client speaks the language of the installation, and changed tables work without a
  change of code.
- Which code belongs to which key is not in the data. These rows are written by hand, and
  only for codes that the client can receive.
- If several rows fit one handle, the client picks one at random. That is our choice; the
  data does not say how the original picks.

## Alternatives

- **Our own sentences for the refusals**: one language, and other words than the player
  knows from the original.
- **Paths of sound files at the call**: the volume of the row would be lost, and of
  several files for one event only one would ever play.
