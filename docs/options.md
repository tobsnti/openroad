# The options window

The options window is where the player changes what the game lets them change. It has
the five tabs of the original's `ifoption.txt`: Video, Audio, Setting, Key Map and View.
In the world the Esc menu's Option button opens it. On the login screen it opens when
the client starts with `OPENROAD_OPEN=options`, which is how the launcher's Option button
starts the client. Esc or the window's X closes it.

This page is for whoever adds a row or changes one. Where the player's file
`user_settings.yaml` lives, and how a player imports an original `SROptionSet.dat`, is in
[`RUNNING.md`](RUNNING.md#9-your-settings-file). How a changed value reaches what it
configures is in [`settings-live-apply.md`](settings-live-apply.md).

## The tabs

| Tab | Module | What it edits |
|---|---|---|
| Video | `options_video.rs` | `video`: the original's two graphics profiles (Graphic 1 and 2), which of them is in force (Default keeps it), with resolution, brightness and the quality rows; rows of ours |
| Audio | `options_audio.rs` | `audio`: the three volume groups, and a master of ours |
| Setting | `options_game.rs`, `options_beginner_mark.rs` | `gameplay`: the switches, by their `SROptionSet` id; the HP and MP warnings and the helpers of ours (`extras`); the Beginner's Mark; the import button |
| Key Map | `options_input_tab.rs` | `keymap`: the key of each shortcut action, and the mouse pair |
| View | `options_camera.rs` | `camera`: the sight mode; how far a drag turns the camera, which way is up and how far the wheel goes (`extras`, rows of ours) |

The modules are in `client/src/plugins/`, the model in `client/src/plugins/settings/`.
`options_window.rs` builds the frame, the tab strip and the four buttons by hand, from
the original's `ifoption.txt` and `ifsystemwnd.txt`; it is not a window of the window
service ([`ui-windows.md`](ui-windows.md)). Each tab's module builds the tab's body and
repaints it. The tabs' systems run in `OptionsWindowPlugin`; the Key Map tab has a
plugin of its own, `OptionsInputTabPlugin`.

## One resource, one file

`GameOptions` (`settings/options.rs`) is what the player sets, in one resource. Its groups
follow the original's tabs. Where the original numbers its slots, a group keeps a map by
that id: the quality rows, the switches, the key bindings. A setting of ours has a field
with a name. Next to the window's groups, `GameOptions` keeps what other screens write:
the window positions (`windows`, below), the last server of the login screen (`login`)
and the names whose chat is blocked (`blocked_names`).

- **Defaults.** A group's `Default` is what the original ships, where a shipped
  `SROptionSet.dat` says it: the volumes, the switches and the key bindings. The Video
  defaults are ours, because that block differs between client versions.
- **Saving.** `persistence::save_on_change` writes `user_settings.yaml` in every frame in
  which `GameOptions` changed. It does not write the first state it sees, so loading
  alone never creates the file. A slider drag is saved at once, and a Cancel writes the
  old values back.
- **Loading.** `load_user_settings` reads the file at `Startup`. A missing file is the
  first run; an unreadable one is logged and ignored. `main` reads it once more before
  the app is built, for the values that are read only then (below).
- **A new field** has `#[serde(default)]`, so that an older file still loads.
- **The window mode** the Video tab picks lasts for the session and is never saved.
  `config.yaml` is the one authority for the window
  (`VideoOptions::window_mode_override`).

## The four buttons

Opening the window begins an edit session (`settings/edit_session.rs`). The session keeps
the options as they were at opening, the baseline. The rows do not edit a copy: a change
takes effect at once, so it shows, and a volume sounds, while the window is open.

| Button | What it does |
|---|---|
| Apply | The current options become the baseline. The window stays open. |
| Confirm | The same, and the window closes. |
| Cancel | Puts the baseline back and closes the window. |
| Default | Loads the factory values of the open tab only. Cancel takes them back. |

- Cancel puts back the groups the window edits: `video`, `audio`, `gameplay`, `extras`,
  `keymap` and `camera`. It leaves `windows`, `login` and `blocked_names` alone: other
  screens write them, also while the window is open. A new group that the window edits
  needs its line in `OptionsEditSession::revert` and `is_dirty`.
- Esc and the X do the same as Cancel.
- Default on the Video tab keeps the window mode of the session.
- The Beginner's Mark is no option. The character wears it, and the server keeps it. The
  row holds the player's pick until Confirm or Apply sends it to the server; Cancel, Esc
  and the X drop it (`options_beginner_mark.rs`).

## Rows and the values behind them

No control may pretend to work. A control that can change nothing at the moment is
drawn dimmed, as the mouse pair under `zoom_orbit` (below) or the Beginner's Mark of a
character past the beginner's levels. Two tests hold the rows to what the code reads:
`the_live_rows_are_exactly_the_ids_a_system_reads` (`options_game.rs`) for the switches
of the Setting tab, and `every_bound_key_is_read_by_a_system` (`settings/keymap.rs`) for
every key the Key Map offers. A row of ours, one the original does not have, is drawn in a
colour of its own (`OPENROAD_COLOR`), so that a picture never suggests the original has it.

A row that keeps the player's choice keeps it in one of three ways:

1. **In `GameOptions` itself.** The value goes under its `SROptionSet` id or into a
   field with a name, and the systems that need it read it there: the volumes and the
   master, the switches, the sight mode.
2. **Under the original's id, as a step of a value of `config.yaml`.** The Video tab's
   quality rows keep the chosen step under the row's id. `apply_config_rows` lays it over
   `ClientConfig` on every change of the options, and `main` lays it over before the app
   is built, for the values that are read only then. A saved row wins over
   `config.yaml`, which wins over the graphics preset and the style. Why a step and not the original's
   value: [ADR 0012](adrs/adr-0012-graphics-presets-and-view-range.md), point 6.
3. **In `extras`, as a value of `config.yaml`** (`settings/extras.rs`). This is for a
   value that has no slot in the original's file. A variant of `Extra` names its path in
   `config.yaml`, the steps a click goes through, and how to read and write the value in
   `ClientConfig`. The choice is saved under that path, in the map `extras` of
   `user_settings.yaml`. `apply_extras` lays it over `ClientConfig` on every change of
   the options. Without a choice the file's value stands, and a choice that Cancel or
   Default takes back puts the file's value back. A key this build does not know, from a
   build with more rows, is ignored. A helper of ours, a yes or no that the style decides,
   is a line in `HELPERS` there: it has its path, its name and its help, and the Setting tab
   builds the row from it. Without a choice it follows the style.

`config.yaml` is the author's file, and nothing writes it back. A value the player cannot
change in the game stays there.

A value derived from the options is made by an `apply_*` system that runs when
`GameOptions` changed (`settings::live::options_changed`), in the module that owns what
it configures: the rule of [`settings-live-apply.md`](settings-live-apply.md). A row that
steps a value of `config.yaml` is as live as that value; `SETTINGS_AUDIT` in
`settings/live.rs` says it per group. A row of the Video tab whose change shows only
after a restart says so, and so does a row that the current mode cannot honour
(`ConfigRow` and `Requirement` in `options_video.rs`).

## Keys

`settings/keymap.rs` holds the key map. `KEY_ACTIONS` lists the shortcut actions of the
original's `OptionSet.csv`, each with the key it ships with, if any. The option file
stores a Win32 VK code; this module has the one table between that and Bevy's `KeyCode`.
A stored binding wins over the default.

The Key Map tab lists every action. A click on a row's key waits for the next key press
and binds it (`GameOptions::bind_key`):

- The key leaves the action that had it, as in the original.
- The keys the game keeps for itself are refused, as in the original: the digits, the
  arrows, the number pad, the F keys, Escape and a few more. So is a key that the option
  file cannot store.
- A file can still hold one key for two actions. Both rows are red then.

A feature does not read a `KeyCode` for its action. It adds the action by its
`OptionSet.csv` id with `add_key_action` and reads `KeyActionPressed`
(`client/src/core/keys.rs`).

The mouse pair on the same tab is the original's id 3101: the wheel changes the view and
the right button uses the mouse's quickslot, or the other way round. It acts only while
`input.mouse_scheme` in `config.yaml` is `vanilla`. In the default, `zoom_orbit`, the
wheel zooms, the right button turns the camera and a click of the wheel uses the
quickslot. The pair changes nothing then, and the tab dims it (`config/input.rs`,
`hud::underbar::keys::mouse_slot_button`).

## Window positions

The original remembers where the player left some of its windows, in `wndpos.dat`. We
keep the same set of windows (`settings/window_positions.rs`), in `GameOptions::windows`,
and so in `user_settings.yaml`. `wndpos.dat` is never read or written. A window takes part
with `PersistedWindow` on its root ([`ui-windows.md`](ui-windows.md#opening-and-closing));
`hud/window_positions.rs` puts it back when it opens and records where a drag ends. It also
keeps every window where its title bar can be reached, also when the screen gets smaller.
A window let go within 8 pixels of the edge of the screen or of another window goes onto
it (`hud.window_snap`), unless Shift is held.

Nine of the original's ten windows take part; the tenth, a second quickslot row, does not
exist here. The button "Reset window places" on the Setting tab sends `ResetWindowPlaces`:
the saved places are forgotten and every window goes back to where it stands without the
player, at once. Cancel does not undo it, as it does not undo a drag.

## Importing the original's settings

`persistence::import_sroptionset` reads an original `SROptionSet.dat` with our own parser
(`settings/sroptionset.rs`; the format is in
[`formats/sroptionset.md`](formats/sroptionset.md)). It merges: it sets the ids the file
has and leaves the rest, the sight mode and the window positions among them. The file is
never written. There are two ways in, and both are needed:

- `SROPTIONSET_IMPORT` at start (`import_original_settings`): a migration, before any
  window is open. It writes `user_settings.yaml` at once.
- The Setting tab's import button sends `ImportOriginalSettings`. The import lands in the
  options like any edit, so Cancel takes it back.

## Tooltips

The original ships a help text for most rows of this window (`textuisystem.txt`, the keys
`UIIT_STT_*_TTDESC_*`). Each tab maps its rows to those keys and wires the text with
`settings::tooltip::attach_tooltip`, which hands it to the one tooltip of the interface
([`ui-windows.md`](ui-windows.md#tooltips)). A dimmed row has its help text too:
hovering is not a click.

## Adding a row

1. Choose where the value lives: a slot of the original in its group; a value of
   `config.yaml` without such a slot as an `Extra`; any other value of ours as a field
   with `#[serde(default)]`.
2. Build the row in the tab's module. A click writes `GameOptions`, and a system repaints
   the row from it.
3. Read the value where it acts, by the rule above.
4. Let Default take it back. The tab's arm of `OptionsTab::apply_defaults`
   (`options_window.rs`) resets the tab's group; an `Extra` is removed by the tab's
   `reset_extras`.
5. Wire the original's tooltip key, if it has one.

A field in one of the window's groups needs nothing more: it is saved on change, and
Cancel puts it back.

## Deviations

| What | Ours | Why | Code |
|---|---|---|---|
| Edit session | We keep the baseline and edit the options themselves; the original most likely edits a copy. The four buttons do the same either way. | A volume sounds while it is set | `settings/edit_session.rs` |
| Default | For the open tab only. The data names the button, not its scope. | A wrong guess costs less: five presses, against four tabs reset unasked | `options_window.rs` |
| Window mode | For the session only; the original saves it. | `config.yaml` is the one authority for the window | `settings/options.rs` |
| Quality rows | The index of our step, not the original's value | The meaning of the original's values lives in its code; the steps are ours | ADR 0012 |
| Volumes | A range of 0 to 100, and a master of ours that scales the three groups | The data has no range. At 100 the master leaves the three as the original plays them. | `options_audio.rs` |
| Helpers | Fourteen switches under a header of their own in the lower list | The original has no such helpers; the style switches them together, a player may want one alone | `settings/extras.rs` |
| HP and MP warnings | One level for both, which the player steps from off to 50 % | The original's level is not in its data | `options_game.rs` |
| Mouse | `zoom_orbit` by default; the original's pair only with `vanilla` | The scheme our gameplay code is built around | `config/input.rs` |
| Camera | The wheel goes out to 400 by default, the original's to 150; the player steps it, the speed and the direction of the drag | To see a siege or a large monster at once; the `original` style has the 150 | `config/input.rs` |
| Camera shake | Full as in the original; the player can halve it or switch it off | A shaking view makes some people sick | `config/input.rs` |
| View tab | The mode's title and the original's two lines of description, not its caption markup; the whole row is the click target | No renderer for the caption markup; target size (WCAG 2.2 AA) | `options_camera.rs` |
| Window positions | Right and top, in `user_settings.yaml`; the original keeps left and top in `wndpos.dat`. A window keeps its title bar on the screen. | Our windows stand by right and top, so the round trip is exact; we write no file of the original. A title bar off the screen cannot be dragged back. | `settings/window_positions.rs`, `hud/window_positions.rs` |
