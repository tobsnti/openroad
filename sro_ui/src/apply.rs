//! The one binding system (KONZEPT/06 §6.3.3): what a window's pure `bind`
//! says is written onto its controls.
//!
//! Idea: `bind` addresses controls by their NAME (`Target`); the window
//! service has tagged each control with that name (`UiCtl`), and a lattice
//! lists its cells (`UiCells`). While the window is open, one system per
//! window runs `bind` again when the window's state changes, or when the
//! window or a lattice's cells were just built. It compares the operations
//! with the ones it wrote last (`LastBind` on the root) and writes only those
//! that differ: the text of a label, an image, shown or hidden, enabled,
//! ticked, a gauge's share, a tooltip, a cell's icon with its count and plus
//! level, the number a lattice's cells count from. What a later building
//! block brings (rows, a choice, a text key) waits for that block and says so
//! once.

use std::collections::{HashMap, HashSet};

use bevy::ecs::system::SystemParam;
use bevy::log::warn_once;
use bevy::prelude::*;
use bevy::ui::{Checked, InteractionDisabled};
use sro_layout::tree::CtlKey;

use crate::bind::{Bind, Op, Target, WindowSpec};
use crate::command::{CellsFrom, UiCells, UiCtl};
use crate::gauge::Gauge;
use crate::lattice::{write_icon, CellFace};
use crate::layout::media_path;
use crate::skin::ImageButtonStyle;
use crate::tooltip::TooltipSource;
use crate::windows::{WindowLook, WindowRoot};

/// What the binding system last wrote onto a window. A window built anew has
/// none, so it gets everything.
#[derive(Component, Default)]
pub(crate) struct LastBind(Bind);

/// The operations of `new` that differ from the one at the same place in
/// `last`. `bind` writes the same targets in the same order for every state,
/// each once, so the place is the comparison; an operation that moved is
/// written again, which costs a write and changes nothing.
pub(crate) fn changed<'a>(
    last: &'a [(Target, Op)],
    new: &'a [(Target, Op)],
) -> impl Iterator<Item = &'a (Target, Op)> {
    new.iter()
        .enumerate()
        .filter(move |(i, op)| last.get(*i) != Some(*op))
        .map(|(_, op)| op)
}

/// Why an operation found no node.
enum Miss {
    /// The layout has no control of that name, or the lattice no such cell.
    Unknown,
    /// The lattice has not made its cells yet; they are written once it has.
    Pending,
    /// Rows wait for their building block.
    Waits,
    /// The control has no text node to show a text in: a frame, or art whose
    /// data names no text (`spawn_node`).
    NoText,
}

/// Writes `W::bind` onto `W`'s window while it is open. A window registered
/// before its feature made its state has nothing to show yet.
pub(crate) fn apply_bind<W: WindowSpec>(
    state: Option<Res<W::Zustand>>,
    mut roots: Query<(Entity, &WindowRoot, Option<&mut LastBind>)>,
    made_cells: Query<&UiCtl, Added<UiCells>>,
    tagged: Query<(Entity, &UiCtl)>,
    mut controls: Controls,
    mut warned: Local<HashSet<CtlKey>>,
) {
    let Some(state) = state else {
        return;
    };
    let Some((root, _, last)) = roots.iter_mut().find(|(_, root, _)| root.0 == W::ID) else {
        return;
    };
    // a lattice makes its cells once their images are loaded, after its window
    let cells_made = made_cells.iter().any(|ctl| ctl.0.window == W::ID);
    if !state.is_changed() && last.is_some() && !cells_made {
        return;
    }
    let mut b = Bind::default();
    W::bind(&state, &mut b);
    let by_key: HashMap<&CtlKey, Entity> = tagged
        .iter()
        .filter(|(_, ctl)| ctl.0.window == W::ID && ctl.0.cell.is_none())
        .map(|(entity, ctl)| (&ctl.0.key, entity))
        .collect();
    // the number of each lattice's first cell, from this bind: it may be new
    let firsts: HashMap<&CtlKey, u16> = (b.ops().iter())
        .filter_map(|(at, op)| match (at, op) {
            (Target::Ctl(key), Op::CellsFrom(first)) => Some((key, *first)),
            _ => None,
        })
        .collect();
    let written: &[(Target, Op)] = match &last {
        Some(last) if !cells_made => last.0.ops(),
        _ => &[],
    };
    for (at, op) in changed(written, b.ops()) {
        let (Target::Ctl(key) | Target::Cell(key, _) | Target::Row(key, _, _)) = at;
        let found = controls.find(&by_key, &firsts, at);
        let wrote = found.and_then(|entity| controls.write(entity, op));
        match wrote {
            Ok(()) | Err(Miss::Pending) => {}
            // one line per window and name; the log target names the count
            Err(Miss::Unknown) if warned.insert(key.clone()) => warn!(
                target: "ui.bind.unknown_key",
                "window {:?}: no {at:?} in its layout",
                W::ID.0
            ),
            Err(Miss::NoText) if warned.insert(key.clone()) => warn!(
                "window {:?}: {at:?} has no text node, {op:?} is not shown",
                W::ID.0
            ),
            Err(Miss::Unknown | Miss::NoText) => {}
            Err(Miss::Waits) => warn_once!("bind: rows wait for their building block"),
        }
    }
    match last {
        Some(mut last) => last.0 = b,
        None => {
            controls.commands.entity(root).insert(LastBind(b));
        }
    }
}

/// The nodes of a window's controls, to write operations onto.
#[derive(SystemParam)]
pub(crate) struct Controls<'w, 's> {
    cells: Query<'w, 's, &'static UiCells>,
    faces: Query<'w, 's, &'static CellFace>,
    children: Query<'w, 's, &'static Children>,
    texts: Query<'w, 's, &'static mut Text>,
    images: Query<'w, 's, &'static mut ImageNode>,
    styles: Query<'w, 's, &'static mut ImageButtonStyle>,
    asset_server: Res<'w, AssetServer>,
    look: Res<'w, WindowLook>,
    commands: Commands<'w, 's>,
}

impl Controls<'_, '_> {
    fn find(
        &self,
        by_key: &HashMap<&CtlKey, Entity>,
        firsts: &HashMap<&CtlKey, u16>,
        at: &Target,
    ) -> Result<Entity, Miss> {
        let (Target::Ctl(key) | Target::Cell(key, _) | Target::Row(key, _, _)) = at;
        let &control = by_key.get(key).ok_or(Miss::Unknown)?;
        match at {
            Target::Ctl(_) => Ok(control),
            Target::Cell(_, n) => {
                let cells = self.cells.get(control).map_err(|_| Miss::Pending)?;
                let first = firsts.get(key).copied().unwrap_or(0);
                let i = n.checked_sub(first).ok_or(Miss::Unknown)?;
                cells.0.get(usize::from(i)).copied().ok_or(Miss::Unknown)
            }
            Target::Row(..) => Err(Miss::Waits),
        }
    }

    fn write(&mut self, entity: Entity, op: &Op) -> Result<(), Miss> {
        match op {
            Op::Text(text) => {
                // a label's text is its child (`spawn_node`)
                let label = (self.children.get(entity).ok())
                    .and_then(|kids| kids.iter().find(|kid| self.texts.contains(*kid)));
                let shown = label.and_then(|kid| self.texts.get_mut(kid).ok());
                let mut shown = shown.ok_or(Miss::NoText)?;
                if shown.0 != *text {
                    shown.0.clone_from(text);
                }
            }
            Op::Image(Some(path)) => {
                let path = media_path(path);
                let image = self.asset_server.load(path.clone());
                // a button's state images lie next to its image, so they change with it
                if let Ok(mut style) = self.styles.get_mut(entity) {
                    let faces =
                        ImageButtonStyle::from_base(&self.asset_server, &path, image.clone());
                    *style = faces.unwrap_or(ImageButtonStyle {
                        normal: image.clone(),
                        ..default()
                    });
                }
                match self.images.get_mut(entity) {
                    Ok(mut node) => node.image = image,
                    Err(_) => {
                        self.commands.entity(entity).insert(ImageNode::new(image));
                    }
                }
            }
            Op::Image(None) => {
                self.commands.entity(entity).remove::<ImageNode>();
            }
            Op::Visible(on) => {
                let shown = if *on {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
                self.commands.entity(entity).insert(shown);
            }
            Op::Enabled(true) => {
                self.commands.entity(entity).remove::<InteractionDisabled>();
            }
            Op::Enabled(false) => {
                self.commands.entity(entity).insert(InteractionDisabled);
            }
            Op::Checked(true) => {
                self.commands.entity(entity).insert(Checked);
            }
            Op::Checked(false) => {
                self.commands.entity(entity).remove::<Checked>();
            }
            Op::Progress(share) => {
                self.commands.entity(entity).insert(Gauge(*share));
            }
            Op::Tooltip(Some(tooltip)) => {
                // a control is spawned ignoring the pointer; a tooltip needs `PointerOver`
                let tip = (TooltipSource(tooltip.clone()), Pickable::default());
                self.commands.entity(entity).insert(tip);
            }
            Op::Tooltip(None) => {
                self.commands.entity(entity).remove::<TooltipSource>();
            }
            Op::Icon { path, count, plus } => match self.faces.get(entity) {
                Ok(face) => {
                    let (font, path) = (&self.look.font, path.as_deref());
                    let assets = &self.asset_server;
                    write_icon(&mut self.commands, assets, font, face, path, *count, *plus);
                }
                Err(_) => warn_once!("bind: an icon outside a lattice waits for the slot block"),
            },
            Op::CellsFrom(first) => {
                self.commands.entity(entity).insert(CellsFrom(*first));
            }
            Op::TextKey(_) | Op::Rows(_) | Op::Selected(_) => {
                warn_once!("bind: {op:?} waits for its building block");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::bind::LayoutRef;
    use crate::command::{UiRef, WindowId};
    use crate::tooltip::Tooltip;

    fn ctl(key: &str) -> Target {
        Target::Ctl(CtlKey(key.to_string()))
    }

    /// Only what differs from the same place last time is written.
    #[test]
    fn only_differences_are_written() {
        let last = [
            (ctl("A"), Op::Text("1".into())),
            (ctl("B"), Op::Visible(true)),
        ];
        let new = [
            (ctl("A"), Op::Text("1".into())),
            (ctl("B"), Op::Visible(false)),
            (ctl("C"), Op::Checked(true)),
        ];
        let written: Vec<_> = changed(&last, &new).collect();
        assert_eq!(written, [&new[1], &new[2]]);
        assert_eq!(changed(&new, &new).count(), 0);
        assert_eq!(changed(&[], &new).count(), 3);
    }

    #[derive(Resource)]
    struct Login {
        shard: String,
        busy: bool,
    }

    struct LoginWindow;

    impl WindowSpec for LoginWindow {
        const ID: WindowId = WindowId("login");
        const LAYOUT: LayoutRef = LayoutRef::Class("CPSTitle");
        type Zustand = Login;
        fn bind(z: &Login, b: &mut Bind) {
            b.text("GDR_STA_SERVER", z.shard.clone());
            b.tooltip("GDR_STA_SERVER", Some(Tooltip::plain("Shard")));
            b.enabled("GDR_BTN_OK", !z.busy);
            b.visible("GDR_BTN_CHANNEL", false);
            b.cell("GDR_LATTICE", 1).enabled(!z.busy);
            b.text("GDR_NOT_THERE", "-");
        }
    }

    fn control(world: &mut World, key: &str) -> Entity {
        let ui = UiRef {
            window: LoginWindow::ID,
            key: CtlKey(key.to_string()),
            cell: None,
        };
        world.spawn((Node::default(), UiCtl(ui))).id()
    }

    /// An app with the binding system of `W` and what it needs.
    fn app_for<W: WindowSpec>() -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_resource::<WindowLook>()
        .add_systems(Update, apply_bind::<W>);
        app
    }

    /// The state goes onto the window's controls and a lattice's cells by
    /// their names, the window built anew shows it at once, a change writes
    /// only what differs, and a name the layout lacks is passed over.
    #[test]
    fn the_state_is_written_onto_the_controls() {
        let mut app = app_for::<LoginWindow>();
        let world = app.world_mut();
        let server = control(world, "GDR_STA_SERVER");
        world.entity_mut(server).insert(Pickable::IGNORE);
        let label = world.spawn((Text::new(""), ChildOf(server))).id();
        let ok = control(world, "GDR_BTN_OK");
        let channel = control(world, "GDR_BTN_CHANNEL");
        let lattice = control(world, "GDR_LATTICE");
        let cells = [
            world.spawn(Node::default()).id(),
            world.spawn(Node::default()).id(),
        ];
        world.entity_mut(lattice).insert(UiCells(cells.to_vec()));
        world.spawn(WindowRoot(LoginWindow::ID));
        world.insert_resource(Login {
            shard: "Xian".into(),
            busy: false,
        });
        app.update();

        let world = app.world();
        assert_eq!(world.get::<Text>(label).unwrap().0, "Xian");
        assert!(world.get::<TooltipSource>(server).is_some());
        assert_eq!(world.get::<Pickable>(server), Some(&Pickable::default()));
        assert!(world.get::<InteractionDisabled>(ok).is_none());
        assert_eq!(world.get::<Visibility>(channel), Some(&Visibility::Hidden));
        assert!(world.get::<InteractionDisabled>(cells[1]).is_none());

        // the label is not written again: its text did not change
        app.world_mut().get_mut::<Text>(label).unwrap().0 = "seen".into();
        app.world_mut().resource_mut::<Login>().busy = true;
        app.update();
        let world = app.world();
        assert_eq!(world.get::<Text>(label).unwrap().0, "seen");
        assert!(world.get::<InteractionDisabled>(ok).is_some());
        assert!(world.get::<InteractionDisabled>(cells[1]).is_some());
        assert!(world.get::<InteractionDisabled>(cells[0]).is_none());
    }

    #[derive(Resource)]
    struct Bag(Option<(u32, u8)>);

    struct BagWindow;

    impl WindowSpec for BagWindow {
        const ID: WindowId = WindowId("bag");
        const LAYOUT: LayoutRef = LayoutRef::Class("CIFInventory");
        type Zustand = Bag;
        fn bind(z: &Bag, b: &mut Bind) {
            let (icon, count, plus) = match z.0 {
                Some((count, plus)) => (Some("media://icon/item/bag.ddj"), Some(count), plus),
                None => (None, None, 0),
            };
            let tooltip =
                z.0.map(|(count, _)| Tooltip::plain(format!("{count} bags")));
            b.cell("GDR_LATTICE", 0)
                .icon(icon, count)
                .plus(plus)
                .tooltip(tooltip);
        }
    }

    /// A cell's icon is loaded as its path comes, its count and plus level
    /// lie over it, its tooltip is its `TooltipSource`, and an empty cell
    /// takes all of them away.
    #[test]
    fn a_cell_shows_its_icon_count_plus_level_and_tooltip() {
        let mut app = app_for::<BagWindow>();
        let world = app.world_mut();
        let ui = UiRef {
            window: BagWindow::ID,
            key: CtlKey("GDR_LATTICE".into()),
            cell: None,
        };
        let lattice = world.spawn((Node::default(), UiCtl(ui))).id();
        let (icon, overlay) = (
            world.spawn(Node::default()).id(),
            world.spawn(Node::default()).id(),
        );
        let face = CellFace {
            icon,
            overlay,
            scale: 1.0,
        };
        let cell = world.spawn(face).id();
        world.entity_mut(lattice).insert(UiCells(vec![cell]));
        world.spawn(WindowRoot(BagWindow::ID));
        world.insert_resource(Bag(Some((12, 3))));
        app.update();

        let world = app.world();
        let art = world.get::<ImageNode>(icon).unwrap().image.path().unwrap();
        assert_eq!(art.to_string(), "media://icon/item/bag.ddj");
        let over = world.get::<Children>(overlay).unwrap();
        // two digits and the plus level
        assert_eq!(over.len(), 3);
        let plus = over.iter().find_map(|kid| world.get::<Text>(kid));
        assert_eq!(plus.unwrap().0, "+3");
        let tip = TooltipSource(Tooltip::plain("12 bags"));
        assert_eq!(world.get::<TooltipSource>(cell), Some(&tip));

        app.world_mut().resource_mut::<Bag>().0 = None;
        app.update();
        let world = app.world();
        assert!(world.get::<ImageNode>(icon).is_none());
        assert!(world
            .get::<Children>(overlay)
            .is_none_or(|kids| kids.is_empty()));
        assert!(world.get::<TooltipSource>(cell).is_none());
    }

    #[derive(Resource)]
    struct Page(u16);

    struct PageWindow;

    impl WindowSpec for PageWindow {
        const ID: WindowId = WindowId("page");
        const LAYOUT: LayoutRef = LayoutRef::Class("CIFInventory");
        type Zustand = Page;
        fn bind(z: &Page, b: &mut Bind) {
            b.cells_from("GDR_LATTICE", z.0);
            // two cells a page; slot 14 is locked, 12 lies before both pages
            for slot in [12, z.0, z.0 + 1] {
                b.cell("GDR_LATTICE", slot).enabled(slot != 14);
            }
        }
    }

    /// A lattice whose cells count from 13 has slot 14 as its second cell and
    /// learns its first number; the next page moves both.
    #[test]
    fn a_lattice_counts_its_cells_from_its_first() {
        let mut app = app_for::<PageWindow>();
        let world = app.world_mut();
        let ui = UiRef {
            window: PageWindow::ID,
            key: CtlKey("GDR_LATTICE".into()),
            cell: None,
        };
        let lattice = world.spawn((Node::default(), UiCtl(ui))).id();
        let cells = [(); 2].map(|_| world.spawn(Node::default()).id());
        world.entity_mut(lattice).insert(UiCells(cells.to_vec()));
        world.spawn(WindowRoot(PageWindow::ID));
        world.insert_resource(Page(13));
        app.update();

        let world = app.world();
        assert_eq!(world.get::<CellsFrom>(lattice), Some(&CellsFrom(13)));
        assert!(world.get::<InteractionDisabled>(cells[0]).is_none());
        assert!(world.get::<InteractionDisabled>(cells[1]).is_some());

        app.world_mut().resource_mut::<Page>().0 = 15;
        app.update();
        let world = app.world();
        assert_eq!(world.get::<CellsFrom>(lattice), Some(&CellsFrom(15)));
        assert!(world.get::<InteractionDisabled>(cells[1]).is_none());
    }

    #[derive(Resource)]
    struct Zoom(bool);

    struct ZoomWindow;

    impl WindowSpec for ZoomWindow {
        const ID: WindowId = WindowId("zoom");
        const LAYOUT: LayoutRef = LayoutRef::Class("CPSTitle");
        type Zustand = Zoom;
        fn bind(z: &Zoom, b: &mut Bind) {
            let art = if z.0 {
                "x\\zoomout.ddj"
            } else {
                "x\\zoomin.ddj"
            };
            b.image("GDR_BTN_ZOOM", Some(art));
        }
    }

    /// A button bound to another image takes that image's state images, and
    /// shows the new image at once.
    #[test]
    fn a_button_takes_the_state_images_of_its_image() {
        let mut app = app_for::<ZoomWindow>();
        let world = app.world_mut();
        let ui = UiRef {
            window: ZoomWindow::ID,
            key: CtlKey("GDR_BTN_ZOOM".into()),
            cell: None,
        };
        let style = ImageButtonStyle::default();
        let button = world.spawn((UiCtl(ui), style, ImageNode::default())).id();
        world.spawn(WindowRoot(ZoomWindow::ID));
        world.insert_resource(Zoom(false));
        let faces = |app: &App| {
            let world = app.world();
            let style = world.get::<ImageButtonStyle>(button).unwrap();
            let shown = &world.get::<ImageNode>(button).unwrap().image;
            assert_eq!(shown, &style.normal);
            let path = |image: &Handle<Image>| image.path().unwrap().to_string();
            [path(&style.normal), path(&style.press)]
        };
        app.update();
        assert_eq!(
            faces(&app),
            ["media://x/zoomin.ddj", "media://x/zoomin_press.ddj"]
        );

        app.world_mut().resource_mut::<Zoom>().0 = true;
        app.update();
        assert_eq!(
            faces(&app),
            ["media://x/zoomout.ddj", "media://x/zoomout_press.ddj"]
        );
    }
}
