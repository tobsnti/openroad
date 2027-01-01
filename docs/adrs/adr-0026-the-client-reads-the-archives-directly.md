# ADR 0026: The client reads the archives directly, and a gap in them stops nothing

Date: 2027-01-01
Status: Accepted

This ADR writes down what the client does; it decides nothing new.

## Context

Everything that one sees and hears lies in five archives that the player has. They are not
without gaps: the tables name pictures and sounds that are in none of them. A scene waits for
all files that it has asked for. A single one that failed left the loading picture standing for
good, and no line of the log said why.

## Decision

1. **Each archive is a source of Bevy's assets**
   ([`sro.rs`](../../client/src/plugins/assets/sro.rs)), so `media://` and a path is an asset
   like any other. Nothing is unpacked and nothing is converted beforehand.
2. **A missing archive or key ends the start,** with a message that says what is missing and
   where the client looked.
3. **A missing picture or sound gets a placeholder**
   ([`fallback_reader.rs`](../../client/src/plugins/assets/fallback_reader.rs)): a picture in
   magenta, a sound of silence. For an icon it is the picture that the original shows then. The
   log names each such file once.
4. **Nothing else gets one.** A made-up table would be read as if it were true. It stays
   missing, and the log says so.

## Consequences

- The player's installation is enough. There is no step before the first start, and no second
  copy on the disk that grows old.
- A gap shows on the screen and in the log, and the game goes on.
- The client decodes the formats of the original at each start and while one plays. So the work
  has to be spread over the frames ([ADR 0054](adr-0054-ground-streams-in-budgeted-pieces.md)).
- The tool `pk2_unpack` is there to look into an archive, and to make the folder of tables for
  the server ([ADR 0022](adr-0022-the-server-reads-the-players-files.md)).

## Alternatives

- **Unpack and convert once.** Loading would be faster. It costs a long first start, twice the
  space, and a rule for when the converted files are too old.
- **Let a missing file fail.** This is what stopped the loading scene.
- **White instead of magenta.** Bevy shows white where no picture was set at all, so nobody
  could tell the two faults apart.
