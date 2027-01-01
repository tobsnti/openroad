//! The one window service (KONZEPT/06 §6.2.5): `add_window::<W>()` names a
//! window and its layout, `Windows` opens and closes it.
//!
//! Idea: a window is built from data alone. Opening asks for its layout file
//! (and for `ginterface.txt`, where the register block of its class gives it
//! its place, its size, its frame and its title), and once both are loaded one
//! system builds it with [`spawn_window`], tags its controls for `UiCommand`
//! and marks the root [`WindowRoot`]. Its close button closes it, and so does
//! Escape ([`crate::focus`]). The order of the windows and their remembered
//! places stay with the client's services, which hang on to that root; sro_ui
//! does not know them.

mod compose;
mod fade;

use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use sro_layout::kind::{kind_of, Kind};
use sro_layout::register::{read_class_layouts, Register, CLASS_LAYOUTS};
use sro_layout::tree::{CtlKey, IRect, LayoutDoc, LayoutNode};

use self::compose::{compose, Wanted};
pub use self::fade::{popup_closes, popup_opens, WindowClosing, WindowFades};
use self::fade::{Fading, OwnFade};
use crate::bind::{LayoutRef, WindowPlace, WindowSpec};
use crate::build::spawn_window;
use crate::command::{tag_controls, UiCommandPlugin, UiCtl, UiRef, WindowId};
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

/// On the root of a window whose class stands on the screen (layer `standing`
/// in `class_layouts.tsv`): it shows what is going on, such as the selection,
/// and the player does not open it, so it comes and goes at once, also with
/// [`WindowFades`] on.
#[derive(Component)]
struct Standing;

/// Whether the class's row puts it on the layer `standing`.
fn stands(class: Option<&str>) -> bool {
    let Some(class) = class else {
        return false;
    };
    let rows = read_class_layouts(CLASS_LAYOUTS).unwrap_or_default();
    rows.into_iter()
        .any(|row| row.class == class && row.layer.as_deref() == Some("standing"))
}

/// What the service knows of a window: where its layout is, whose places it
/// takes and which register block frames it.
#[derive(Clone, Copy)]
struct Spec {
    layout: LayoutRef,
    places: Option<&'static str>,
    register: Option<&'static str>,
    counted_from: WindowPlace,
    fade_secs: Option<f32>,
}

/// The windows that can be opened, by name.
#[derive(Resource, Default)]
pub struct WindowRegister(HashMap<WindowId, Spec>);

impl WindowRegister {
    /// The class of the window's layout, if it has one: its row in
    /// `class_layouts.tsv` and its block in the register.
    pub fn class_of(&self, id: WindowId) -> Option<&'static str> {
        match self.0.get(&id)?.layout {
            LayoutRef::Class(class) | LayoutRef::ClassSection { class, .. } => Some(class),
            LayoutRef::File { .. } => None,
        }
    }
}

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
        self.init_resource::<WindowRegister>()
            .init_resource::<WindowLook>();
        let mut register = self.world_mut().resource_mut::<WindowRegister>();
        register.0.insert(
            W::ID,
            Spec {
                layout: W::LAYOUT,
                places: W::PLACES,
                register: W::REGISTER,
                counted_from: W::PLACE,
                fade_secs: W::FADE_SECS,
            },
        );
        match W::PLACE {
            WindowPlace::Design => {}
            WindowPlace::ScreenCenter | WindowPlace::ScreenPoint(..) => {
                self.add_observer(stand_on_screen::<W>);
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

/// Here, in `Update`, the windows no longer wanted go. What writes to a part of a window by a
/// command runs after it, or it writes to one that has just gone.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CloseWindows;

/// The window service; `S` holds the client's text table.
pub struct WindowServicePlugin<S>(PhantomData<S>);

impl<S> Default for WindowServicePlugin<S> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<S: UiStringsSource> Plugin for WindowServicePlugin<S> {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiCommandPlugin)
            .init_resource::<WindowRegister>()
            .init_resource::<WindowStack>()
            .init_resource::<WindowLook>()
            .init_resource::<WindowFades>()
            .add_observer(close_by_its_button)
            .add_systems(
                Update,
                (close_windows.in_set(CloseWindows), build_windows::<S>).chain(),
            )
            .add_systems(
                PostUpdate,
                fade::fade_windows
                    .run_if(any_with_component::<Fading>)
                    .before(bevy::ui::UiSystems::Prepare),
            );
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

/// Where a window stands and how large it is. The place is the register's when
/// it has one (61 of its 90 blocks say `0,0`, "placed by the window service"),
/// else the section's own, else the middle of the design space. The size is the
/// section's; a side it leaves at 0 (all 476 sections of the player's resinfo
/// do) is the register's.
pub fn place(register: Option<IRect>, section: IRect) -> IRect {
    let set = |r: &IRect| (r.x, r.y) != (0, 0);
    let block = register.unwrap_or_default();
    let side = |own: i32, register: i32| if own == 0 { register } else { own };
    let (w, h) = (side(section.w, block.w), side(section.h, block.h));
    let (x, y) = match (register.filter(set), set(&section)) {
        (Some(r), _) => (r.x, r.y),
        (None, true) => (section.x, section.y),
        (None, false) => ((DESIGN_SPACE.0 - w) / 2, (DESIGN_SPACE.1 - h) / 2),
    };
    IRect { x, y, w, h }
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

/// A window counted from a point of the screen: see [`WindowPlace::stand`].
fn stand_on_screen<W: WindowSpec>(
    add: On<Add<WindowRoot>>,
    mut roots: Query<(&WindowRoot, &mut Node)>,
) {
    if let Ok((WindowRoot(id), mut node)) = roots.get_mut(add.entity) {
        if *id == W::ID {
            W::PLACE.stand(&mut node);
        }
    }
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
    commands.entity(add.entity).insert(Contained);
}

/// On the root of a contained window: [`scale_contained`] writes its scale.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
struct Contained;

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
        Option<&Fading>,
    )>,
) {
    for (WindowRoot(id), node, target, mut transform, fading) in &mut roots {
        let (true, Val::Px(w), Val::Px(h)) = (*id == W::ID, node.width, node.height) else {
            continue;
        };
        let fade = fading.map_or(1.0, |fading| fading.scale());
        let scale = Vec2::splat(contain_scale(target.logical_size(), Vec2::new(w, h)) * fade);
        if transform.scale != scale {
            transform.scale = scale;
        }
    }
}

/// A window no longer wanted goes, at once or after it faded out
/// ([`fade`]); one wanted again while it fades out turns round.
fn close_windows(
    mut stack: ResMut<WindowStack>,
    fades: Res<WindowFades>,
    roots: Query<(Option<&WindowClosing>, Has<OwnFade>, Has<Standing>)>,
    mut commands: Commands,
) {
    let WindowStack { wanted, built } = &mut *stack;
    built.retain(|id, root| {
        let (closing, own_fade, standing) = roots.get(*root).unwrap_or_default();
        match (wanted.contains(id), closing) {
            (true, Some(closing)) => fade::reopen(&mut commands, *root, *closing),
            (true, None) | (false, Some(_)) => {}
            (false, None) if own_fade || (fades.0 && !standing) => {
                fade::close(&mut commands, *root)
            }
            (false, None) => {
                commands.entity(*root).despawn();
                return false;
            }
        }
        true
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
    fades: Res<WindowFades>,
    mut commands: Commands,
) {
    let waiting: Vec<WindowId> = (stack.wanted.iter())
        .filter(|id| !stack.built.contains_key(*id))
        .copied()
        .collect();
    for id in waiting {
        let spec = register.0[&id];
        let Some((file, section, class)) = resolve(spec.layout) else {
            warn!("window {:?}: its layout is not in class_layouts.tsv", id.0);
            stack.wanted.remove(&id);
            continue;
        };
        let framed = class.is_some() || spec.register.is_some();
        let needs = [
            Some(file.as_str()),
            framed.then_some(REGISTER_FILE),
            spec.places,
        ];
        for need in needs.into_iter().flatten() {
            layouts.request(&asset_server, need);
        }
        // a file that is there did not fail, whatever its load says
        let gone = needs.into_iter().flatten().find(|need| {
            layouts.get(need, &texts).is_none() && layouts.failed(need, &asset_server)
        });
        if let Some(gone) = gone {
            warn!("window {:?}: {gone} did not load", id.0);
            stack.wanted.remove(&id);
            continue;
        }
        let Some(text) = layouts.get(&file, &texts) else {
            continue;
        };
        let ginterface = match framed {
            false => None,
            true => match layouts.get(REGISTER_FILE, &texts) {
                Some(text) => Some(Register::from_doc(&LayoutDoc::from_resinfo(
                    REGISTER_FILE,
                    text,
                ))),
                None => continue,
            },
        };
        let places = match spec.places {
            None => None,
            Some(places) => match layouts.get(places, &texts) {
                Some(ours) => Some(ours),
                None => continue,
            },
        };
        let wanted = Wanted {
            id,
            file: &file,
            section: &section,
            class,
            register: spec.register,
            counted_from: spec.counted_from,
        };
        let mut doc = LayoutDoc::from_resinfo(&file, text);
        doc.fill_parts();
        let Some((window, block)) = compose(&wanted, doc, places, ginterface.as_ref()) else {
            stack.wanted.remove(&id);
            continue;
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
        let mut entity = commands.entity(root);
        entity.insert(WindowRoot(id));
        // what is dropped on the window itself is addressed to its block
        if let Some(block) = block {
            let ui = UiRef {
                window: id,
                key: CtlKey(block),
                cell: None,
            };
            entity.insert(UiCtl(ui));
        }
        // Its (X) closes it, and Escape presses that (X) while it is the
        // foremost window (`focus::HudWindow`).
        if let Some(close) = close_button(&window.root).and_then(|k| controls.by_key.get(k)) {
            commands.entity(*close).insert(ClosesWindow(id));
            commands.entity(root).insert(HudWindow {
                close_button: *close,
            });
        }
        let standing = stands(class);
        if standing {
            commands.entity(root).insert(Standing);
        }
        if let Some(secs) = spec.fade_secs {
            commands.entity(root).insert(OwnFade(secs));
        }
        if spec.fade_secs.is_some() || (fades.0 && !standing) {
            fade::open(&mut commands, root);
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
    /// size is the section's, and the register's where the section has none.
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
        let bare = rect(0, 0, 0, 0);
        assert_eq!(
            place(Some(rect(200, 150, 254, 317)), bare),
            rect(200, 150, 254, 317)
        );
        assert_eq!(
            place(Some(rect(0, 0, 254, 317)), bare),
            rect(385, 225, 254, 317)
        );
        assert_eq!(
            place(Some(rect(0, 0, 300, 317)), rect(0, 0, 254, 0)),
            rect(385, 225, 254, 317)
        );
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

    /// A feature's plugin may add its window before the window service is
    /// built; the service keeps it registered.
    #[test]
    fn a_window_added_before_the_service_stays_registered() {
        let mut app = App::new();
        app.add_window::<Trade>()
            .add_plugins(WindowServicePlugin::<NoStrings>::default());
        open(&mut app, |w| w.open(Trade::ID));
        let is_open = app
            .world_mut()
            .run_system_once(|windows: Windows| windows.is_open(Trade::ID))
            .unwrap();
        assert!(is_open);
    }

    /// A built window goes when it is closed, at once where windows do not fade.
    #[test]
    fn closing_despawns_the_root() {
        let mut app = App::new();
        app.init_resource::<WindowStack>()
            .insert_resource(WindowFades(false))
            .add_systems(Update, close_windows);
        let root = app.world_mut().spawn(WindowRoot(Trade::ID)).id();
        let mut stack = app.world_mut().resource_mut::<WindowStack>();
        stack.built.insert(Trade::ID, root);
        drop(stack);
        app.update();
        assert!(app.world().get_entity(root).is_err());
        assert!(app.world().resource::<WindowStack>().built.is_empty());
    }

    /// A window on the layer `standing` goes at once, also with fades on;
    /// another fades out first.
    #[test]
    fn a_standing_window_does_not_fade() {
        assert!(stands(Some("CIFTargetWindow")));
        assert!(!stands(Some("CCountBox")));
        assert!(!stands(None));
        let mut app = App::new();
        app.init_resource::<WindowStack>()
            .insert_resource(WindowFades(true))
            .add_systems(Update, close_windows);
        let standing = app
            .world_mut()
            .spawn((WindowRoot(Trade::ID), Standing))
            .id();
        let other = WindowId("other");
        let fading = app.world_mut().spawn(WindowRoot(other)).id();
        let mut stack = app.world_mut().resource_mut::<WindowStack>();
        stack.built.insert(Trade::ID, standing);
        stack.built.insert(other, fading);
        drop(stack);
        app.update();
        assert!(app.world().get_entity(standing).is_err());
        assert!(app.world().get::<WindowClosing>(fading).is_some());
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
