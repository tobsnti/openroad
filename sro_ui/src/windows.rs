//! The one window service (KONZEPT/06 §6.2.5): `add_window::<W>()` names a
//! window and its layout, `Windows` opens and closes it.
//!
//! Idea: a window is built from data alone. Opening asks for its layout file
//! (and for `ginterface.txt`, where the register block of its class gives it
//! its place, its size, its frame and its title), and once both are loaded one
//! system builds it with [`spawn_window`], tags its controls for `UiCommand`
//! and marks the root [`WindowRoot`]. The order of the windows, their
//! remembered places and Esc stay with the client's services, which hang on to
//! that root; sro_ui does not know them.

use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use sro_layout::register::{read_class_layouts, CLASS_LAYOUTS};
use sro_layout::resinfo::InterfaceText;
use sro_layout::tree::{Art, CtlKey, IRect, LayoutDoc, LayoutNode, LayoutWindow};

use crate::bind::{LayoutRef, WindowPlace, WindowSpec};
use crate::build::spawn_window;
use crate::command::{tag_controls, UiCommandPlugin, UiCtl, UiRef, WindowId};
use crate::layout::HudLayouts;
use crate::loader::InterfaceTextAsset;
use crate::strings::UiStrings;

/// The register of the original's windows.
const REGISTER_FILE: &str = "ginterface.txt";

/// The original's design space: 2,211 of the 2,312 `.2dt` records lie in it
/// (KONZEPT/06 §6.2.4, A5b §2.2). A window with no place of its own stands in
/// its middle.
const DESIGN_SPACE: (i32, i32) = (1024, 768);

/// The two controls a register block adds to its window: the frame, and the
/// title over it.
const REGISTER_FRAME: &str = "REGISTER_FRAME";
const REGISTER_TITLE: &str = "REGISTER_TITLE";

/// Where a register frame's title lies, in design pixels: its distance from
/// either side (the width of the corner pieces), its top and its height, as
/// `game_window.rs` has measured them on the art of `mframe_wnd_`
/// (`CHROME_SIDE`, `TITLE_Y`, `TITLE_H`). They are not derived from the sizes of
/// the pieces, because the title bar lies inside the 68 px top strip and the
/// middle of that strip would miss it. `[U]` for the other frame families of
/// the register.
const TITLE_BAND: (i32, i32, i32) = (40, 6, 22);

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

/// What the service knows of a window: where its layout is, whose places it
/// takes and which register block frames it.
#[derive(Clone, Copy)]
struct Spec {
    layout: LayoutRef,
    places: Option<&'static str>,
    register: Option<&'static str>,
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
        self.init_resource::<WindowRegister>();
        let mut register = self.world_mut().resource_mut::<WindowRegister>();
        register.0.insert(
            W::ID,
            Spec {
                layout: W::LAYOUT,
                places: W::PLACES,
                register: W::REGISTER,
            },
        );
        if W::PLACE == WindowPlace::ScreenCenter {
            self.add_observer(center_on_screen::<W>);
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
        app.add_plugins(UiCommandPlugin)
            .init_resource::<WindowRegister>()
            .init_resource::<WindowStack>()
            .init_resource::<WindowLook>()
            .add_systems(Update, (close_windows, build_windows::<S>).chain());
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

/// The register block that gives a window its frame, its size and its title:
/// the one `name`d, else the only one of `class`. `Err(n)` when the class has
/// `n` blocks and none is named.
fn register_block<'a>(
    register: &'a LayoutDoc,
    class: Option<&str>,
    name: Option<&str>,
) -> Result<Option<&'a LayoutNode>, usize> {
    let mut blocks = register.windows.iter().flat_map(|window| &window.root);
    if let Some(name) = name {
        return Ok(blocks.find(|block| block.name == name));
    }
    let of_class: Vec<_> = blocks
        .filter(|block| Some(block.class.as_str()) == class)
        .collect();
    match of_class[..] {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        _ => Err(of_class.len()),
    }
}

/// What a register block adds in front of its window's own controls: its frame
/// over the whole window, and its title. A block whose art is no frame (an
/// image, or none) adds nothing; its window's layout draws what it draws.
fn register_nodes(block: &LayoutNode, window: IRect) -> Vec<LayoutNode> {
    if !matches!(block.art, Art::Frame { .. }) {
        return Vec::new();
    }
    let control = |name: &str, class: &str, rect: IRect| LayoutNode {
        key: CtlKey(name.into()),
        name: name.into(),
        id: 0,
        class: class.into(),
        rect,
        client_rect: IRect::default(),
        art: Art::None,
        uv: None,
        text_key: None,
        font_index: block.font_index,
        font_color: block.font_color,
        halign: block.halign,
        valign: block.valign,
        style: 0,
        command_id: None,
        extra: Vec::new(),
        children: Vec::new(),
    };
    let whole = IRect {
        x: 0,
        y: 0,
        ..window
    };
    let frame = LayoutNode {
        art: block.art.clone(),
        ..control(REGISTER_FRAME, "CIFFrame", whole)
    };
    let mut nodes = vec![frame];
    if let Some(title) = &block.text_key {
        let (inset, y, h) = TITLE_BAND;
        let band = IRect {
            x: inset,
            y,
            w: window.w - 2 * inset,
            h,
        };
        nodes.push(LayoutNode {
            text_key: Some(title.clone()),
            ..control(REGISTER_TITLE, "CIFStatic", band)
        });
    }
    nodes
}

/// A window the service is to build, as far as its layout and its frame go.
#[derive(Clone, Copy)]
struct Wanted<'a> {
    id: WindowId,
    file: &'a str,
    section: &'a str,
    class: Option<&'static str>,
    register: Option<&'static str>,
}

/// The window of `doc` that `wanted` names (placed by `places` where the window
/// has a file of our own), sized and framed by its register block, and the
/// name of that block for the root to carry. The caller loads the files.
fn compose(
    wanted: &Wanted,
    doc: LayoutDoc,
    places: Option<&InterfaceText>,
    register: Option<&LayoutDoc>,
) -> Option<(LayoutWindow, Option<String>)> {
    let Wanted {
        id,
        file,
        section,
        class,
        register: named,
    } = *wanted;
    let found = match places {
        None => doc.windows.into_iter().find(|w| w.section == section),
        Some(ours) => ours
            .0
            .iter()
            .find(|s| s.name == section)
            .and_then(|ours| sro_layout::places::place_window(&doc, section, ours))
            .map(|(window, missing)| {
                if !missing.is_empty() {
                    warn!("window {:?}: {file} has no {missing:?}", id.0);
                }
                window
            }),
    };
    let Some(mut window) = found else {
        warn!("window {:?}: {file} has no section {section}", id.0);
        return None;
    };
    let mut block = None;
    if let Some(register) = register {
        match register_block(register, class, named) {
            Ok(found) => block = found,
            Err(count) => warn!(
                "window {:?}: {REGISTER_FILE} has {count} blocks of its class, and the window names none",
                id.0
            ),
        }
        if let (None, Some(name)) = (block, named) {
            warn!("window {:?}: {REGISTER_FILE} has no block {name}", id.0);
        }
    }
    window.rect = place(block.map(|block| block.rect), window.rect);
    let mut root = block
        .map(|block| register_nodes(block, window.rect))
        .unwrap_or_default();
    root.append(&mut window.root);
    window.root = root;
    Some((window, block.map(|block| block.name.clone())))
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
        let register_doc = match framed {
            false => None,
            true => match layouts.get(REGISTER_FILE, &texts) {
                Some(ginterface) => Some(LayoutDoc::from_resinfo(REGISTER_FILE, ginterface)),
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
        };
        let doc = LayoutDoc::from_resinfo(&file, text);
        let Some((window, block)) = compose(&wanted, doc, places, register_doc.as_ref()) else {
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

    const FRAME: &str = "interface\\\\frame\\\\mframe_wnd_";

    /// One block of a resinfo file; `title` is a text key, or none.
    fn block(name: &str, class: &str, rect: &str, ddj: &str, title: &str) -> String {
        let title = match title {
            "" => String::new(),
            key => format!("Text=STRING,\"{key}\"\n"),
        };
        format!("{name}:{class}\n{{\nRect=RECT,\"{rect}\"\nDDJ=STRING,\"{ddj}\"\n{title}}}\n")
    }

    /// A resinfo file of one section.
    fn texts(blocks: &[String]) -> InterfaceText {
        let text = format!(
            "Section = Create,\"0,0,0,0\",\"0\"\n{{\n{}}}",
            blocks.concat()
        );
        InterfaceText::from(text.lines().map(str::to_string).collect::<Vec<_>>())
    }

    /// The register of two classes that have several blocks and of one that has
    /// one, and of two whose art is no frame.
    fn register_doc() -> LayoutDoc {
        let underbar = "interface\\\\underbar\\\\ub_window_01.ddj";
        let blocks = [
            block(
                "GDR_STORAGEROOM",
                "CIFStorageRoom",
                "0,0,254,317",
                FRAME,
                "UIIT_STT_STORAGEROOM",
            ),
            block(
                "GDR_GUILDSTORAGEROOM",
                "CIFStorageRoom",
                "0,0,260,320",
                FRAME,
                "UIIT_STT_GUILD_WAREHOUSE",
            ),
            block(
                "GDR_EXCHANGE",
                "CIFExchange",
                "200,200,254,361",
                FRAME,
                "UIIT_STT_EXCHANGE",
            ),
            block(
                "GDR_UNDERBAR",
                "CIFUnderBar",
                "112,684,800,52",
                underbar,
                "",
            ),
            block(
                "GDR_SYSTEM_MESSAGE",
                "CIFSystemMessage",
                "0,0,300,60",
                "",
                "",
            ),
        ];
        LayoutDoc::from_resinfo("ginterface.txt", &texts(&blocks))
    }

    /// The window's own file: one label, 12 px in and 40 px down.
    fn layout_doc() -> LayoutDoc {
        let label = block("GDR_STORAGE_LABEL", "CIFStatic", "12,40,50,12", "", "");
        LayoutDoc::from_resinfo("ifstorageroom.txt", &texts(&[label]))
    }

    fn wanted(class: Option<&'static str>, register: Option<&'static str>) -> Wanted<'static> {
        Wanted {
            id: WindowId("storage"),
            file: "ifstorageroom.txt",
            section: "Create",
            class,
            register,
        }
    }

    /// The block a window is framed by: the one it names, else its class's only
    /// one; a class with several and no name has none.
    #[test]
    fn a_window_finds_its_register_block() {
        let register = register_doc();
        let found = |class: Option<&str>, name: Option<&str>| {
            register_block(&register, class, name).map(|block| block.map(|b| b.name.as_str()))
        };
        let storage = Some("CIFStorageRoom");
        assert_eq!(
            found(storage, Some("GDR_GUILDSTORAGEROOM")),
            Ok(Some("GDR_GUILDSTORAGEROOM"))
        );
        assert_eq!(found(Some("CIFExchange"), None), Ok(Some("GDR_EXCHANGE")));
        assert_eq!(found(None, Some("GDR_EXCHANGE")), Ok(Some("GDR_EXCHANGE")));
        assert_eq!(found(storage, None), Err(2));
        assert_eq!(found(storage, Some("GDR_NO_SUCH")), Ok(None));
        assert_eq!(found(Some("CNoSuchWindow"), None), Ok(None));
        assert_eq!(found(None, None), Ok(None));
    }

    /// The block gives the window its size, a frame over all of it and its title
    /// in front of the window's own controls, and its name to the root.
    #[test]
    fn a_register_block_sizes_and_frames_its_window() {
        let register = register_doc();
        let guild = wanted(Some("CIFStorageRoom"), Some("GDR_GUILDSTORAGEROOM"));
        let (window, name) = compose(&guild, layout_doc(), None, Some(&register)).unwrap();
        assert_eq!(name.as_deref(), Some("GDR_GUILDSTORAGEROOM"));
        assert_eq!(window.rect, rect(382, 224, 260, 320));
        let parts: Vec<_> = window
            .root
            .iter()
            .map(|c| (c.name.as_str(), c.rect))
            .collect();
        assert_eq!(
            parts,
            [
                (REGISTER_FRAME, rect(0, 0, 260, 320)),
                (REGISTER_TITLE, rect(40, 6, 180, 22)),
                ("GDR_STORAGE_LABEL", rect(12, 40, 50, 12)),
            ]
        );
        assert!(matches!(window.root[0].art, Art::Frame { .. }));
        let title = window.root[1].text_key.as_deref();
        assert_eq!(title, Some("UIIT_STT_GUILD_WAREHOUSE"));

        let exchange = wanted(Some("CIFExchange"), None);
        let (window, _) = compose(&exchange, layout_doc(), None, Some(&register)).unwrap();
        assert_eq!(window.rect, rect(200, 200, 254, 361));
    }

    /// A block whose art is no frame sizes its window and adds nothing; a class
    /// with several blocks and no name, and a window with no register, take none.
    #[test]
    fn a_window_takes_only_what_its_register_block_has() {
        let register = register_doc();
        let controls = |window: &LayoutWindow| window.root.len();
        let underbar = wanted(Some("CIFUnderBar"), None);
        let (window, name) = compose(&underbar, layout_doc(), None, Some(&register)).unwrap();
        assert_eq!(name.as_deref(), Some("GDR_UNDERBAR"));
        assert_eq!(
            (window.rect, controls(&window)),
            (rect(112, 684, 800, 52), 1)
        );

        let message = wanted(Some("CIFSystemMessage"), None);
        let (window, _) = compose(&message, layout_doc(), None, Some(&register)).unwrap();
        assert_eq!((window.rect.w, controls(&window)), (300, 1));

        let unnamed = wanted(Some("CIFStorageRoom"), None);
        let (window, name) = compose(&unnamed, layout_doc(), None, Some(&register)).unwrap();
        assert_eq!((name, controls(&window)), (None, 1));

        let (window, name) = compose(&wanted(None, None), layout_doc(), None, None).unwrap();
        assert_eq!((name, controls(&window)), (None, 1));

        let nothing = Wanted {
            section: "NoSuchSection",
            ..wanted(None, None)
        };
        assert!(compose(&nothing, layout_doc(), None, None).is_none());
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

    /// The guild's warehouse: the class of the warehouse, whose register has two
    /// blocks, so the window names its own.
    struct GuildStorage;

    impl WindowSpec for GuildStorage {
        const ID: WindowId = WindowId("guild_storage");
        const LAYOUT: LayoutRef = LayoutRef::Class("CIFStorageRoom");
        const REGISTER: Option<&'static str> = Some("GDR_GUILDSTORAGEROOM");
        type Zustand = TradeState;
        fn bind(_: &TradeState, _: &mut crate::bind::Bind) {}
    }

    /// Stands in for the load of `file`.
    fn plant(app: &mut App, file: &str, text: InterfaceText) {
        let server = app.world().resource::<AssetServer>();
        let handle = server
            .get_handle::<InterfaceTextAsset>(format!("media://resinfo/{file}"))
            .expect("the window asks for its file");
        let mut assets = app.world_mut().resource_mut::<Assets<InterfaceTextAsset>>();
        assets
            .insert(&handle, text.into())
            .expect("the handle is alive");
    }

    fn named(app: &mut App, name: &str) -> Entity {
        let mut query = app.world_mut().query::<(Entity, &Name)>();
        let found = query.iter(app.world()).find(|(_, n)| n.as_str() == name);
        found.map(|(entity, _)| entity).expect(name)
    }

    /// A window of a class with two register blocks is built from the one it
    /// names: sized by it, framed and titled, addressed by its name, and the
    /// pointer over its frame is the window's.
    #[test]
    fn a_window_is_built_with_the_frame_of_its_register_block() {
        let mut app = crate::build::test::ui_app();
        app.init_asset::<InterfaceTextAsset>()
            .init_resource::<NoStrings>()
            .add_plugins(WindowServicePlugin::<NoStrings>::default())
            .add_window::<Trade>()
            .add_window::<GuildStorage>();
        let register = app.world().resource::<WindowRegister>();
        assert_eq!(register.class_of(GuildStorage::ID), Some("CIFStorageRoom"));
        assert_eq!(register.class_of(Trade::ID), None);

        open(&mut app, |w| w.open(GuildStorage::ID));
        app.update();
        plant(
            &mut app,
            "ifstorageroom.txt",
            texts(&[block(
                "GDR_STORAGE_LABEL",
                "CIFStatic",
                "12,40,50,12",
                "",
                "",
            )]),
        );
        plant(
            &mut app,
            REGISTER_FILE,
            texts(&[
                block(
                    "GDR_STORAGEROOM",
                    "CIFStorageRoom",
                    "0,0,254,317",
                    FRAME,
                    "UIIT_STT_STORAGEROOM",
                ),
                block(
                    "GDR_GUILDSTORAGEROOM",
                    "CIFStorageRoom",
                    "0,0,260,320",
                    FRAME,
                    "UIIT_STT_GUILD_WAREHOUSE",
                ),
            ]),
        );
        app.update();

        let root = app.world().resource::<WindowStack>().built[&GuildStorage::ID];
        let world = app.world();
        assert_eq!(
            world.get::<WindowRoot>(root),
            Some(&WindowRoot(GuildStorage::ID))
        );
        let node = world.get::<Node>(root).unwrap();
        assert_eq!((node.width, node.height), (Val::Px(260.0), Val::Px(320.0)));
        let key = CtlKey("GDR_GUILDSTORAGEROOM".into());
        let address = UiRef {
            window: GuildStorage::ID,
            key,
            cell: None,
        };
        assert_eq!(world.get::<UiCtl>(root), Some(&UiCtl(address)));

        let frame = named(&mut app, REGISTER_FRAME);
        assert_eq!(
            app.world().get::<Pickable>(frame),
            Some(&Pickable::default())
        );
        let title = named(&mut app, REGISTER_TITLE);
        let line = app.world().get::<Children>(title).unwrap()[0];
        assert_eq!(
            app.world().get::<Text>(line).unwrap().0,
            "UIIT_STT_GUILD_WAREHOUSE"
        );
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
}
