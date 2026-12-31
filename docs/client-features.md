# Client features

A feature that a player can name, a trade or the honor list of the academies, has a
folder of its own in the client, `client/src/features/<name>/`, with one plugin. The app
reaches every feature through one plugin group. What a feature adds to the parts that
all features share, a window, a key or an entry of a context menu, it adds through an
extension point in `client/src/core/`, so no feature needs to know another. The reasons
are in [ADR 0016](adrs/adr-0016-feature-modules.md) (proposed); the server's side is
[`server-features.md`](server-features.md).

Most of the client is older than these folders. The windows of most features, with
their state, lie in `client/src/plugins/hud/<window>/`, and many of their packet
handlers in `client/src/plugins/net/`. They move one by one. `features/exchange/` is
halfway: the trade's state and handlers are there, but its window and the registration
of its handlers are still in `plugins/hud/exchange/`.

## A feature's folder

`mod.rs` holds the plugin and says in its first lines what the feature is. The rest is
a file for each subject: the state, the packets the feature reads, its window. Two
folders to look at:

- `features/honor_ranking/`: the list of the academies with the most honor, which the
  server sends at once (0xB478), and the window that shows it in pages. `mod.rs` keeps
  the list and reads the packet; `ui.rs` is the window, read from the player's
  `ifapprenticeshiphonorranking.txt`.
- `features/storage_room/`: the yes/no box before an item gives the bag or the
  storage more slots, in one file.

The tests sit at the end of each file, in `mod tests`.

## How a feature hangs itself in

1. Write the plugin. It derives `Default`, which `plugin_group!` asks of every entry.
   Shortened from `features/honor_ranking/mod.rs`:

   ```rust
   #[derive(Default)]
   pub struct HonorRankingPlugin;

   impl Plugin for HonorRankingPlugin {
       fn build(&self, app: &mut App) {
           app.init_resource::<HonorRanking>().add_systems(
               Update,
               on_list.run_if(in_state(SceneState::GameWorld)),
           );
       }
   }
   ```

2. Add two lines to `client/src/features/mod.rs`: the `mod`, and the plugin in
   `FeaturePlugins`. `main.rs` adds `FeaturePlugins` once (`add_client_plugins`), so it
   does not change. `FeaturePlugins` is a `plugin_group!` and not a tuple: a tuple of
   plugins ends at 15 entries, and a 16th fails the whole nested tuple with an error that
   names no type.

ADR 0016 gives a new feature at most five places per program outside its folders;
`features/mod.rs` is one of them.

A packet arrives as a message of its own type: `MessageReader<AcademyRankingResponse>`
reads 0xB478 in `Update`. The `packets!` table in `packets/src/lib.rs` registers a
message for every packet (`add_network_events`). A feature sends with `NetOut::send`
(`client/src/net/out.rs`). The packet's row says on which opcode and to which server it
goes, and a packet that only a server sends does not compile. Without a connection to
that server the packet is dropped.

The tables of the player's data are one resource, `Tables`
(`client/src/plugins/textdata.rs`). A refusal, from the server or from a check of the
feature's own, is written as a `Refusal` (`client/src/plugins/error_text.rs`); the
system messages show it in the original's words.

## Extension points

| What | The feature calls | The feature reads | Module |
|---|---|---|---|
| A window | `app.add_window::<W>()` | `UiCommand` | `sro_ui::windows`, see [`ui-windows.md`](ui-windows.md#adding-a-window) |
| A key the player can bind | `app.add_key_action(KeyAction { option })`, with the action's id in `OptionSet.csv` | `KeyActionPressed`, or `KeyActionsHeld` while the key is down | `core::keys` |
| A key the game binds for good: digits, Space, F-keys, arrows, modifiers | nothing | `FixedKeys` with a `FixedKey` | `core::keys` |
| An entry of the context menu | `app.add_context_entry(ContextEntry { id, label, target, order })` | `ContextChosen` | `core::context` |
| The player acts only with free hands | `app.hold_hands_while(condition)` while it keeps them busy | the condition `hands_are_free` on what acts | `core::hands` |
| The clip a body plays | `resolve_clip(library, &AnimInput { group, act })` | nothing | `core::animation` |

- A wrong id panics at start: a key action added twice, an id that `OptionSet.csv`
  does not have, a context entry whose id is taken.
- No key presses or holds anything while a text field has the focus.
- The key is the player's. The binding stays in `client/src/plugins/settings/keymap.rs`,
  and a feature never reads a `KeyCode`.
- The context menu (`client/src/plugins/hud/target_menu.rs`) shows the entries of every
  feature for its target, sorted by `order`. Every feature reads `ContextChosen` and
  keeps the choices with its own ids (`ContextChosen::is`). The one target today is
  another player (`TargetKind::Player`).
- `resolve_clip` knows the animation type ids and what stands in for a clip a body
  lacks: a type that the group of the weapon does not have comes from the group
  `default`.

ADR 0016 also names chat commands as an extension point. There is none yet: the chat's
input routes every `/` line itself (`client/src/plugins/hud/chat/input.rs`,
`SlashRoute`).

## Rules

**One feature uses another only through that one's `api`** (ADR 0016). On the client no
feature uses another today; what several need goes into `core/` as an extension point.
`make features` checks the uses for the server only (`xtask/src/features.rs` reads
`server/src/features`), so on the client no check holds the rule yet.

**A window is built from the layout data**, a feature's like any other
([`ui-windows.md`](ui-windows.md)). The ratchets in `scripts/ratchets.toml` count the ways
around the shared paths, in `client/src/features/` too. A count above its ceiling fails
`make ratchets`.

| Ratchet | Counts | The shared path |
|---|---|---|
| `rect_konstanten`, `val_px`, `abs_node` | rects and pixels in a window module | the layout data |
| `bsn_fensterbau`, `twodt_satz_api` | windows built with `bsn!`, or from the old `.2dt` record API | `add_window` |
| `ebene` | `GlobalZIndex(` beside `hud::layer` | a layer by its name in `hud::layer` |
| `tasten_direkt`, `esc_leser` | systems that read the keyboard, or Escape, themselves | `core::keys`; the Escape chain of `sro_ui::focus` (`hud::focus`) |
| `anim_type` | `ANIM_TYPE_` ids beside `core::animation` | `resolve_clip` |
| `media_pfad` | `media://` paths built by hand | `sro_textdata::media_path` |
| `audio_player` | sounds that start beside `audio_events::spawn_sound` | `spawn_sound` |
| `get_sender_ausserhalb_netzkern`, `roher_rahmen` | frames sent past `NetOut::send` | `NetOut::send` |

**A system of the net core runs without the HUD.** The netcheck harness builds
`MinimalPlugins` and `NetworkCorePlugin` only, and Bevy does not skip a system whose
resource is missing: it panics the schedule. So a system under `client/src/plugins/net/`
that wants a HUD resource takes it as `Option<Res<_>>`, or the reporting moves into a HUD
system behind a message (AGENTS.md).

## Checks

- `make ci` builds and runs the tests. Two of them build the app without a window and
  run its systems. `client/src/app_start.rs` adds the plugins `main` adds and ticks
  them; without the player's PK2 files it stays at the loading step.
  `client/src/plugins/hud/window_smoke.rs` adds the HUD and `FeaturePlugins` and enters
  the world. A system that runs there and takes a resource nobody registered panics,
  and the panic names the system.
- The smoke `NETCHECK=1 cargo run -p client` (`make netcheck`, about 40 seconds) logs in
  and joins the world with no window, with the account of `dev_fast_login` in
  `config.yaml`, and dumps every packet. AGENTS.md asks for it before a change to the
  net layer or the login/join path is merged; `NETCHECK_ACTIONS=1` adds the action
  path.
