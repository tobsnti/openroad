# Server features

What the server does with a client's request is a function in the module of that request.
The module registers the function with the registrar (`server/src/registrar/`), and the
world calls it. The reasons are in [ADR 0015](adrs/adr-0015-server-runtime.md) and
[ADR 0016](adrs/adr-0016-feature-modules.md).

## How a module registers its handlers

1. Write the handler. The type of its third parameter is the packet, and the packet fixes
   the opcode. The signature follows from what the client is owed:

   | The client | Handler | Method |
   |---|---|---|
   | gets the frames the handler sends | `fn(&mut World, SessionId, P) -> Result<(), Reason>` | `handle` |
   | expects no answer | `fn(&mut World, SessionId, P)` | `handle_silent` |
   | waits, locked, for one answer | `fn(&mut World, SessionId, P) -> A`, and `fn() -> A` for the refusal | `handle_locked` |

   A `Reason` says why the server did not act. It is reported to the operator, not to the
   client.

2. Register it with the session phases in which it is called. `server/src/npc.rs`:

   ```rust
   pub(crate) fn register(r: &mut Registrar) {
       r.handle(select, Phases::GAME);
       // Outside the game the client was shown no NPC, which `talk` refuses.
       r.handle_locked(talk, talk_refusal, Phases::ANY);
       r.handle(close, Phases::GAME);
   }
   ```

3. A new module gets one line in `server/src/features/mod.rs`:

   ```rust
   npc::register(r);
   ```

The packet needs a `c2s` row in the opcode table (`packets/src/lib.rs`). Without it the
registration does not compile.

## What happens before the handler is called

The registrar reads the body strictly: a field that cannot be read or a byte left over is
a refusal. Then it checks the session's phase. If either fails, the handler is not called
and the reason is reported; a locked request is also answered with its refusal, so the
client is never left waiting.

Two handlers for one opcode panic when the server starts.

A test needs no socket: it gives the world a frame with `World::receive` and looks at the
answers with `World::take_frames` (`server/tests/npcs.rs`).
