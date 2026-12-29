//! The one window service (KONZEPT/06 §6.2.5): `add_window::<W>()` names a
//! window and its layout, `Windows` opens and closes it.
//!
//! Idea: a window is built from data alone. Opening asks for its layout file
//! (and for `ginterface.txt`, where the register gives a class its place), and
//! once both are loaded one system builds it with [`spawn_window`], tags its
//! controls for `UiCommand` and marks the root [`WindowRoot`]. Its close button
//! closes it, and so does Escape ([`crate::focus`]). The order of the windows and
//! their remembered places stay with the client's services, which hang on to
//! that root; sro_ui does not know them.

use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use sro_layout::kind::{kind_of, Kind};
use sro_layout::register::{read_class_layouts, Register, CLASS_LAYOUTS};
use sro_layout::tree::{CtlKey, IRect, LayoutDoc, LayoutNode, LayoutWindow};

use crate::bind::{LayoutRef, WindowPlace, WindowSpec};
use crate::build::spawn_window;
use crate::command::{tag_controls, WindowId};
use crate::focus::HudWindow;
use crate::layout::HudLayouts;
use crate::loader::InterfaceTextAsset;
use crate::strings::UiStrings;

/// The register of the original's windows.
const REGISTER_FILE: &str = "ginterface.txt";

/// The original's design space: 2,211 of the 2,312 `.2dt` records lie in it
/// (KONZEPT/06 §6.2.4, A5b §2.2). A window with no place of its own stands in
/// its middle.
const DESIGN_SPACE: (i32, i32) = (1024, 768);

/// The root of a window the service built.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRoot(pub WindowId);

/// The font and scale windows are built with; the client sets them.
#[derive(Resource, Debug, Clone)]
pub struct WindowLook {
    pub font: TextFont,
    pub scale: f32,
}

impl Default for WindowLook {
    fn default() -> Self {
        Self {
            font: TextFont::default(),
            scale: 1.0,
        }
    }
}

/// The windows that can be opened, by name.
#[derive(Resource, Default)]
pub struct WindowRegister(HashMap<WindowId, (LayoutRef, Option<&'static str>)>);

/// Which windows are wanted open, and the root of each one built.
#[derive(Resource, Default)]
pub struct WindowStack {
    wanted: HashSet<WindowId>,
    built: HashMap<WindowId, Entity>,
}

#[derive(SystemParam)]
pub struct Windows<'w> {
    register: Res<'w, WindowRegister>,
    stack: ResMut<'w, WindowStack>,
}

impl Windows<'_> {
    /// Opens a registered window; it is built once its layout is loaded.
    pub fn open(&mut self, id: WindowId) {
        if self.register.0.contains_key(&id) {
            self.stack.wanted.insert(id);
        } else {
            warn!("window {:?} is not registered", id.0);
        }
    }

    pub fn close(&mut self, id: WindowId) {
        self.stack.wanted.remove(&id);
    }

    pub fn toggle(&mut self, id: WindowId) {
        if self.is_open(id) {
            self.close(id);
        } else {
            self.open(id);
        }
    }

    /// Whether the window is wanted open (built or still loading).
    pub fn is_open(&self, id: WindowId) -> bool {
        self.stack.wanted.contains(&id)
    }
}

pub trait UiAppExt {
    /// Registers window `W` with the window service, and the system that
    /// writes its `bind` onto it.
    fn add_window<W: WindowSpec>(&mut self) -> &mut Self;
}

impl UiAppExt for App {
    fn add_window<W: WindowSpec>(&mut self) -> &mut Self {
        // a feature's plugin may be built before the window service's
        self.init_resource::<WindowRegister>();
        let mut register = self.world_mut().resource_mut::<WindowRegister>();
        register.0.insert(W::ID, (W::LAYOUT, W::PLACES));
        match W::PLACE {
            WindowPlace::Design => {}
            WindowPlace::ScreenCenter => {
                self.add_observer(center_on_screen::<W>);
            }
            WindowPlace::Contain => {
                self.add_observer(contain_on_screen::<W>);
                self.add_systems(Update, scale_contained::<W>);
            }
        }
        self.add_systems(Update, crate::apply::apply_bind::<W>)
    }
}

/// The resource a window's text keys are looked up in (the client's tables).
pub trait UiStringsSource: Resource {
    fn ui_strings(&self) -> &dyn UiStrings;
}

/// The window service; `S` holds the client's text table.
pub struct WindowServicePlugin<S>(PhantomData<S>);

impl<S> Default for WindowServicePlugin<S> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<S: UiStringsSource> Plugin for WindowServicePlugin<S> {
    fn build(&self, app: &mut App) {
        app.init_resource::<WindowRegister>()
            .init_resource::<WindowStack>()
            .init_resource::<WindowLook>()
            .add_observer(close_by_its_button)
            .add_systems(Update, (close_windows, build_windows::<S>).chain());
    }
}

/// A window's close button (`CIFCloseButton`), for the window it closes.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClosesWindow(pub WindowId);

/// The first close button of a window, by its key.
fn close_button(nodes: &[LayoutNode]) -> Option<&CtlKey> {
    nodes.iter().find_map(|node| match kind_of(&node.class) {
        Some(Kind::Close) => Some(&node.key),
        _ => close_button(&node.children),
    })
}

fn close_by_its_button(
    activate: On<Activate>,
    buttons: Query<&ClosesWindow>,
    mut stack: ResMut<WindowStack>,
) {
    if let Ok(ClosesWindow(id)) = buttons.get(activate.entity) {
        stack.wanted.remove(id);
    }
}

/// Where a window stands: the register's place when it has one (61 of its 90
/// blocks say `0,0`, "placed by the window service"), else its own section's,
/// else the middle of the design space. The size is the section's.
pub fn place(register: Option<IRect>, section: IRect) -> IRect {
    let set = |r: &IRect| (r.x, r.y) != (0, 0);
    let (x, y) = match (register.filter(set), set(&section)) {
        (Some(r), _) => (r.x, r.y),
        (None, true) => (section.x, section.y),
        (None, false) => (
            (DESIGN_SPACE.0 - section.w) / 2,
            (DESIGN_SPACE.1 - section.h) / 2,
        ),
    };
    IRect { x, y, ..section }
}

/// The file and section of a layout, and the class whose register place counts.
fn resolve(layout: LayoutRef) -> Option<(String, String, Option<&'static str>)> {
    match layout {
        LayoutRef::File { file, section } => Some((file.into(), section.into(), None)),
        LayoutRef::Class(class) => {
            let rows = read_class_layouts(CLASS_LAYOUTS).ok()?;
            let row = rows.into_iter().find(|row| row.class == class)?;
            Some((row.file?, row.section?, Some(class)))
        }
        LayoutRef::ClassSection { class, section } => {
            let rows = read_class_layouts(CLASS_LAYOUTS).ok()?;
            let row = rows.into_iter().find(|row| row.class == class)?;
            Some((row.file?, section.into(), Some(class)))
        }
    }
}

/// A window counted from the middle of the screen ([`WindowPlace`]): its
/// built root keeps its size, and its place becomes the distance from there.
fn center_on_screen<W: WindowSpec>(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    mut nodes: Query<&mut Node>,
) {
    let (Ok(WindowRoot(id)), Ok(mut node)) = (roots.get(add.entity), nodes.get_mut(add.entity))
    else {
        return;
    };
    if *id != W::ID {
        return;
    }
    let (Val::Px(x), Val::Px(y), Val::Px(w), Val::Px(h)) =
        (node.left, node.top, node.width, node.height)
    else {
        return;
    };
    node.left = Val::Percent(50.0);
    node.top = Val::Percent(50.0);
    node.margin.left = Val::Px(x - w / 2.0);
    node.margin.top = Val::Px(y - h / 2.0);
}

/// A contained window stands in the middle of the screen at its built size;
/// [`scale_contained`] scales it from there.
fn contain_on_screen<W: WindowSpec>(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    mut nodes: Query<&mut Node>,
    mut commands: Commands,
) {
    let (Ok(WindowRoot(id)), Ok(mut node)) = (roots.get(add.entity), nodes.get_mut(add.entity))
    else {
        return;
    };
    if *id != W::ID {
        return;
    }
    let (Val::Px(w), Val::Px(h)) = (node.width, node.height) else {
        return;
    };
    node.left = Val::Percent(50.0);
    node.top = Val::Percent(50.0);
    node.margin.left = Val::Px(-w / 2.0);
    node.margin.top = Val::Px(-h / 2.0);
    commands.entity(add.entity).insert(UiTransform::IDENTITY);
}

/// How much a box of `size` grows to fit `target`: the smaller of the two
/// ratios, so all of it shows and the other axis keeps bars.
fn contain_scale(target: Vec2, size: Vec2) -> f32 {
    (target / size).min_element()
}

/// `target` is the UI target's logical size over `UiScale`, the space the
/// window's `Val::Px` live in.
fn scale_contained<W: WindowSpec>(
    mut roots: Query<(
        &WindowRoot,
        &Node,
        &bevy::ui::ComputedUiRenderTargetInfo,
        &mut UiTransform,
    )>,
) {
    for (WindowRoot(id), node, target, mut transform) in &mut roots {
        let (true, Val::Px(w), Val::Px(h)) = (*id == W::ID, node.width, node.height) else {
            continue;
        };
        let scale = Vec2::splat(contain_scale(target.logical_size(), Vec2::new(w, h)));
        if transform.scale != scale {
            transform.scale = scale;
        }
    }
}

fn close_windows(mut stack: ResMut<WindowStack>, mut commands: Commands) {
    let WindowStack { wanted, built } = &mut *stack;
    built.retain(|id, root| {
        let keep = wanted.contains(id);
        if !keep {
            commands.entity(*root).despawn();
        }
        keep
    });
}

#[allow(clippy::too_many_arguments)]
fn build_windows<S: UiStringsSource>(
    mut stack: ResMut<WindowStack>,
    register: Res<WindowRegister>,
    mut layouts: ResMut<HudLayouts>,
    texts: Res<Assets<InterfaceTextAsset>>,
    asset_server: Res<AssetServer>,
    strings: Res<S>,
    look: Res<WindowLook>,
    mut commands: Commands,
) {
    let waiting: Vec<WindowId> = (stack.wanted.iter())
        .filter(|id| !stack.built.contains_key(*id))
        .copied()
        .collect();
    for id in waiting {
        let (layout, places) = register.0[&id];
        let Some((file, section, class)) = resolve(layout) else {
            warn!("window {:?}: its layout is not in class_layouts.tsv", id.0);
            stack.wanted.remove(&id);
            continue;
        };
        layouts.request(&asset_server, &file);
        if class.is_some() {
            layouts.request(&asset_server, REGISTER_FILE);
        }
        let failed = |f: &str| layouts.failed(f, &asset_server);
        if failed(&file) || (class.is_some() && failed(REGISTER_FILE)) {
            warn!("window {:?}: {file} or {REGISTER_FILE} did not load", id.0);
            stack.wanted.remove(&id);
            continue;
        }
        let Some(text) = layouts.get(&file, &texts) else {
            continue;
        };
        let register_place = match class {
            None => None,
            Some(class) => {
                let Some(ginterface) = layouts.get(REGISTER_FILE, &texts) else {
                    continue;
                };
                let doc = LayoutDoc::from_resinfo(REGISTER_FILE, ginterface);
                let entries = Register::from_doc(&doc).entries;
                entries
                    .into_iter()
                    .find(|e| e.class == class)
                    .map(|e| e.rect)
            }
        };
        let mut doc = LayoutDoc::from_resinfo(&file, text);
        doc.fill_parts();
        let found = match places {
            None => doc.windows.into_iter().find(|w| w.section == section),
            Some(places) => {
                layouts.request(&asset_server, places);
                if layouts.failed(places, &asset_server) {
                    warn!("window {:?}: {places} did not load", id.0);
                    stack.wanted.remove(&id);
                    continue;
                }
                let Some(ours) = layouts.get(places, &texts) else {
                    continue;
                };
                let ours = ours.0.iter().find(|s| s.name == section);
                ours.map(|ours| sro_layout::places::place_window(&doc, &section, ours))
                    .map(|(window, missing)| {
                        if !missing.is_empty() {
                            warn!("window {:?}: {file} has no {missing:?}", id.0);
                        }
                        window
                    })
            }
        };
        let Some(window) = found else {
            warn!("window {:?}: {file} has no section {section}", id.0);
            stack.wanted.remove(&id);
            continue;
        };
        let window = LayoutWindow {
            rect: place(register_place, window.rect),
            ..window
        };
        let (root, controls) = spawn_window(
            &mut commands,
            &asset_server,
            strings.ui_strings(),
            &look.font,
            &window,
            look.scale,
        );
        tag_controls(&mut commands, id, &controls);
        commands.entity(root).insert(WindowRoot(id));
        // Its (X) closes it, and Escape presses that (X) while it is the
        // foremost window (`focus::HudWindow`).
        if let Some(close) = close_button(&window.root).and_then(|k| controls.by_key.get(k)) {
            commands.entity(*close).insert(ClosesWindow(id));
            commands.entity(root).insert(HudWindow {
                close_button: *close,
            });
        }
        stack.built.insert(id, root);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> IRect {
        IRect { x, y, w, h }
    }

    /// The register's place first, then the section's, then the middle; the
    /// size is always the section's.
    #[test]
    fn a_window_stands_where_the_data_puts_it() {
        let section = rect(0, 0, 254, 361);
        assert_eq!(
            place(Some(rect(200, 150, 363, 363)), section),
            rect(200, 150, 254, 361)
        );
        let own = rect(40, 30, 254, 361);
        assert_eq!(place(Some(rect(0, 0, 363, 363)), own), own);
        assert_eq!(place(None, own), own);
        assert_eq!(place(None, section), rect(385, 203, 254, 361));
    }

    /// Every control of the original's loading screen (pscharacterselect.txt
    /// section `Select`: the art, GDR_LOADINGFRAME, GDR_LOADING_STA) stays on
    /// screen, also with a `UiScale` of 1.5.
    #[test]
    fn a_contained_window_shows_all_of_it() {
        let size = Vec2::new(1600.0, 1200.0);
        let controls = [
            Rect::new(0.0, 0.0, 1600.0, 1200.0),
            Rect::new(241.0, 973.0, 241.0 + 1121.0, 973.0 + 64.0),
            Rect::new(268.0, 1025.0, 268.0 + 252.0, 1025.0 + 35.0),
        ];
        for screen in [(1920.0, 1080.0), (2560.0, 1080.0), (1024.0, 768.0)] {
            for ui_scale in [1.0, 1.5] {
                let target = Vec2::from(screen) / ui_scale;
                let k = contain_scale(target, size);
                for control in controls {
                    let on_screen = |p: Vec2| target / 2.0 + (p - size / 2.0) * k;
                    let (min, max) = (on_screen(control.min), on_screen(control.max));
                    let inside =
                        |p: Vec2| p.cmpge(Vec2::splat(-0.01)).all() && p.cmple(target + 0.01).all();
                    assert!(
                        inside(min) && inside(max),
                        "{screen:?} x{ui_scale}: {control:?}"
                    );
                }
            }
        }
    }

    /// A class layout resolves through class_layouts.tsv.
    #[test]
    fn a_class_finds_its_file_and_section() {
        assert_eq!(
            resolve(LayoutRef::Class("CCountBox")),
            Some((
                String::from("ifbattery.txt"),
                String::from("Create"),
                Some("CCountBox")
            ))
        );
        assert_eq!(resolve(LayoutRef::Class("CNoSuchWindow")), None);
        assert_eq!(
            resolve(LayoutRef::ClassSection {
                class: "CPSTitle",
                section: "Login"
            }),
            Some((
                String::from("pstitle.txt"),
                String::from("Login"),
                Some("CPSTitle")
            ))
        );
    }

    #[derive(Resource, Default)]
    struct NoStrings;

    impl UiStrings for NoStrings {
        fn get(&self, _: &str) -> Option<&str> {
            None
        }
    }

    impl UiStringsSource for NoStrings {
        fn ui_strings(&self) -> &dyn UiStrings {
            self
        }
    }

    struct Trade;

    #[derive(Resource)]
    struct TradeState;

    impl WindowSpec for Trade {
        const ID: WindowId = WindowId("exchange");
        const LAYOUT: LayoutRef = LayoutRef::File {
            file: "ifexchange.txt",
            section: "Create",
        };
        type Zustand = TradeState;
        fn bind(_: &TradeState, _: &mut crate::bind::Bind) {}
    }

    fn open(app: &mut App, f: impl Fn(&mut Windows) + Send + Sync + 'static) {
        app.world_mut()
            .run_system_once(move |mut windows: Windows| f(&mut windows))
            .unwrap();
    }

    /// Open, toggle and close a registered window; an unknown one is not opened.
    #[test]
    fn a_registered_window_opens_and_closes() {
        let mut app = App::new();
        app.add_plugins(WindowServicePlugin::<NoStrings>::default())
            .add_window::<Trade>();
        let is_open = |app: &mut App, id| {
            app.world_mut()
                .run_system_once(move |windows: Windows| windows.is_open(id))
                .unwrap()
        };
        open(&mut app, |w| w.open(Trade::ID));
        assert!(is_open(&mut app, Trade::ID));
        open(&mut app, |w| w.toggle(Trade::ID));
        assert!(!is_open(&mut app, Trade::ID));
        open(&mut app, |w| w.toggle(Trade::ID));
        open(&mut app, |w| w.close(Trade::ID));
        assert!(!is_open(&mut app, Trade::ID));
        open(&mut app, |w| w.open(WindowId("party")));
        assert!(!is_open(&mut app, WindowId("party")));
    }

    /// A built window goes when it is closed.
    #[test]
    fn closing_despawns_the_root() {
        let mut app = App::new();
        app.init_resource::<WindowStack>()
            .add_systems(Update, close_windows);
        let root = app.world_mut().spawn(WindowRoot(Trade::ID)).id();
        let mut stack = app.world_mut().resource_mut::<WindowStack>();
        stack.built.insert(Trade::ID, root);
        drop(stack);
        app.update();
        assert!(app.world().get_entity(root).is_err());
        assert!(app.world().resource::<WindowStack>().built.is_empty());
    }

    /// The window's close button is found in the tree, also under a frame.
    #[test]
    fn the_close_button_is_found() {
        let text = "Interface Text\nSection = Create,\"0,0,100,100\",\"0\"\n{\n\
            GDR_X_TITLE:CIFStatic\n{\nRect=RECT,\"1,2,3,4\"\nDDJ=STRING,\"\"\n}\n\
            GDR_X_CLOSE:CIFCloseButton\n{\nRect=RECT,\"80,2,16,16\"\nDDJ=STRING,\"\"\n}\n}\n";
        let doc = sro_layout::tree::read_resinfo(
            "ifx.txt",
            text.as_bytes(),
            &sro_layout::preprocess::Defines::default(),
        )
        .unwrap();
        let root = &doc.windows[0].root;
        assert_eq!(close_button(root), Some(&CtlKey("GDR_X_CLOSE".into())));
        // The file lists the topmost control first, the tree last.
        let title = &root[1..];
        let mut framed = title[0].clone();
        framed.children = root.to_vec();
        assert_eq!(close_button(&[framed]), Some(&CtlKey("GDR_X_CLOSE".into())));
        assert_eq!(close_button(title), None);
    }

    /// Pressing a window's close button closes that window (as Escape does).
    #[test]
    fn its_close_button_closes_the_window() {
        let mut app = App::new();
        app.add_plugins(WindowServicePlugin::<NoStrings>::default())
            .add_window::<Trade>();
        open(&mut app, |w| w.open(Trade::ID));
        let button = app.world_mut().spawn(ClosesWindow(Trade::ID)).id();
        app.world_mut().trigger(Activate { entity: button });
        let shut = app
            .world_mut()
            .run_system_once(|windows: Windows| !windows.is_open(Trade::ID))
            .unwrap();
        assert!(shut);
    }
}
