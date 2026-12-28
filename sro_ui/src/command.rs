//! The one input message of the windows (KONZEPT/06 §6.3.4): what the player
//! did to which control, as `UiCommand`.
//!
//! Idea: a feature never reads Bevy's widget events. Every control carries
//! `UiCtl` with its `UiRef` (window name, control NAME from the layout); one
//! translator turns `Activate` and `ValueChange` into a `UiCommand` for the
//! first `UiCtl` above the event's target. A control whose children are cells,
//! rows or tabs lists them in `UiCells`; the child the event came through gives
//! `cell` (or, for a choice, `index`).

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use sro_layout::tree::CtlKey;

use crate::layout::LayoutEntities;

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

/// Registers `UiCommand` and the translator.
pub struct UiCommandPlugin;

impl Plugin for UiCommandPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<UiCommand>()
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
            });
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct Translate<'w, 's> {
    ctls: Query<'w, 's, &'static UiCtl>,
    cells: Query<'w, 's, &'static UiCells>,
    parents: Query<'w, 's, &'static ChildOf>,
    out: MessageWriter<'w, UiCommand>,
}

impl Translate<'_, '_> {
    fn send(mut self, target: Entity, input: WidgetInput) {
        let cells = |e| self.cells.get(e).ok().map(|c| c.0.clone());
        let Some((control, ui)) = control_at(
            target,
            |e| self.ctls.get(e).ok().map(|c| c.0.clone()),
            cells,
            |e| self.parents.get(e).ok().map(ChildOf::parent),
        ) else {
            return;
        };
        // A choice is one of the control's cells.
        let choices = match input {
            WidgetInput::Choice(_) => cells(control),
            _ => None,
        };
        if let Some(cmd) = command(ui, input, choices.as_deref()) {
            self.out.write(cmd);
        }
    }
}

/// The commands of one window, for its feature's `MessageReader<UiCommand>`.
pub fn for_window<'a>(
    reader: &'a mut MessageReader<UiCommand>,
    window: WindowId,
) -> impl Iterator<Item = &'a UiCommand> + 'a {
    reader.read().filter(move |c| c.ui.window == window)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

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

    /// In an app: one event at a widget is exactly one command, and a window's
    /// reader sees only its own window's.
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

        world.trigger(Activate { entity: label });
        world.trigger(Activate { entity: elsewhere });
        world.trigger(ValueChange {
            source: ok,
            value: false,
            is_final: true,
        });
        app.update();

        let seen = &app.world().resource::<Seen>().0;
        let want = [
            UiArt::Click {
                button: Btn::Left,
                count: 1,
            },
            UiArt::Toggle { on: false },
        ]
        .map(|art| UiCommand {
            ui: ui("BTN", None),
            art,
        });
        assert_eq!(seen[..], want);
    }
}
