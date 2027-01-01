# Client: windows, input and settings

This page follows a window from the player's data files to the screen, a click from the
screen to a packet, and a setting from its file to what it changes. It names the code to
open for each step. The full reference of the window service is
[`ui-windows.md`](../ui-windows.md); the options window has [`options.md`](../options.md).

| Part | Where | Knows about |
|---|---|---|
| Layout reader | [`sro_layout/`](../../sro_layout/src/lib.rs) | The original's layout files. No Bevy. |
| Window service | [`sro_ui/`](../../sro_ui/src/lib.rs) | Bevy UI, controls, focus, tooltips. Not the client. |
| Glue | [`core/window_glue.rs`](../../client/src/core/window_glue.rs) | Both: UI camera, layer, fades. |
| Windows | [`plugins/hud/`](../../client/src/plugins/hud), [`features/`](../../client/src/features) | Their state and their packets. |

Two kinds of window exist side by side. The login and character screens, the chat, the
target and the system menu are built by the window service. Most windows of the HUD (bag,
skills, guild and so on) are still built in code, in the shared frame of
[`game_window.rs`](../../client/src/plugins/hud/game_window.rs). Order, Escape and layers
work the same for both. The aim is one renderer for all of them
([ADR 0014](../adrs/adr-0014-one-window-renderer.md)).

## From the player's file to a window

A window of the service has no position, size or picture in its code. They come from the
player's own `resinfo` files; a file of ours in `assets/ui/layout/` adds only what the
original places by program.

```mermaid
flowchart TD
    spec["WindowSpec: name, layout, bind"] -->|"add_window"| reg["WindowRegister"]
    open["Windows::open(id)"] --> stack["WindowStack: wanted"]
    reg --> build["build_windows"]
    stack --> build
    tsv["class_layouts.tsv: class to file and section"] --> build
    res["resinfo file of the window"] --> tree["sro_layout: layout tree"]
    gi["ginterface.txt: place, frame, title"] --> tree
    own["assets/ui/layout: our places"] --> tree
    tree --> build
    build --> root["WindowRoot and its controls, each with UiCtl"]
    root --> glue["window_glue: UI camera and layer"]
    root --> bind["apply_bind: what each control shows"]
```

- `open` only notes the wish. `build_windows` waits until the files are loaded, so a
  window may appear some frames later. A file that is missing is reported once and the
  wish is dropped.
- Each control gets a `UiCtl` with its name from the layout. That name is the only link
  between data and code.
- The code is in [`windows.rs`](../../sro_ui/src/windows.rs) and
  [`build.rs`](../../sro_ui/src/build.rs). How the files read is in
  [`formats/resinfo.md`](../formats/resinfo.md).

## State in, command out

A window does not change the game, and the game does not reach into a window. The feature
keeps its state in a resource. `bind`, a pure function, says what each control shows for
that state. Input comes back as one message type, `UiCommand`.

```mermaid
sequenceDiagram
    participant P as Player
    participant W as Control
    participant T as Translator (command.rs)
    participant F as Feature system
    participant N as Network
    participant S as State resource
    participant B as apply_bind
    P->>W: click
    W->>T: Activate or ValueChange
    T->>F: UiCommand (window, control name, cell, kind)
    F->>N: request packet
    N-->>S: answer changes the state
    S->>B: is_changed
    B->>B: bind(state), compare with LastBind
    B->>W: write only what differs
```

- `apply_bind` ([`apply.rs`](../../sro_ui/src/apply.rs)) runs `bind` again when the state
  changed, the window was just built, or a grid just made its cells. The comparison is
  the reason a large window costs little ([ADR 0045](../adrs/adr-0045-windows-say-what-they-show.md)).
- A feature reads its commands with `for_window`. The model to copy is the system menu,
  [`system_window.rs`](../../client/src/plugins/system_window.rs): one control name, one
  small system. The login screens and the chat still attach observers to controls they
  find by `UiCtl`.
- `Bind` can already say `text_key`, `rows` and `selected`, but `apply_bind` does not
  write them yet. It warns once and shows nothing.

### Cells, dragging and tooltips

A grid of slots is one control. Its cells have numbers, not names. `Bind::cells_from`
sets the first number, so that a cell can carry the slot number the server uses.

- A left press on a full cell sends `Click` and `DragStart`, and the icon follows the
  pointer.
- Letting go sends `Drop` to the cell or window there, or `DropOutside` over the world.
  A right press or Escape sends `DragCancel`.
- A drop between the bag and another window belongs to the other window, in both
  directions (`reader_of`). So exactly one feature answers it.

A control or cell with a tooltip carries `TooltipSource`: lines of text as plain data. One
module draws the one bubble ([`tooltip.rs`](../../sro_ui/src/tooltip.rs)). Bag and skill
tooltips still have a drawing of their own.

## Who gets the keyboard

One press must do one thing. Three rules make that so:

1. **A text field comes first.** While `FieldFocus::holds_keys` is true, no game key is
   read. A feature does not read a `KeyCode`. It adds a key action the player can rebind, or
   asks for a `FixedKey` ([`core/keys.rs`](../../client/src/core/keys.rs)).
2. **The first taker uses the press up.** Escape and Enter pass through stages in a fixed
   order. A stage that acts claims `EscConsumed` or `EnterConsumed`, and later stages do
   nothing.
3. **Escape presses the window's own close button, Enter the dialog's own confirm
   button.** So a key can never do something else than the mouse does.

Escape does the first of these that applies:

1. leave the chat field, or cancel the options window, if one of them has the keyboard;
2. put back what is carried or armed, or stop gathering;
3. press the close button of the foremost window or box;
4. cancel a logout that is counting down;
5. close the system menu, or drop the target, or open the system menu.

The stages are ordered in one place, [`hud/focus.rs`](../../client/src/plugins/hud/focus.rs);
the last two are in `toggle_system_window`. Enter works the same way: it confirms the
foremost dialog, and opens the chat field when there is none. "Foremost" is read from the
order Bevy draws in, so the window on top is always the one that closes.

## Layers and order

Every root stands on a named layer of [`hud/layer.rs`](../../client/src/plugins/hud/layer.rs):
the standing HUD, windows, menus, questions, notices, the dragged icon, the system menu,
help, loading. No other file may write a number. Within the window layer,
[`window_order.rs`](../../client/src/plugins/hud/window_order.rs) keeps the order: a window
that opens comes to the front, and so does one that is clicked (`hud.raise_on_click`).

## Where a window stands

[`window_positions.rs`](../../client/src/plugins/hud/window_positions.rs) places the
windows of the shared frame. Its systems run in this order, before the layout:

| Step | What it does |
|---|---|
| Reset | Forgets the saved places when the player asks for it (Setting tab). |
| Stand | Puts a window the player never moved where its `Stand` says: right, left, left and halfway up, or middle. Runs again when the screen or the minimap changes. |
| Restore | Gives a new window its saved place, if its root has `PersistedWindow`. |
| Reach | Pulls a window back so that its title bar can always be taken. |

When the player lets go of a title bar, the edges snap to the screen or to another window
within 8 pixels (`hud.window_snap`; Shift turns it off), and the place is saved. Places
count from an edge, not from a fixed point
([ADR 0048](../adrs/adr-0048-windows-stand-at-edges.md)). A window of the service takes its
place from the data instead ([rules](../ui-windows.md#where-a-window-stands)). It has no
title bar to drag yet.

## Size of the interface

Layout files are in the pixels of screens around 1024 x 768. One factor enlarges them:
`hud.hud_scale`, 1.5 by default ([`scale.rs`](../../client/src/plugins/hud/scale.rs)).
Windows are built with the factor the client started with. A later change goes into Bevy's
`UiScale` and reaches every open window at once.

Bevy multiplies `Val::Px` by `UiScale`, but the pointer is in window pixels. Code that
moves a node to the pointer or the screen edge must convert first; use `UiScreen`
([`screen.rs`](../../sro_ui/src/screen.rs)).

## Message boxes and questions

[`message_box.rs`](../../client/src/plugins/hud/message_box.rs) draws the original's boxes
from the player's `ifmessagebox.txt`: a frame, a dark ground over the screen, and the
controls of one section. A plain yes or no goes through
[`yes_no.rs`](../../client/src/plugins/hud/yes_no.rs):

- `YesNo::ask` takes an `Asker` and the text. The answer is the message `Answered`, with
  the same `Asker`.
- One box is up at a time; others wait
  ([ADR 0049](../adrs/adr-0049-one-question-at-a-time.md)).
- `withdraw` takes back a question that no longer applies.

## Settings: which value wins

`config.yaml` is written by hand and the client never changes it ([ADR 0047](../adrs/adr-0047-the-client-never-writes-config-yaml.md)). `user_settings.yaml` is
written by the client when the player changes an option. Between the built-in defaults and
these files lie two layers: the *style* says how the client looks, the *preset* what the
machine can carry.

```mermaid
flowchart BT
    def["Defaults in the code"] --> low["style modern"]
    low --> preset["graphics preset"]
    preset --> high["style original"]
    high --> cfg["config.yaml"]
    cfg --> user["user_settings.yaml: rows of the options window"]
    user --> eff["ClientConfig in effect"]
```

Higher wins, key by key. Only one of the two styles is in the stack.

- `modern` lies under the preset, so a preset for weak machines can switch an effect off.
  `original` lies over it, because it only takes additions away
  ([ADR 0046](../adrs/adr-0046-style-keys-for-deviations.md),
  [ADR 0012](../adrs/adr-0012-graphics-presets-and-view-range.md)).
- Which style and preset are used is decided first: the saved choice, else
  `config.yaml`, else `modern` and `auto`. `auto` looks at the GPU, the cores and the memory
  ([`preset.rs`](../../client/src/plugins/config/preset.rs)).
- `config.example.yaml` is a template to copy; the client does not read it.
- The merge happens once, in `ClientConfig::load`, before the app exists. Saved rows are
  laid over it there and again on each change.

Most values act at once. Style, preset and everything that decides which plugins exist
need a restart. The mechanism and the list per group are in
[`settings-live-apply.md`](../settings-live-apply.md).

## Recipe: a new window

1. Find the class of the window in
   [`class_layouts.tsv`](../../assets/ui/class_layouts.tsv). The row names its file,
   section and layer.
2. Make a folder in `client/src/features/`. Put the state in a resource with no UI types
   in it (`model.rs`).
3. Write the `WindowSpec` with its `bind`
   ([example](../ui-windows.md#adding-a-window)). Set every control in every state, in the
   same order.
4. Register it in the feature's plugin: `add_window::<YourWindow>()`.
5. Open it with `Windows::open`, from a key action or another window. Its close button and
   Escape already work.
6. Read `UiCommand` with `for_window` and send the packet. Change the state when the
   answer comes, not on the click.
7. If it departs from the original on purpose, add a key to both files in
   [`config/styles/`](../../client/src/plugins/config/styles) and say why at the code.
8. Test `bind` without an app: an empty and a full state, and `missing_keys` against the
   layout.
