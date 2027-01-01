//! The one input message of the windows (KONZEPT/06 §6.3.4): what the player
//! did to which control, as `UiCommand`.
//!
//! Idea: a feature never reads Bevy's widget events. Every control carries
//! `UiCtl` with its `UiRef` (window name, control NAME from the layout); one
//! translator turns `Activate` and `ValueChange` into a `UiCommand` for the
//! first `UiCtl` above the event's target. A control whose children are cells,
//! rows or tabs lists them in `UiCells`; the child the event came through gives
//! `cell`, counted from the lattice's `CellsFrom` (or, for a choice, `index`).
//!
//! The cells of a lattice take the pointer themselves, on press and release
//! rather than Bevy's drag events, which never reach the cell a short drag
//! began on. A press on a cell is a click there; a left press on a full cell
//! also takes its icon up, and the icon follows the pointer. Letting go puts
//! it down where the pointer is (dragging), except on its own cell: there it
//! stays until the next press (the original's click to take, click to put
//! down). The rest of a window takes it as the window's root, as a notice
//! rises to the parents; only over no window is it dropped outside. The pure
//! `carry` decides; the observers only say where the pointer is.

use bevy::ecs::system::SystemParam;
use bevy::picking::pointer::{PointerId, PointerLocation};
use bevy::prelude::*;
use bevy::ui::{ComputedUiTargetCamera, InteractionDisabled, UiTargetCamera};
use bevy::ui_widgets::{Activate, ValueChange};
use sro_layout::tree::CtlKey;

use crate::focus::{EscConsumed, FocusSystems};
use crate::lattice::{CellFace, SLOT_SIDE};
use crate::layout::LayoutEntities;
use crate::node::abs_node;
use crate::windows::WindowRoot;

/// A window's stable name (`WindowId("exchange")`); the original's window ID
/// stays data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowId(pub &'static str);

/// A control: its window, its key (the NAME), and a cell or row in it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UiRef {
    pub window: WindowId,
    pub key: CtlKey,
    pub cell: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiArt {
    /// `count` 2 = double click.
    Click {
        button: Btn,
        count: u8,
    },
    DragStart,
    /// Dropped on `ui`, dragged from `from` (also from another window).
    Drop {
        from: UiRef,
    },
    /// Dropped outside every window (throwing away).
    DropOutside {
        from: UiRef,
    },
    /// Esc or right click while dragging.
    DragCancel {
        from: UiRef,
    },
    /// `submit` = Enter.
    Text {
        value: String,
        submit: bool,
    },
    /// Combo, list, tab, page.
    Select {
        index: u16,
    },
    /// Check box, radio button.
    Toggle {
        on: bool,
    },
    /// Slider.
    Value(f32),
    Scroll {
        offset: f32,
    },
}

#[derive(Message, Debug, Clone, PartialEq)]
pub struct UiCommand {
    pub ui: UiRef,
    pub art: UiArt,
}

/// The control an entity is; the translator looks for it upwards.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct UiCtl(pub UiRef);

/// The children of a control that are its cells, rows or tabs, in index
/// order (a lattice: row by row, left to right).
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct UiCells(pub Vec<Entity>);

/// The number a lattice's cells count from
/// ([`Bind::cells_from`](crate::bind::Bind::cells_from)); a command names a
/// cell by it.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellsFrom(pub u16);

/// A widget whose input its own system turns into commands (a spin button's
/// arrows make a `Select` at the spin, not a `Click`); the translator passes
/// over its events.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OwnCommand;

/// Every control of a spawned window, by its key, as `UiRef` without a cell.
pub fn control_refs(
    window: WindowId,
    controls: &LayoutEntities,
) -> impl Iterator<Item = (Entity, UiRef)> + '_ {
    controls.by_key.iter().map(move |(key, &entity)| {
        let ui = UiRef {
            window,
            key: key.clone(),
            cell: None,
        };
        (entity, ui)
    })
}

/// Marks every control of a spawned window with its `UiCtl`.
pub fn tag_controls(commands: &mut Commands, window: WindowId, controls: &LayoutEntities) {
    for (entity, ui) in control_refs(window, controls) {
        commands.entity(entity).insert(UiCtl(ui));
    }
}

/// What a widget reported, before it is tied to a control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WidgetInput {
    Activate,
    Bool(bool),
    Scalar(f32),
    /// The chosen child (radio group, list, tab list); `None` = nothing.
    Choice(Option<Entity>),
}

/// The control at or above `target` and its entity: walks up to the first
/// `UiCtl` and takes the child it came through as the cell when that control
/// lists it in its cells.
pub fn control_at(
    target: Entity,
    ctl: impl Fn(Entity) -> Option<UiRef>,
    cells: impl Fn(Entity) -> Option<Vec<Entity>>,
    parent: impl Fn(Entity) -> Option<Entity>,
) -> Option<(Entity, UiRef)> {
    let (mut at, mut via) = (target, None);
    loop {
        if let Some(mut ui) = ctl(at) {
            ui.cell = via.and_then(|child| index_in(cells(at)?, child));
            return Some((at, ui));
        }
        via = Some(at);
        at = parent(at)?;
    }
}

fn index_in(cells: Vec<Entity>, child: Entity) -> Option<u16> {
    cells.iter().position(|&c| c == child)?.try_into().ok()
}

/// The command for one widget input at the control `ui`. A choice is the
/// chosen child's position in the control's `cells`; a choice outside them
/// (or none) is no command.
pub fn command(ui: UiRef, input: WidgetInput, cells: Option<&[Entity]>) -> Option<UiCommand> {
    let art = match input {
        WidgetInput::Activate => UiArt::Click {
            button: Btn::Left,
            count: 1,
        },
        WidgetInput::Bool(on) => UiArt::Toggle { on },
        WidgetInput::Scalar(v) => UiArt::Value(v),
        WidgetInput::Choice(chosen) => UiArt::Select {
            index: index_in(cells?.to_vec(), chosen?)?,
        },
    };
    Some(UiCommand { ui, art })
}

/// Registers `UiCommand`, the translator and carrying.
pub struct UiCommandPlugin;

impl Plugin for UiCommandPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<UiCommand>()
            .init_resource::<Carry>()
            .init_resource::<CarryLook>()
            .add_observer(|ev: On<Activate>, w: Translate| w.send(ev.entity, WidgetInput::Activate))
            .add_observer(|ev: On<ValueChange<bool>>, w: Translate| {
                w.send(ev.source, WidgetInput::Bool(ev.value))
            })
            .add_observer(|ev: On<ValueChange<f32>>, w: Translate| {
                w.send(ev.source, WidgetInput::Scalar(ev.value))
            })
            .add_observer(|ev: On<ValueChange<Entity>>, w: Translate| {
                w.send(ev.source, WidgetInput::Choice(Some(ev.value)))
            })
            .add_observer(|ev: On<ValueChange<Option<Entity>>>, w: Translate| {
                w.send(ev.source, WidgetInput::Choice(ev.value))
            })
            .add_observer(press)
            .add_observer(release)
            .add_systems(Update, follow_pointer.before(FocusSystems::Close));
    }
}

/// The controls the window service tagged, found from the entity an event
/// came to.
#[derive(SystemParam)]
struct Tagged<'w, 's> {
    ctls: Query<'w, 's, &'static UiCtl>,
    cells: Query<'w, 's, &'static UiCells>,
    firsts: Query<'w, 's, &'static CellsFrom>,
    roots: Query<'w, 's, (), With<WindowRoot>>,
    parents: Query<'w, 's, &'static ChildOf>,
}

impl Tagged<'_, '_> {
    fn cells(&self, control: Entity) -> Option<Vec<Entity>> {
        self.cells.get(control).ok().map(|c| c.0.clone())
    }

    fn parent(&self, entity: Entity) -> Option<Entity> {
        self.parents.get(entity).ok().map(ChildOf::parent)
    }

    /// The control at or above `target` ([`control_at`]) with its cell
    /// numbered from the lattice's [`CellsFrom`], and the cell's entity.
    fn at(&self, target: Entity) -> Option<(Entity, UiRef, Option<Entity>)> {
        let (control, mut ui) = control_at(
            target,
            |e| self.ctls.get(e).ok().map(|c| c.0.clone()),
            |e| self.cells(e),
            |e| self.parent(e),
        )?;
        let cells = self.cells.get(control).ok();
        let cell = ui.cell.and_then(|i| cells?.0.get(usize::from(i)).copied());
        let first = self.firsts.get(control).map_or(0, |first| first.0);
        ui.cell = ui.cell.map(|i| i + first);
        Some((control, ui, cell))
    }

    /// The window `target` lies in, as the control its root is (the
    /// register's entry, `cell` none).
    fn root(&self, target: Entity) -> Option<UiRef> {
        let root = std::iter::successors(Some(target), |&e| self.parent(e))
            .find(|&e| self.roots.contains(e))?;
        self.ctls.get(root).ok().map(|c| c.0.clone())
    }
}

#[derive(SystemParam)]
struct Translate<'w, 's> {
    tagged: Tagged<'w, 's>,
    own: Query<'w, 's, (), With<OwnCommand>>,
    out: MessageWriter<'w, UiCommand>,
}

impl Translate<'_, '_> {
    fn send(mut self, target: Entity, input: WidgetInput) {
        if self.own.contains(target) {
            return;
        }
        let Some((control, ui, _)) = self.tagged.at(target) else {
            return;
        };
        // A choice is one of the control's cells.
        let choices = match input {
            WidgetInput::Choice(_) => self.tagged.cells(control),
            _ => None,
        };
        if let Some(cmd) = command(ui, input, choices.as_deref()) {
            self.out.write(cmd);
        }
    }
}

/// The inventory's window. Every way of `InventoryOperationRequest` between
/// two containers has the inventory at one end (`packets::agent::inventory`),
/// so a drop between it and another window is that window's to read.
pub const INVENTORY: WindowId = WindowId("inventory");

/// The window whose feature reads `cmd` (KONZEPT/06 §6.3.4): a drop goes to
/// its target, everything else to its own window; a drop between the
/// inventory and a window W goes to W either way.
pub fn reader_of(cmd: &UiCommand) -> WindowId {
    match &cmd.art {
        UiArt::Drop { from } if cmd.ui.window == INVENTORY => from.window,
        _ => cmd.ui.window,
    }
}

/// The commands one window's feature reads ([`reader_of`]), for its
/// `MessageReader<UiCommand>`.
pub fn for_window<'a>(
    reader: &'a mut MessageReader<UiCommand>,
    window: WindowId,
) -> impl Iterator<Item = &'a UiCommand> + 'a {
    reader.read().filter(move |c| reader_of(c) == window)
}

/// Where the pointer is, for carrying.
#[derive(Debug, Clone, PartialEq)]
enum Spot {
    /// A cell of a lattice that is switched on, and whether an icon lies on it.
    Cell { ui: UiRef, full: bool },
    /// The rest of a window, as its root: frame, background, a button, a
    /// cell switched off. Putting down there is a drop at the root, as the
    /// old storage put an item down at a press anywhere over its window
    /// (`client/src/plugins/hud/storage/ui.rs:655-682`); a button pressed
    /// then still gets its click.
    Window(UiRef),
    /// UI of no window (the old HUD's), or of a window whose root is no control.
    Interface,
    /// No UI: the world behind it.
    Outside,
}

/// What the pointer did.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    Press {
        at: Spot,
        button: Btn,
        count: u8,
    },
    /// The left button let go.
    Release(Spot),
    /// Esc, or the cell carried from went away.
    Cancel,
}

/// What the pointer carries: the cell it was taken from, and whether the
/// button that took it is still down.
#[derive(Debug, Clone, PartialEq)]
struct Carried {
    from: UiRef,
    held: bool,
}

/// One step of carrying and the commands it makes. Nothing carried: a press
/// on a cell is a click, and a left press on a full cell takes it up.
/// Carried: letting go while the button is still down, or the next press,
/// puts it down where the pointer is; the right button, Esc or a press on its
/// own cell put it back, and the second press of a double click there is
/// still a double click.
fn carry(carried: Option<Carried>, step: Step) -> (Option<Carried>, Vec<UiCommand>) {
    let Some(Carried { from, held }) = carried else {
        let Step::Press {
            at: Spot::Cell { ui, full },
            button,
            count,
        } = step
        else {
            return (None, Vec::new());
        };
        let click = UiCommand {
            ui: ui.clone(),
            art: UiArt::Click { button, count },
        };
        if !full || button != Btn::Left {
            return (None, vec![click]);
        }
        let start = UiCommand {
            ui: ui.clone(),
            art: UiArt::DragStart,
        };
        let carried = Carried {
            from: ui,
            held: true,
        };
        return (Some(carried), vec![click, start]);
    };
    let release = matches!(step, Step::Release(_));
    let back = || UiCommand {
        ui: from.clone(),
        art: UiArt::DragCancel { from: from.clone() },
    };
    let ended = match step {
        Step::Cancel => vec![back()],
        Step::Press { at, button, count } => {
            let own = matches!(&at, Spot::Cell { ui, .. } if *ui == from);
            match (own, button) {
                (true, _) if count > 1 => {
                    let double = UiCommand {
                        ui: from.clone(),
                        art: UiArt::Click { button, count },
                    };
                    vec![back(), double]
                }
                (true, _) | (false, Btn::Right) => vec![back()],
                (false, Btn::Left) => put_down(&from, at).into_iter().collect(),
            }
        }
        Step::Release(at) if held => put_down(&from, at).into_iter().collect(),
        Step::Release(_) => Vec::new(),
    };
    if !ended.is_empty() {
        return (None, ended);
    }
    let held = held && !release;
    (Some(Carried { from, held }), Vec::new())
}

/// Putting down at `spot` what was taken from `from`: a drop on another cell
/// or a window's root, or outside every window; `None` keeps it at the
/// pointer (on its own cell, over UI of no window).
fn put_down(from: &UiRef, spot: Spot) -> Option<UiCommand> {
    let (ui, art) = match spot {
        Spot::Cell { ui, .. } if ui == *from => return None,
        Spot::Cell { ui, .. } | Spot::Window(ui) => (ui, UiArt::Drop { from: from.clone() }),
        Spot::Outside => (from.clone(), UiArt::DropOutside { from: from.clone() }),
        Spot::Interface => return None,
    };
    Some(UiCommand { ui, art })
}

/// What the pointer carries, and while it does the cell it came from with
/// the icon at the pointer.
#[derive(Resource, Default)]
struct Carry {
    carried: Option<Carried>,
    shown: Option<(Entity, Entity)>,
}

/// The layer of the icon at the pointer; the client sets it, as
/// `TooltipLook`'s.
#[derive(Resource, Debug, Clone)]
pub struct CarryLook {
    pub layer: GlobalZIndex,
}

impl Default for CarryLook {
    /// Over the tooltip's own layer.
    fn default() -> Self {
        Self {
            layer: GlobalZIndex(i32::MAX),
        }
    }
}

/// The icon at the pointer.
#[derive(Component)]
pub(crate) struct CarriedIcon;

#[derive(SystemParam)]
struct Carrying<'w, 's> {
    tagged: Tagged<'w, 's>,
    nodes: Query<'w, 's, (), With<Node>>,
    off: Query<'w, 's, (), With<InteractionDisabled>>,
    faces: Query<'w, 's, (&'static CellFace, Option<&'static ComputedUiTargetCamera>)>,
    icons: Query<'w, 's, &'static ImageNode>,
    carry: ResMut<'w, Carry>,
    look: Res<'w, CarryLook>,
    ui_scale: Option<Res<'w, UiScale>>,
    out: MessageWriter<'w, UiCommand>,
    commands: Commands<'w, 's>,
}

impl Carrying<'_, '_> {
    /// What lies at `target`, the entity a pointer event came to, and the
    /// cell there: what is no UI node is the world behind the windows.
    fn spot(&self, target: Entity) -> (Spot, Option<Entity>) {
        if !self.nodes.contains(target) {
            return (Spot::Outside, None);
        }
        match self.tagged.at(target) {
            Some((_, ui, Some(cell))) if !self.off.contains(cell) => {
                let face = self.faces.get(cell).ok();
                let full = face.is_some_and(|(face, _)| self.icons.contains(face.icon));
                (Spot::Cell { ui, full }, Some(cell))
            }
            _ => {
                let window = self.tagged.root(target);
                (window.map_or(Spot::Interface, Spot::Window), None)
            }
        }
    }

    /// Takes `step`, writes its commands, and shows or takes away the icon
    /// at the pointer.
    fn step(&mut self, step: Step, cell: Option<Entity>, pointer: Vec2) {
        let (carried, out) = carry(self.carry.carried.take(), step);
        match (&carried, cell) {
            (Some(_), Some(cell)) if self.carry.shown.is_none() => self.show(cell, pointer),
            (None, _) => {
                if let Some((_, icon)) = self.carry.shown.take() {
                    self.commands.entity(icon).try_despawn();
                }
            }
            _ => {}
        }
        self.carry.carried = carried;
        self.out.write_batch(out);
    }

    /// The carried cell's icon at the pointer. The original has one dragged
    /// control for all windows, 32 x 32 (`GDR_SELECTED_ITEM`,
    /// `ginterface.txt`); ours is as large as the cell's slot.
    fn show(&mut self, cell: Entity, pointer: Vec2) {
        let Ok((face, camera)) = self.faces.get(cell) else {
            return;
        };
        let Ok(image) = self.icons.get(face.icon) else {
            return;
        };
        let side = SLOT_SIDE * face.scale;
        let at = self.top_left(pointer, side);
        let mut icon = self.commands.spawn((
            Name::new("Carried"),
            CarriedIcon,
            abs_node((at.x, at.y, side, side), 1.0),
            image.clone(),
            self.look.layer,
            Pickable::IGNORE,
        ));
        if let Some(camera) = camera.and_then(ComputedUiTargetCamera::get) {
            icon.insert(UiTargetCamera(camera));
        }
        self.carry.shown = Some((cell, icon.id()));
    }

    /// The top left of an icon of `side` centred on the pointer, in the UI's
    /// pixels, which `UiScale` multiplies.
    fn top_left(&self, pointer: Vec2, side: f32) -> Vec2 {
        let scale = self.ui_scale.as_ref().map_or(1.0, |scale| scale.0);
        pointer / scale - side / 2.0
    }
}

/// A press: a click on a cell, and taking up or putting down (`carry`).
fn press(ev: On<PointerPress>, mut carrying: Carrying) {
    // a global observer sees the event at every entity it rises through
    if ev.entity != ev.original_event_target() {
        return;
    }
    let button = match ev.button {
        PointerButton::Primary => Btn::Left,
        PointerButton::Secondary => Btn::Right,
        PointerButton::Middle => return,
    };
    let (at, cell) = carrying.spot(ev.entity);
    let count = ev.count;
    carrying.step(Step::Press { at, button, count }, cell, ev.pointer.position);
}

/// Letting the left button go ends a drag (`carry`).
fn release(ev: On<PointerRelease>, mut carrying: Carrying) {
    let first = ev.entity == ev.original_event_target();
    if !first || ev.button != PointerButton::Primary {
        return;
    }
    let (at, _) = carrying.spot(ev.entity);
    carrying.step(Step::Release(at), None, ev.pointer.position);
}

/// Keeps the carried icon at the mouse. Esc puts what is carried back, and is
/// used up by that ([`EscConsumed`]); so does its cell going away with its window.
fn follow_pointer(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    pointers: Query<(&PointerId, &PointerLocation)>,
    mut nodes: Query<&mut Node, With<CarriedIcon>>,
    mut consumed: Option<ResMut<EscConsumed>>,
    mut carrying: Carrying,
) {
    let Some((cell, icon)) = carrying.carry.shown else {
        return;
    };
    let side = (carrying.faces.get(cell).ok()).map(|(face, _)| SLOT_SIDE * face.scale);
    let esc = keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape));
    if let (true, Some(consumed)) = (esc, &mut consumed) {
        consumed.claim();
    }
    let (Some(side), false) = (side, esc) else {
        carrying.step(Step::Cancel, None, Vec2::ZERO);
        return;
    };
    let mouse = pointers.iter().find(|(id, _)| id.is_mouse());
    let Some(location) = mouse.and_then(|(_, at)| at.location.as_ref()) else {
        return;
    };
    if let Ok(mut node) = nodes.get_mut(icon) {
        let at = carrying.top_left(location.position, side);
        *node = abs_node((at.x, at.y, side, side), 1.0);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::backend::HitData;
    use bevy::picking::pointer::Location;
    use sro_layout::preprocess::Defines;
    use sro_layout::tree::read_resinfo;

    use super::*;

    const EXCHANGE: WindowId = WindowId("exchange");

    fn ui(key: &str, cell: Option<u16>) -> UiRef {
        UiRef {
            window: EXCHANGE,
            key: CtlKey(key.into()),
            cell,
        }
    }

    /// A control's key is its NAME from the layout, without a cell.
    #[test]
    fn a_control_is_keyed_by_its_name() {
        let text = "Interface Text\nSection = Create,\"0,0,100,100\",\"0\"\n{\n\
            GDR_EXCHANGE_BUTTON_EXCHANGE:CIFButton\n{\nRect=RECT,\"1,2,3,4\"\nDDJ=STRING,\"\"\n}\n\
            GDR_EXCHANGE_LAT_MY:CIFLattice\n{\nRect=RECT,\"5,6,72,36\"\nDDJ=STRING,\"\"\n}\n}\n";
        let doc = read_resinfo("ifexchange.txt", text.as_bytes(), &Defines::default()).unwrap();
        let mut world = World::new();
        let mut controls = LayoutEntities::default();
        for node in &doc.windows[0].root {
            controls
                .by_key
                .insert(node.key.clone(), world.spawn_empty().id());
        }
        let mut refs: Vec<UiRef> = control_refs(EXCHANGE, &controls).map(|(_, r)| r).collect();
        refs.sort_by(|a, b| a.key.0.cmp(&b.key.0));
        assert_eq!(
            refs,
            [
                ui("GDR_EXCHANGE_BUTTON_EXCHANGE", None),
                ui("GDR_EXCHANGE_LAT_MY", None)
            ]
        );
    }

    /// A sequence of widget inputs becomes the same sequence of commands; a
    /// click inside a cell names the cell, a choice its position, and an input
    /// below no control or a choice outside the cells is none.
    #[test]
    fn widget_inputs_become_ui_commands_in_order() {
        let mut world = World::new();
        let [root, button, label, lattice, c0, c1, icon, stray] =
            [(); 8].map(|_| world.spawn_empty().id());
        let ctls = HashMap::from([(button, ui("BTN", None)), (lattice, ui("LAT", None))]);
        let cells = HashMap::from([(lattice, vec![c0, c1])]);
        let parents = HashMap::from([
            (button, root),
            (label, button),
            (lattice, root),
            (c0, lattice),
            (c1, lattice),
            (icon, c1),
        ]);
        let translate = |target: Entity, input: WidgetInput| -> Option<UiCommand> {
            let (control, at) = control_at(
                target,
                |e| ctls.get(&e).cloned(),
                |e| cells.get(&e).cloned(),
                |e| parents.get(&e).copied(),
            )?;
            command(at, input, cells.get(&control).map(Vec::as_slice))
        };
        let inputs = [
            (label, WidgetInput::Activate),
            (icon, WidgetInput::Activate),
            (button, WidgetInput::Bool(true)),
            (lattice, WidgetInput::Scalar(0.5)),
            (lattice, WidgetInput::Choice(Some(c1))),
            (lattice, WidgetInput::Choice(Some(stray))),
            (lattice, WidgetInput::Choice(None)),
            (root, WidgetInput::Activate),
            (stray, WidgetInput::Activate),
        ];
        let got: Vec<UiCommand> = inputs
            .into_iter()
            .filter_map(|(t, i)| translate(t, i))
            .collect();
        let click = UiArt::Click {
            button: Btn::Left,
            count: 1,
        };
        let want = [
            (ui("BTN", None), click.clone()),
            (ui("LAT", Some(1)), click),
            (ui("BTN", None), UiArt::Toggle { on: true }),
            (ui("LAT", None), UiArt::Value(0.5)),
            (ui("LAT", None), UiArt::Select { index: 1 }),
        ]
        .map(|(ui, art)| UiCommand { ui, art });
        assert_eq!(got, want);
    }

    #[derive(Resource, Default)]
    struct Seen(Vec<UiCommand>);

    fn read_exchange(mut reader: MessageReader<UiCommand>, mut seen: ResMut<Seen>) {
        seen.0.extend(for_window(&mut reader, EXCHANGE).cloned());
    }

    /// In an app: one event at a widget is exactly one command, a cell is
    /// named by its lattice's numbering, a widget that makes its own commands
    /// makes none here, and a window's reader sees only its own window's.
    #[test]
    fn a_window_reads_its_commands() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, UiCommandPlugin))
            .init_resource::<Seen>()
            .add_systems(Update, read_exchange);
        let world = app.world_mut();
        let ok = world.spawn(UiCtl(ui("BTN", None))).id();
        let label = world.spawn(ChildOf(ok)).id();
        let mut other = ui("BTN", None);
        other.window = WindowId("party");
        let elsewhere = world.spawn(UiCtl(other)).id();
        let lattice = world.spawn((UiCtl(ui("LAT", None)), CellsFrom(13))).id();
        let cell = world.spawn(ChildOf(lattice)).id();
        world.entity_mut(lattice).insert(UiCells(vec![cell]));
        let arrow = world.spawn((UiCtl(ui("PREV", None)), OwnCommand)).id();

        for entity in [label, elsewhere, cell, arrow] {
            world.trigger(Activate { entity });
        }
        world.trigger(ValueChange {
            source: ok,
            value: false,
            is_final: true,
        });
        app.update();

        let click = UiArt::Click {
            button: Btn::Left,
            count: 1,
        };
        let want = [
            cmd(&ui("BTN", None), click.clone()),
            cmd(&ui("LAT", Some(13)), click),
            cmd(&ui("BTN", None), UiArt::Toggle { on: false }),
        ];
        assert_eq!(app.world().resource::<Seen>().0, want);
    }

    fn cmd(ui: &UiRef, art: UiArt) -> UiCommand {
        UiCommand {
            ui: ui.clone(),
            art,
        }
    }

    /// A drop is its target's, except one between the inventory and a window
    /// W, which is W's either way; the rest is its own window's.
    #[test]
    fn every_command_has_one_reader() {
        let at = |window, key: &str| UiRef {
            window,
            key: CtlKey(key.into()),
            cell: Some(0),
        };
        let (storage, quickbar) = (WindowId("storage"), WindowId("quickbar"));
        let (bag, store) = (at(INVENTORY, "BAG"), at(storage, "STORE"));
        let onto = |to: &UiRef, from: &UiRef| cmd(to, UiArt::Drop { from: from.clone() });
        let skill = at(WindowId("skill"), "SKILLS");
        let cases = [
            (onto(&store, &bag), storage),
            (onto(&bag, &store), storage),
            (onto(&bag, &bag), INVENTORY),
            (onto(&at(quickbar, "BAR"), &skill), quickbar),
            (cmd(&bag, UiArt::DragStart), INVENTORY),
        ];
        for (c, reader) in cases {
            assert_eq!(reader_of(&c), reader, "{c:?}");
        }
    }

    fn on_cell(n: u16, full: bool) -> Spot {
        Spot::Cell {
            ui: ui("LAT", Some(n)),
            full,
        }
    }

    fn press_at(at: &Spot, button: Btn) -> Step {
        Step::Press {
            at: at.clone(),
            button,
            count: 1,
        }
    }

    fn run(steps: &[Step]) -> (Option<Carried>, Vec<UiCommand>) {
        let mut carried = None;
        let mut got = Vec::new();
        for step in steps {
            let (next, out) = carry(carried, step.clone());
            carried = next;
            got.extend(out);
        }
        (carried, got)
    }

    /// Carrying step by step: the commands of each sequence, and whether
    /// something is still carried at its end.
    #[test]
    fn carrying_takes_up_and_puts_down() {
        let (a, b) = (on_cell(0, true), on_cell(1, false));
        let root = ui("ROOT", None);
        let window = Spot::Window(root.clone());
        let from = ui("LAT", Some(0));
        let click = |n, button| cmd(&ui("LAT", Some(n)), UiArt::Click { button, count: 1 });
        let taken = [click(0, Btn::Left), cmd(&from, UiArt::DragStart)];
        let dropped = cmd(&ui("LAT", Some(1)), UiArt::Drop { from: from.clone() });
        let on_root = cmd(&root, UiArt::Drop { from: from.clone() });
        let back = cmd(&from, UiArt::DragCancel { from: from.clone() });
        let outside = cmd(&from, UiArt::DropOutside { from: from.clone() });
        let left = |spot: &Spot| press_at(spot, Btn::Left);
        let right = |spot: &Spot| press_at(spot, Btn::Right);
        let up = |spot: &Spot| Step::Release(spot.clone());
        let no_window = Spot::Interface;
        let cases = [
            // dragged onto another cell, onto the rest of a window, out of all
            (vec![left(&a), up(&b)], Some(dropped.clone()), false),
            (vec![left(&a), up(&window)], Some(on_root), false),
            (vec![left(&a), up(&Spot::Outside)], Some(outside), false),
            // click to take, click to put down
            (vec![left(&a), up(&a), left(&b)], Some(dropped), false),
            // over UI of no window it stays at the pointer
            (vec![left(&a), up(&no_window), left(&no_window)], None, true),
            // back by its own cell, the right button, Esc
            (vec![left(&a), up(&a), left(&a)], Some(back.clone()), false),
            (vec![left(&a), right(&b)], Some(back.clone()), false),
            (vec![left(&a), Step::Cancel], Some(back.clone()), false),
        ];
        for (steps, end, carrying) in cases {
            let (carried, got) = run(&steps);
            let want: Vec<_> = taken.iter().cloned().chain(end).collect();
            assert_eq!(got, want, "{steps:?}");
            assert_eq!(carried.is_some(), carrying, "{steps:?}");
        }
        // a double click on a full cell: put back by the second press, which
        // is a double click too
        let twice = Step::Press {
            at: a.clone(),
            button: Btn::Left,
            count: 2,
        };
        let (carried, got) = run(&[left(&a), up(&a), twice]);
        let double = UiArt::Click {
            button: Btn::Left,
            count: 2,
        };
        let end = [back, cmd(&from, double)];
        let want: Vec<_> = taken.iter().cloned().chain(end).collect();
        assert_eq!(got, want);
        assert_eq!(carried, None);
        // an empty cell and the right button only click
        let (carried, got) = run(&[left(&b), right(&a)]);
        assert_eq!(got, [click(1, Btn::Left), click(0, Btn::Right)]);
        assert_eq!(carried, None);
    }

    fn read_all(mut reader: MessageReader<UiCommand>, mut seen: ResMut<Seen>) {
        seen.0.extend(reader.read().cloned());
    }

    /// A window under its root (register entry ROOT): a background control
    /// and a lattice of one cell counting from `first`, an icon on it.
    fn open_window(world: &mut World, window: WindowId, first: u16) -> [Entity; 2] {
        let at = |key: &str| UiRef {
            window,
            key: CtlKey(key.into()),
            cell: None,
        };
        let root = (Node::default(), WindowRoot(window), UiCtl(at("ROOT")));
        let root = world.spawn(root).id();
        let tile = (Node::default(), UiCtl(at("BGTILE")), ChildOf(root));
        let tile = world.spawn(tile).id();
        let lattice = (Node::default(), UiCtl(at("LAT")), ChildOf(root));
        let lattice = world.spawn((lattice, CellsFrom(first))).id();
        let icon = world.spawn(ImageNode::default()).id();
        let overlay = world.spawn_empty().id();
        let face = CellFace {
            icon,
            overlay,
            scale: 1.0,
        };
        let cell = world.spawn((Node::default(), face, ChildOf(lattice))).id();
        world.entity_mut(lattice).insert(UiCells(vec![cell]));
        [tile, cell]
    }

    /// The mouse at one place of an 800 x 600 target, and a hit for it.
    fn mouse() -> (Pointer, HitData) {
        let target = NormalizedRenderTarget::None {
            width: 800,
            height: 600,
        };
        let position = Vec2::new(100.0, 50.0);
        let pointer = Pointer::new(PointerId::Mouse, Location { target, position });
        (pointer, HitData::new(Entity::PLACEHOLDER, 0.0, None, None))
    }

    fn carried_icons(world: &mut World) -> usize {
        let mut icons = world.query_filtered::<(), With<CarriedIcon>>();
        icons.iter(world).count()
    }

    /// In an app, three drags from a full cell of the inventory: onto the
    /// storage's cell, onto its background, which is the storage's root, and
    /// out of every window. Each is a click, a drag start and its end, with
    /// the icon at the pointer in between.
    #[test]
    fn a_drag_ends_on_a_cell_on_a_window_or_outside() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, UiCommandPlugin))
            .init_resource::<Seen>()
            .add_systems(Update, read_all);
        let storage = WindowId("storage");
        let world = app.world_mut();
        let [_, bag] = open_window(world, INVENTORY, 13);
        let [tile, store] = open_window(world, storage, 0);
        let outside = world.spawn_empty().id();
        let button = PointerButton::Primary;
        for entity in [store, tile, outside] {
            let (pointer, hit) = mouse();
            world.trigger(PointerPress {
                entity: bag,
                pointer,
                button,
                hit,
                count: 1,
            });
            world.flush();
            assert_eq!(carried_icons(world), 1);
            let (pointer, hit) = mouse();
            world.trigger(PointerRelease {
                entity,
                pointer,
                button,
                hit,
            });
            world.flush();
            assert_eq!(carried_icons(world), 0);
        }
        app.update();

        let at = |window, key: &str, cell| UiRef {
            window,
            key: CtlKey(key.into()),
            cell,
        };
        let from = at(INVENTORY, "LAT", Some(13));
        let click = UiArt::Click {
            button: Btn::Left,
            count: 1,
        };
        let ends = [
            cmd(
                &at(storage, "LAT", Some(0)),
                UiArt::Drop { from: from.clone() },
            ),
            cmd(
                &at(storage, "ROOT", None),
                UiArt::Drop { from: from.clone() },
            ),
            cmd(&from, UiArt::DropOutside { from: from.clone() }),
        ];
        let want: Vec<_> = (ends.into_iter())
            .flat_map(|end| [cmd(&from, click.clone()), cmd(&from, UiArt::DragStart), end])
            .collect();
        assert_eq!(app.world().resource::<Seen>().0, want);
    }
}
