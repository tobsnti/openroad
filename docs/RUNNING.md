# Running openroad — from a downloaded build

This is the path for someone who wants to *run* the client: download a build,
point it at their own Silkroad files, start it. It assumes no git checkout, no
Rust toolchain and no `make`. If you want to build from source instead, see
[Getting Started](../README.md#getting-started) in the README.

openroad ships **no game content**. You supply your own Silkroad Online v1.188
data files and the key that opens them; everything below is about connecting the
binary to files you already have.

## 1. Download the right build

> There is no release to download yet. Until there is one, build the client yourself:
> [Getting Started](../README.md#getting-started), then `make build release`.

Grab the zip for your platform from the repository's Releases page:

```text
openroad-<version>-x86_64-unknown-linux-gnu.zip   Linux, 64-bit Intel/AMD
openroad-<version>-x86_64-pc-windows-gnu.zip      Windows, 64-bit
openroad-<version>-aarch64-apple-darwin.zip       macOS, Apple Silicon
```

Each contains the client binary, an `assets/` folder of openroad's own art and
shaders, and `config.example.yaml`. Unzip it somewhere you can write to.

No build for your platform — an Intel Mac, an ARM Linux box — means building
from source; the README's Getting Started covers it.

## 2. Let your system run it

The binaries are unsigned, so both desktop platforms will stop them the first
time.

```bash
xattr -dr com.apple.quarantine openroad-<version>-aarch64-apple-darwin  # macOS
```

Without that, macOS reports the binary as damaged or blocked rather than as
unsigned. On **Windows**, SmartScreen shows a blue "Windows protected your PC"
dialog — *More info* → *Run anyway*. On **Linux**, mark it executable if the zip
lost the bit: `chmod +x client`.

## 3. Linux: the libraries it needs

The binary links ALSA and libudev directly, and opens X11, Wayland, xkbcommon
and Vulkan on demand. A normal desktop install already has all but the last:

```bash
# Debian/Ubuntu — the runtime libraries, not the -dev packages a build needs
sudo apt install libasound2 libudev1 libx11-6 libx11-xcb1 libxcursor1 \
                 libwayland-client0 libxkbcommon0 libxkbcommon-x11-0
sudo apt install libvulkan1 mesa-vulkan-drivers   # the one usually missing
```

openroad renders through Vulkan. Without a working driver it either fails to
start or falls back to CPU rasterization at a few frames per second.

## 4. Your own game files

Copy these five archives from your Silkroad installation into the `assets/`
folder beside the binary:

```text
Media.pk2   Map.pk2   Data.pk2   Music.pk2   Particles.pk2
```

To keep them where they are instead, set `SRO_PK2_PATH` to the folder holding
them. The lookup order is `SRO_PK2_PATH`, then `SRO_PATH`, then `assets/` next
to the binary (`client/src/plugins/assets/sro.rs`).

That has to be a real environment variable: **the client does not read a `.env`
file** — only the repository's `make run` does that.

## 5. The archive key

Those archives are encrypted, and openroad does not ship the key that opens
them: it belongs with the game data it decrypts, which is yours rather than
ours. Copy the example config next to the binary and supply the key there.

```bash
cp config.example.yaml config.yaml
```

Then uncomment the `pk2:` block and fill in both entries — `key` is plain text,
`salt` is hex, and a key without its salt derives a different cipher:

```yaml
pk2:
  key: "..."
  salt: "..."
```

`SRO_PK2_KEY` and `SRO_PK2_SALT` do the same job and take precedence. The values
for a stock v1.188 client are widely documented; this project does not
distribute them. Without a key the client exits before a window appears.

`config.yaml` must sit in the directory you start the client *from* — that is
where it is looked up.

## 6. Run it

```bash
cd openroad-<version>-<target>   # start from the unzipped folder
./client                         # client.exe on Windows
```

Starting it from somewhere else fails even when the PK2 path is right:
openroad's own art loads from `assets/` relative to the working directory, which
is a separate root from your PK2 folder.

You should get the splash, then the intro cutscene, then the login screen. The
cutscene is converted from your own `Media.pk2` at startup, so there is nothing
to prepare — see [`cutscene-convert.md`](https://github.com/ferdoran/openroad/blob/main/docs/cutscene-convert.md) if you want to pin
a specific one.

## 7. Logging in needs a server

This download is the **client** only. No server ships in the zip, and the
project does not operate one — the client connects to a server you already have
access to. The source tree also holds a server of its own, which you build
yourself: [Our own server](../README.md#our-own-server).

```yaml
network_settings:
  gateway_address: "127.0.0.1:15779"   # or comment out to use your Media.pk2's own
```

Commenting the line out falls back to the gateway your own `Media.pk2` names
(`divisioninfo.txt` + `gateport.txt`).

Without a server you can still look around offline. In `config.yaml`:

```yaml
scenes:
  startup: world      # terrain and a free-flying camera, no HUD
```

`dungeons` and `skills` are the other two offline scenes.

## 8. On a weak or older GPU

The graphics settings come in presets. `graphics.preset: auto`, the default,
picks one from your GPU and your machine at startup and logs the choice
(`graphics preset: medium (auto: integrated GPU ...)`):

| preset | for | what it gives up |
|---|---|---|
| `minimal` | the oldest supported GPUs (GeForce 600/700, Radeon HD 7000, Intel HD Graphics 500-era) on a dual-core with 4 GB | 5x5 regions streamed (1920 view), 3D at 50% resolution, model and ground textures at a quarter, trees and grass end at 800 and half of them are left out, smaller props culled sooner, no rim light or metallic sheen, 4 dungeon lights, and everything `low` gives up |
| `low` | old discrete cards, or any GPU on a dual-core or 4 GB machine | 7x7 regions streamed (2880 view), short fog, no MSAA, edge smoothing or bloom, low water, 3D at 75% resolution, trees and grass end at 1200 and 30% of them are left out, model and ground textures at half resolution, distant terrain at a quarter and a sixteenth of its triangles, no rim light or metallic sheen, departed areas freed after 10 s |
| `medium` | integrated GPUs | 3840 view, no MSAA/bloom, low water, trees and grass end at 2000, coarser distant terrain |
| `high` | discrete GPUs | nothing of the original look: single-sampled, as the original presents, with a smoothing pass over it (4x MSAA is `ultra`'s) |
| `ultra` | strong machines, never picked automatically | draws further than the original (7680, 11x11 regions) |

`auto` reads the GPU's type, and its name for the generations in the first row:
an old integrated GPU gets `minimal`, an old discrete card `low`. A dual-core
CPU or less than 5 GB of memory caps any GPU at `low`, and an integrated GPU on
a CPU with at most 4 threads gets `low` too. `ultra` is never automatic.
`OPENROAD_HOST_CORES` and `OPENROAD_HOST_MEMORY_GIB` override what it reads, to
try the caps on a bigger machine.

Name one to override the choice:

```yaml
graphics:
  preset: low
```

Every key you set yourself in `config.yaml` wins over the preset, so you can
start from a preset and change one thing. In the game, the options window's
Video tab shows the preset in effect. Its Shadow Detail, Background Sight
Range, Water Detail and Texture Detail rows also change those settings. A
choice made there is saved in `user_settings.yaml` and wins over
`config.yaml`, the same as the original's own options file. The keys a preset controls are
commented out in `config.example.yaml`, with notes on what each costs.

How the client looks is a second choice, next to how much the machine can carry:

```yaml
style: original   # or modern, the default
```

`modern` is our own look: rim light, tonemapping, SMAA instead of FXAA on
`high` and `ultra`, snow that settles, windows that fade. `original` takes these additions away and draws the text with the UI face of
your own `Media.pk2`. Each style is a list of keys
(`client/src/plugins/config/styles/`), and a key you set in `config.yaml` wins over
it. A `config.yaml` copied from an older example sets several of these keys itself
(`rim.enabled`, `sheen.shine_pow`, `weather`, `fireworks`, `window_fades`,
`toast_original_warning_color`, `hide_statup_when_empty`, `show_masteries`,
`soft_transitions`, `in_background`, `call_sounds`, `pitch_spread`,
`ambience_fades`, `own_cues`, `pk2_faces`, `idle_fade`,
`low_vitals_caution_percent`): delete those lines, or the style cannot
change them. The options window's Video tab has the same choice as the row
"Style (openroad)"; it is saved in `user_settings.yaml` and wins over `config.yaml`.
Both take effect at the next start. The Setting tab switches our helpers one by one and at
once (list "Helpers"); one you have not touched there follows the style.

Every preset also runs a sharpening pass over the 3D view. It gives back the
drawing that edge smoothing and a reduced render resolution take away, so it is
strongest in `low`. The original client has no such pass, so if you want the
plain image, set `graphics.sharpening: 0.0`.

The one that matters most on an old machine is how far the world is drawn.
Every streamed region costs memory, draw calls and per-frame work:

```yaml
graphics:
  view:
    view_distance: 2880   # load and draw this far (1920-9600); 2880 = 7x7 regions
    fog_end: 2880         # fog is opaque here; never past view_distance
    fog_start: 1920       # used when envi_fog is off
    fog_cull_distance: 0  # cull things past this; 0 = where the fog is opaque
    cull_follows_envi_fog: true  # also cull behind the short night fog
```

On a card with 1-2 GB of memory, `graphics.texture_detail: half` (or
`quarter`) uploads model and ground textures one (or two) mip levels down; the
HUD stays sharp. It needs a restart.

`graphics.edge_smoothing` is `"off"`, `fxaa` or `smaa`; it replaces the key `fxaa`, which
an older `config.yaml` may still have and which does nothing now.

`graphics.picture` sets the brightness, contrast and saturation of the world, 0.5 to
1.5 each; the windows and the HUD keep their colours. The Video options have a row for
each, and they apply at once.

The client waits for the display (VSync, `window_settings.present_mode`) and draws 30
frames per second in the background. A `config.yaml` copied from an older example sets
`present_mode: immediate` and `unfocused_fps_limit: 0` itself: delete those lines to get
this.

The view settings apply while the game runs. So do `window_settings.fps_limit` and
`unfocused_fps_limit`, which cap the frame rate. An uncapped old laptop runs hot
until it throttles, so a cap at what it sustains keeps the frame rate steadier.

On a dual-core, two engine knobs are worth trying, one at a time (restart after
each): `performance.pipelined_rendering: off` renders on the main thread
instead of a thread of its own, and `performance.worker_threads` sets how many
threads Bevy's task pools get in total.

What a 15-year-old PC needs to run the client at all:

- **Windows 10 or later, or Linux.** The Rust standard library and the DX12
  backend both dropped Windows 7/8.
- **A GPU with a Vulkan or DX12 driver that wgpu accepts:** GeForce 600 or
  newer, Radeon HD 7000 or newer, Intel HD Graphics 500 (Skylake) or newer.
  GeForce 400/500 cards have a DX12 driver, but only at resource binding
  tier 1, which wgpu's DX12 backend rejects, and no Vulkan. Intel's current
  drivers for Haswell and Broadwell (HD 4400-6000) switched DX12 off, and
  those chips have no Vulkan driver on Windows. Older cards (Radeon HD
  5000/6000, GeForce 8 to 200) have only OpenGL. On wgpu's GL backend the client starts
  and draws terrain, but not the world's objects: Bevy (still in 0.20.1) only takes its
  OpenGL-safe rendering paths in browser builds (see `docs/perf-remote.md`,
  "The GL 3.3 floor"). Intel HD 2000/3000 on Windows has only GL 3.1 and is
  out of reach.
- **Any 64-bit x86 CPU.** Release builds assume no AVX or SSE4.

The measurements behind the presets, and how to take your own, are in
[`perf-remote.md`](https://github.com/ferdoran/openroad/blob/main/docs/perf-remote.md).

## 9. Your settings file

What you change in the in-game options window lands in `user_settings.yaml`,
written next to the client in the directory you start it from. It holds the
Video / Audio / Setting / KeyMap / Camera options, the window positions and the
names whose chat you have blocked; `config.yaml` stays the authority for
everything the player cannot change in game. A few rows step a value of
`config.yaml` itself (the HP and MP warning level in Setting): your choice is
saved here and wins over the file, and Default on that tab gives the file's
value back.

Two environment variables belong to it:

| Variable | What it does |
|---|---|
| `USER_SETTINGS_PATH` | write and read the settings file somewhere else — needed to run **two** clients at once, because both would otherwise stamp the same file |
| `SROPTIONSET_IMPORT` | path to an original client's `setting/SROptionSet.dat`; read once at startup, decoded through our own parser, and written into `user_settings.yaml` |

The import is also available in game, in the Setting pane ("Import
SROptionSet.dat"). That one is reversible — Cancel puts the previous values
back — and without `SROPTIONSET_IMPORT` it reads `SROptionSet.dat` from the
directory you started the client from. What the file carries, and which of its
blocks openroad adopts, is in
[`docs/formats/sroptionset.md`](https://github.com/ferdoran/openroad/blob/main/docs/formats/sroptionset.md).

The resolution you pick in the Video pane is restored on the next launch, with
one exception: exactly 1920x1080 reads as "never chosen" and leaves the window
to `config.yaml` (same doc, "Known limitation of the resolution restore").
Until a size is chosen, the pane shows the size the window has.

## Troubleshooting

| Symptom | Cause |
|---|---|
| A small window "OpenRoad cannot start" | `config.yaml`, one of the five PK2 files or the key is missing or does not fit; the window says which, where it looked and what to do |
| Loading screen forever, log says `Path not found: …/assets/fonts/…` | started from a directory that has no `assets/` — `cd` into the unzipped folder |
| `internal error: entered unreachable code` | a `config.yaml` from an older version; start again from `config.example.yaml` |
| Starts, but a few frames per second | no working Vulkan driver, so rendering fell back to the CPU |
| Black screen after the splash, log says no intro cutscene | `scenes.intro_location` names a script your `Media.pk2` does not have; leave it empty |
| Login screen rejects everything / never connects | `gateway_address` points at no running server |

The client writes what it resolved to the log on startup — the PK2 directory and
the cutscene it picked are both printed there, which is usually enough to tell a
path problem from a data problem.

### Pictures of the game

Print Screen saves what you see as a JPEG in `screenshots/`, next to `config.yaml`,
named by the time in UTC. A line in the system messages says where it is.

Shift+F12, or `/photo` in the chat, starts the photo mode. The windows and the names go
away, the character takes no orders, and the camera flies: the mouse turns it, W, A, S, D or
the arrows move it, E and Q raise and lower it, Shift makes it faster, and the wheel changes
the field of view. Outside the render mode `vanilla`, F makes sharp what is in the middle and
blurs the rest; F at the sky makes everything sharp again. The camera stays near the character and above the ground.
Shift+F12 or Escape ends the mode, and so does a hit, a teleport or the death of the
character. The server is told nothing of it.

### A mark of your own on the map

A right click on the world map puts a flag there, a right click on the flag takes it away. The
minimap shows it too, or at its rim an arrow that points there, until you are nearer than 30.
Each character has one mark, and `user_settings.yaml` keeps it. `/mark` writes its place into the
chat input, or without a mark the place you stand on. Whoever clicks on a place in the chat,
such as `(6433, 1102)`, gets their own mark there. `hud.own_mark: false` switches it all off.

### Showing an item in the chat

Shift and a click on an item of the bag write its name into the chat input as `[Name]`, where the
caret is. In the chat such a name is coloured, and the pointer over it shows the tooltip of that
kind of item; what is special about the one you have, such as its `+N`, is not told. While no chat
input is open, the same click on a stack splits it, and on any other item opens the input.
`hud.item_links: false` switches it off.

### When the client crashes

A crash leaves a report in `crash/`, next to `config.yaml` in the directory you
started the client from: one file per crash, named by the time in UTC
(`crash/2026-12-28T13-05-02.123Z.txt`). It holds the time, the build, the
scene the client was in, the panic message and where it happened, and the
backtrace. Nothing is sent anywhere. When you report a crash, attach that file.

### The packet capture

With `network_settings.packet_dump` on (the default), the client records the
packets in `packet_dump/`. The folder is bounded: once it holds 256 MiB, it is
closed as `packet_dump.<UTC time>/` and a new `packet_dump/` begins, so there
are never more than two of them. The closed one is deleted only after it has
been exported into the capture corpus, which the export marks with an empty
file named `exported` inside it.

Without that file the client deletes nothing; it stops recording instead and
says so once in the log. To record again, either export the closed folder or,
if you do not need it, put an empty file named `exported` into it (or move the
folder away), then restart the client.
