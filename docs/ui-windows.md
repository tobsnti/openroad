# UI windows from layout data

A window in openroad is built from the original's layout data, not by hand.
Its controls, their rects, art and text keys come from the player's own
`Media.pk2`; the code of a window only says which layout it uses and what each
control shows. Why: hand-written rects are numbers nobody can check against the
data, and every new window repeated the same work
([ADR 0014](adrs/adr-0014-one-window-renderer.md)). How the layout files read is
in [`formats/resinfo.md`](formats/resinfo.md).

The work is split by crate:

| Crate | What it does |
|---|---|
| `sro_layout` | Reads resinfo files, `.2dt` files and the window register `ginterface.txt` into one layout tree. No Bevy. |
| `sro_ui` | Builds Bevy UI from the tree, turns input into `UiCommand`, binds state to controls, opens and closes windows. Does not know the client. |
| `client` | The features: their state, their packets, and which windows they register. |

## Adding a window

A window is a `WindowSpec`: a name, a layout and one pure function that turns
the feature's state into what the controls show. Controls are addressed by the
NAME their block has in the layout.

```rust
use sro_ui::bind::{Bind, LayoutRef, WindowSpec};
use sro_ui::command::WindowId;
use sro_ui::windows::UiAppExt;

#[derive(Resource, Default)]
struct Trade {
    partner: String,
    my_gold: u64,
}

struct TradeWindow;

impl WindowSpec for TradeWindow {
    const ID: WindowId = WindowId("exchange");
    // a row of assets/ui/class_layouts.tsv: class -> file and section
    const LAYOUT: LayoutRef = LayoutRef::Class("CIFExchange");
    type Zustand = Trade;

    fn bind(z: &Trade, b: &mut Bind) {
        b.text("GDR_EXCHANGE_USER_NAME", &z.partner);
        b.text("GDR_EXCHANGE_STATIC_MYMONEY", z.my_gold.to_string());
    }
}

// in the feature's plugin
app.init_resource::<Trade>().add_window::<TradeWindow>();
```

`bind` reads only the state and writes only into `Bind`, so it is tested without
an app. `Bind` has text, text keys, images, visibility, enabled, checked,
progress, selection, tooltips, list rows and lattice cells. It has no operation for a
position, a size, a colour or a cut-out: those come from the layout alone. A
window that needs one is missing a building block.

`LayoutRef::File { file, section }` names a layout file directly, for our own
layout files. `LayoutRef::ClassSection { class, section }` takes the file of a
class's row and names the section, for a file that holds several windows
(`CPSTitle`, `pstitle.txt`: `Login`, `Server`, …).

Input comes back as one message, `UiCommand { ui, art }`. `ui` names the window,
the control by its NAME, and a cell or row when there is one; `art` is a click,
a toggle, a value, a selection or a step of dragging a cell (slot grid, below).
A feature reads its window's commands with `sro_ui::command::for_window`; a
drop between the inventory and another window is that window's either way
(`reader_of`). A widget whose own system makes its commands carries
`OwnCommand`, and the translator passes over it.

## Opening and closing

`Windows` is a system parameter:

```rust
fn toggle_trade(mut windows: Windows) {
    windows.toggle(TradeWindow::ID);
}
```

| Call | Effect |
|---|---|
| `open(id)` | Wants the window open. It is built once its layout file (and, for a class, `ginterface.txt`) has loaded. |
| `close(id)` | Removes the window's root. |
| `toggle(id)` | `open` or `close`. |
| `is_open(id)` | Whether the window is wanted open, built or still loading. |

An unregistered name is not opened and logs a warning. A layout file that is
missing from the player's data is reported once, and the window is dropped.

The root of a built window carries `WindowRoot(id)`. The client gives it its
place in the order of the open windows. The window's first close button
(`CIFCloseButton`) closes it, and Escape presses that button while the window
is the foremost one (`sro_ui::focus::HudWindow`); the window writes no code for
either. A left click anywhere in a window brings it to the front
(`hud.raise_on_click`). Enter (`HudDialog`) and a remembered position (`PersistedWindow`) are
opted into per window, as for every other window.

## Where a window stands

In this order:

1. **The register.** `ginterface.txt` gives each window class a screen rect.
2. **The window's own section rect**, when it is not `0,0`: our own layout
   files say where their window stands.
3. **The middle of 1024 × 768.**

A position of `0,0` in the register means "placed by the window service": 61
of its 90 blocks say so before the `#ifdef` pass. 1024 × 768 is the
original's design space, which almost all `.2dt` records lie in. The size is
the section's; a side it leaves at `0` (all 476 sections of the original do) is
the register's. A window that remembers its position starts where the player
left it; the client keeps that position, not the window service.

Some controls the original's program places itself, and its data leaves them
at `0,0`. A layout file of our own gives their place by name, with
`const PLACES: Option<&str> = Some("or_login.txt")`. In the section of that
file that has the window's section name, a block with nothing but `Rect` is a
placement: the control of that NAME in the original's file, at our rect
(`sro_layout::places::place_window`). The control comes from another section of
the original's file when the window's own lacks it, and lies behind the
section's own controls; the login takes its window art, Connect, Exit and the
logo from `pstitle.txt`'s `Title`. Every other block is a control of our own,
and the section's rect is the window's. A placement whose NAME the original's
file does not have is named in a warning. So our file copies nothing and holds
only what is ours.

`const PLACE: WindowPlace` says what a window's place counts from. `Design`,
the default, is the design space above. `ScreenCenter` counts from the middle
of the screen: the place is how far the window's middle stands from there
(`or_login.txt`: `0,102`, the login's middle 102 below the screen's).
`ScreenPoint(x, y)` counts from any point of the screen, given as shares of its
width and height: the place is how far the window's upper left corner stands
from there. `ScreenPoint(1.0, LOWER_BAR)` is the right edge at the top of the
lobby's lower bar, so `-313,27` stays in the bar on every screen. A place of
`0,0` is the point itself. Both are for the pre-game screens, which the original
places by program on whatever screen it has.

## Frame, title and layer

The register block of a window's class gives it more than its place:

- **A frame**, when the block's art is a frame (`mframe_wnd_`,
  `msgbox2_window_`): one `CIFFrame` over the whole window, behind its controls.
  It takes the pointer like every frame. A block with an image or no art adds
  nothing.
- **A title**, when the block has a text key: a label in the top band of the
  frame. The band is measured on `mframe_wnd_`; it is `[U]` for the other
  frames.

A class with several blocks (`CIFStorageRoom`: the warehouse and the guild's)
says which one is its own, with `const REGISTER: Option<&str> =
Some("GDR_GUILDSTORAGEROOM")`. Without it the window gets neither size, frame
nor title, and a warning names it. The root carries a `UiCtl` addressed by the
block's name.

The layer comes from the `ebene` column of `class_layouts.tsv`: the name of a
constant of `hud::layer` in lower case (`system`); empty is a window.
`WindowGluePlugin` (`client/src/core/window_glue.rs`) puts every built root on
the UI camera and on its layer.

## Building blocks

`sro_layout::kind::CLASS_KIND` maps a control class to a building block. It
lives in `sro_layout`, so tools can read the same table as the renderer. A `.2dt` class (`CNIF…`) takes the row of
its resinfo class (`CIF…`).

| Block | Classes | What the renderer does |
|---|---|---|
| Button family | `CIFButton`, `CIFCloseButton`, `CIFDropDownButton` | A `bevy_ui_widgets` `Button`. Its state images lie next to its art with the endings `_focus`, `_press` and `_disable`; a missing one keeps the base image. Bound to another image (`Bind::image`), it takes that image's state images. A click is `Activate`, and so a `UiCommand` click. |
| Check box | `CIFCheckBox` | A `Checkbox`. The `_on` image next to the data's `_off` image shows while the window sets `Checked`; the widget keeps no state of its own. It has the buttons' state images too; a click is `ValueChange<bool>`, a `UiCommand` toggle. |
| Edit | `CIFEdit` | One line the player types. The control's text child is a `TextInput` with `EditableText` (one line, no line breaks), filled with the text of its key; it takes the keys and the pointer. What is typed raises no `UiCommand`: the window reads it from that child (the login's `GDR_EDIT_ID` and `GDR_EDIT_PASS`). |
| Radio group | `CIFRadioButton` | A `RadioGroup`. The block stands for the whole group; the window adds the options as `RadioButton` children. |
| Gauge | `CIFGauge` | No input. With `Style=0` and an image: the track, a crop that the fill drives, and the art at the track's size, which the crop cuts and never squeezes. The window sets `Gauge(share)`, 0 to 1, full by default; a `0×0` rect takes the image's size. The few that glide to their share in the original carry `Glide` of `client/src/plugins/hud/gauge.rs` on the crop, and the window sets the share there. |

Outside the table:

- **Slot grid** (`CIFLattice`, by its class). Its art is a prefix of four cell
  images: `left_up` inside, `right_up` for the last column, `left_down` for
  the last row, `right_down` for the corner. The width of `left_up` is the
  cell size (36 when it is missing); the rect divided by it gives the columns
  and rows. The cells are listed row by row in `UiCells`; `Bind::cell` and a
  command name a cell by its place there, counted from `Bind::cells_from`
  (0 without it). A press on a cell is a click; a left press on a full cell
  also takes its icon up (`DragStart`), and the icon follows the pointer on
  the client's layer (`CarryLook`). Letting go puts it down: on a cell as
  `Drop` there, on the rest of a window as `Drop` at the window's root (no
  cell), over no window as `DropOutside`. Let go on its own cell, it stays at
  the pointer until the next press. A right press or Esc puts it back
  (`DragCancel`). The cells take the pointer; where the data has slot controls
  over the grid, those do. A cell without an image stays empty but keeps its
  place.
- A class without a row stays image and text. Frames, tiles, stretch and bar
  windows are drawn by their own drawing rule.
- The scroll bar (`CIFVerticalScroll`) is not a building block yet: the window
  with the list builds it itself.
- The buff viewer (`CIFBuffViewer`) stands as a `0×0` rect in the data. The
  window puts the component `BuffViewer`
  (`client/src/plugins/hud/buff_viewer.rs`) there with the grid of the
  pictures and says whose effects it shows; the rest is not the window's.

## Tooltips

A control that explains itself carries `TooltipSource(Tooltip)` (`sro_ui::tooltip`).
A `Tooltip` is plain data: lines, each a text key or text as it stands, with an
optional colour, so a binding test can check it. While the pointer is over the
control, one bubble shows the lines:

- It stands at the control's lower right and is moved back onto the screen at
  its edge.
- Its frame is the data's tooltip frame, `interface\frame\frame_tooltip_`, all
  eight pieces.
- It lies on the layer `HELP`, over every window it describes, the system
  windows too. The client sets this layer, the font and the colour
  (`TooltipLook`).
- It shows at once: the original's delay is not known.
- It follows the tooltip: one that the control gets, changes or loses while
  the pointer rests on it shows, changes or goes at once.
- None shows while an icon is carried, as in the old inventory.

A window binds a tooltip as it binds a text: `Bind::tooltip(key, ..)` for a
control, `.tooltip(..)` on a cell. `None` takes it away; give it for an empty
cell too, as `bind` writes the same targets for every state.

The options window is the first user. The item and skill tooltips still have
their own way and move to this one in later steps.

## Sounds

`sro_ui` does not play sounds; it asks for them. It writes `UiSound { handle,
source }` (`sro_ui::sound`), where `handle` names a `UI` row of
`effectsound.txt`; `UiSoundPlugin` writes one for every `Activate`. The client
plays each one through `audio_events::play`, which picks one of the rows at that
handle and takes its file and volume.

The layout data names no sound for a control, so a button click (`Activate`)
takes the row of the button family, `SND_BUTTON_CLICK`. Check boxes and radio
buttons stay silent: they raise `ValueChange`, not `Activate`, and whether the
original's check box clicks is not known. Opening and closing a window sound
through the client's window order (`SND_WINDOW_OPEN`, `SND_WINDOW_CLOSE`), the
window service's windows too, not through `UiSound`.

## Tests

| Test | What it holds |
|---|---|
| `sro_ui::bind` | A window's `bind` on an empty, a full and a broken state. `missing_keys` finds every key the layout does not have. |
| `sro_ui::command` | A control's NAME becomes its `UiRef`; a sequence of widget events becomes the same sequence of commands; a window reads only its own. |
| `sro_layout::places` | Our section's rect is the window's; a placement brings the original's control of its name in at our rect, from another section too and behind the section's own; a full block is ours; a name the original lacks is reported. |
| `sro_ui::windows` | Open, toggle and close; the place rule; a class finds its file and section. |
| `sro_ui::tooltip` | The bubble's place at the screen edge; keys are looked up; one bubble for the control under the pointer, none once it has left; it follows a tooltip that comes, changes or goes under the pointer. |
| `sro_ui::sound` | A layout's button, activated, asks for the button family's row, and that row is in a small table of the two button rows. |
| `sro_ui::build`, `lattice`, `gauge`, `widget`, `skin` | The renderer lays out each control at its rect; grids, gauges, buttons and their state images. |

The data runs read the player's unpacked `Media.pk2` and are `#[ignore]`d in a
plain `cargo test`. Run them with the folder set:

```bash
SRO_MEDIA_DIR=<unpacked Media> cargo test -p sro_layout -p sro_ui -- --ignored
```

They build every layout, check that the keys of the example window exist in
the original's `ifexchange.txt`, measure every frame family, lattice and
button of the data, and find the button rows in the player's `effectsound.txt`.
