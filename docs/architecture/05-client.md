# The client

The client is the program the player sees: a Bevy app in the crate `client`. It opens the
archives of the player's own Silkroad installation, connects to a server, and draws the
world and the windows. It ships no game data
([ADR 0004](../adrs/adr-0004-user-supplied-assets-and-install-location.md)), and the
server decides what happens in the world; the client asks and shows.

## The crates it is built from

```mermaid
flowchart TB
  client["client<br>the app"]
  subgraph L2["Level 2: with Bevy"]
    ui["sro_ui<br>windows on Bevy UI"]
    pk2["bevy_pk2<br>archives as asset source"]
  end
  subgraph L1["Level 1: data, no Bevy"]
    layout["sro_layout<br>window layouts"]
    nav["sro_nav<br>walking"]
    text["sro_textdata<br>reference tables"]
    formats["sro_formats<br>file formats"]
  end
  subgraph L0["Level 0: the wire, no Bevy"]
    packets["packets<br>types and opcodes"]
    net["sro_net<br>frames, encryption"]
  end
  client --> L2
  client --> L1
  client --> L0
  ui --> layout
  ui --> text
  pk2 --> formats
  nav --> formats
  layout --> text
  formats --> text
  text --> packets
```

A crate uses only crates of its own level or a lower one.
[`xtask/layers.toml`](../../xtask/layers.toml) holds the levels and `cargo xtask layers`
checks them. The lower two levels build without Bevy, because the server and the tools
use them too. Where the client needs Bevy traits on those types, it turns on the `bevy`
feature of `packets` and `sro_textdata`
([`client/Cargo.toml`](../../client/Cargo.toml)).
The launcher ([`launcher/`](../../launcher)) is a program of its own that starts the client.

## From `main` to the first picture

[`main.rs`](../../client/src/main.rs) does its work in this order:

1. Install the crash report, so that a panic writes a file
   ([`crash.rs`](../../client/src/crash.rs)).
2. Read the player's saved options, then `config.yaml`. Plugins ask the configuration
   while they are built, so it has to exist before the app does.
3. With `NETCHECK` set, run the [headless net run](#the-headless-net-run) and stop here.
4. Open the five archives. A missing archive or key ends the start with a small window
   that says what is missing ([`start_error.rs`](../../client/src/start_error.rs)).
5. Build the app: the archives as asset sources first, then Bevy's `DefaultPlugins`,
   then `add_client_plugins`.
6. Run. The first scene is `Loading`: it shows the loading screen, reads the tables and
   opens the connection to the gateway server.

`add_client_plugins` is a function of its own because the test
[`app_start.rs`](../../client/src/app_start.rs) calls it too. The test starts the same
plugins without a window, so a system that asks for a resource nobody registered fails
there and not at the player's.

## Scenes are states

What is on the screen is one state, `SceneState`
([`scenes/mod.rs`](../../client/src/scenes/mod.rs)). The login scene has a sub-state,
`IntroV2State` ([`scenes/intro_v2/mod.rs`](../../client/src/scenes/intro_v2/mod.rs)),
which exists only while that scene does.

```mermaid
stateDiagram-v2
  [*] --> Loading
  Loading --> IntroV2 : "fonts and login art loaded"
  state IntroV2 {
    [*] --> Prepare
    Prepare --> Splash
    Splash --> LoginForm : "click"
    LoginForm --> ServerSelection
    ServerSelection --> LoginForm
    LoginForm --> CharacterList : "agent login accepted"
    CharacterList --> LoginForm : "cancel"
    CharacterList --> RegionSelect : "create"
    RegionSelect --> CharacterList : "cancel"
    RegionSelect --> CharacterCreate
    CharacterCreate --> CharacterList
  }
  IntroV2 --> GameWorld : "join accepted"
  GameWorld --> IntroV2 : "restart"
```

`Prepare` is called `IntroV2State::Loading` in the code.

- A scene sets itself up in `OnEnter` and cleans up in `OnExit`. An entity that belongs
  to one scene can carry `DespawnOnExit(SceneState::GameWorld)` instead.
- A system that belongs to a scene is registered with `run_if(in_state(..))`.
- `GameWorld` ([`game_scene.rs`](../../client/src/scenes/game_scene.rs)) keeps a loading
  picture over the world until the ground, the player and the models around it are there,
  for at most 30 seconds. A teleport stays in `GameWorld` and shows the same picture.
- The other states are workbenches without a server: `world`, `world_debug`,
  `animations`, `ui_testing`, `skills`, `dungeons` and more. `SCENE=<name>` or
  `scenes.startup` in `config.yaml` picks the first scene (`detect_start_scene`).

## Where things are

Everything hangs itself into the app through a Bevy plugin that lives next to its code.

| Folder in `client/src/` | What belongs there |
|---|---|
| [`net/`](../../client/src/net) | One connection: socket, handshake, the send queue `NetOut`. No game rules. |
| [`plugins/net/`](../../client/src/plugins/net) | The receive and send loops, and state that comes from packets and has no window |
| [`plugins/hud/`](../../client/src/plugins/hud) | The windows and gauges of the world, one plugin each, listed in `HudPlugin` |
| [`features/`](../../client/src/features) | Whole features, one folder each, listed in `FeaturePlugins`. New features go here. |
| [`core/`](../../client/src/core) | Extension points that features share: keys, context menu, free hands |
| [`scenes/`](../../client/src/scenes) | The scenes, and what is spawned with them |
| [`assets/`](../../client/src/assets) | Bevy asset types and loaders around the parsers of `sro_formats` |
| [`plugins/`](../../client/src/plugins) | The rest of the game: camera, map, combat, skills, effects, sound, settings |

Most windows are older than `features/` and still lie in `plugins/hud/`.
[Client features](../client-features.md) says how a feature is built and registered, and
[ADR 0016](../adrs/adr-0016-feature-modules.md) why.
## A packet's way in and out

The example is the list of the party matching board.

```mermaid
sequenceDiagram
  participant S as "Agent server"
  participant N as "Net core"
  participant M as "Bevy messages"
  participant P as "Party matching state"
  participant W as "Window"
  W->>N: "NetOut::send(PartyMatchListRequest)"
  Note over N: "the frame waits in the queue"
  N->>S: "PostUpdate: send_packets writes 0x706C"
  S->>N: "0xB06C"
  Note over N: "PreUpdate: receive_packets decrypts, dumps, decodes"
  N->>M: "Packet::PartyMatchListResponse"
  M->>P: "Update: MessageReader of PartyMatchListResponse"
  P->>W: "the state changed, the board is painted again"
```

**In.** `receive_packets` ([`plugins/net/plugin.rs`](../../client/src/plugins/net/plugin.rs))
takes all bytes the socket has, cuts them into frames with `sro_net`, writes each one to
`packet_dump/` and decodes it with `Packet::deserialize`. `dispatch_net_events`
([`packets/src/lib.rs`](../../packets/src/lib.rs)) then sends each packet again as a
message of its own type. A system reads exactly the type it wants, and several may read
the same one: a chat line goes to the chat window, to the speech bubbles and to the sound.

**State, then window.** The reader changes a resource or a component. The window is
painted from that state and does not see the packet.

**Out.** `NetOut::send` ([`net/out.rs`](../../client/src/net/out.rs)) takes the packet and
nothing else. The packet's row in the `packets!` table names the opcode, the direction and
the server, so a packet that only a server sends does not compile. `send_packets` writes
the queue in `PostUpdate`; encryption and the wait for an answer are applied there.

**Nothing is lost in silence.** The first frame of an opcode without a decoder is a
warning in the log. So is a decoder that leaves bytes unread, and a decoded packet that no
system reads ([`unread.rs`](../../client/src/plugins/net/unread.rs)).

There are two connections, one after the other: the gateway server gives the server list
and checks the login, the agent server carries the characters and the world.
The bytes of a frame are in [Framing](../net-framing.md), the opcodes in the
[opcode ledger](../protocol/opcodes.md).

## The player's archives

[`plugins/assets/sro.rs`](../../client/src/plugins/assets/sro.rs) opens `Media.pk2`,
`Map.pk2`, `Data.pk2`, `Music.pk2` and `Particles.pk2` and registers each as a Bevy asset
source: `media://`, `map://`, `data://`, `music://` and `particles://`. After that a file
from an archive loads like any other Bevy asset. The folder comes from `SRO_PK2_PATH`,
then `SRO_PATH`, then `./assets`; the key comes from the player's configuration
([Running](../RUNNING.md)).

- A missing picture or sound is replaced by a placeholder and logged. Without that, one
  missing file would hold the loading screen for ever
  ([`fallback_reader.rs`](../../client/src/plugins/assets/fallback_reader.rs)). A missing
  text file stays an error.
- The reference tables (items, characters, skills, texts) are one resource, `Tables`
  ([`textdata.rs`](../../client/src/plugins/textdata.rs)), read once on entering `Loading`.
  The formats are described in [`docs/formats/`](../formats).

## Keys, settings, sound

**Keys.** A feature does not read the keyboard. It adds an action by its id
(`add_key_action`) and reads `KeyActionPressed`; which key that is belongs to the player.
Keys that nobody can rebind are named in `FixedKey`. Both are in
[`core/keys.rs`](../../client/src/core/keys.rs), and both are quiet while a text field or
a modal window has the keyboard (`FieldFocus` in
[`sro_ui/src/focus.rs`](../../sro_ui/src/focus.rs)). Escape and Enter go through one chain
in the same file, so that one press does one thing.

**Settings.** `ClientConfig` is `config.yaml`, which the user edits by hand. `GameOptions`
is what the options window saves. See [the options window](../options.md) and
[settings that apply live](../settings-live-apply.md).

**Sound.** Nearly every sound starts in one function, `audio_events::spawn_sound`, which
applies channel and volume. Most events name a sound, and the player's data says which
file that is. See [Sound](../audio.md).

## The headless net run

`make netcheck`, or `NETCHECK=1 cargo run -p client`, logs in and joins the world with no
window and no graphics card ([`netcheck.rs`](../../client/src/netcheck.rs)). It is the
quickest check of the network code against a real server, and it runs until it is stopped.

- It needs a server and an account under `dev_fast_login` in `config.yaml`.
  `NETCHECK_ACTIONS=1` also chats, walks, selects a target and attacks.
- It uses `MinimalPlugins` and `NetworkCorePlugin`, the same net core as the game, and
  nothing of the HUD. **So a system of the net core must work without the HUD.** Bevy
  does not skip a system whose resource is missing, it panics. Take a HUD resource as
  `Option<Res<..>>`, or send a message and let a HUD system show it.

## Read on

- [Windows](05b-client-windows.md): how a window is built, opened and layered.
- [Rendering](05c-client-rendering.md): the world, models, light and effects.
- [Client features](../client-features.md): adding a feature, step by step.
