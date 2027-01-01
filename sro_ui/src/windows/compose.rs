//! What a window takes from its register block in `ginterface.txt`: its size,
//! a frame over all of it, a title and the (X) that closes it.
//!
//! Idea: the block is a window of the register with the art and the text of its
//! frame. It is not drawn by itself. [`compose`] writes the frame, the title and
//! the (X) as controls in front of the window's own, so the renderer builds them
//! like every other control and no layout file has to say them.

use bevy::prelude::*;
use sro_layout::register::{Register, RegisterEntry};
use sro_layout::resinfo::InterfaceText;
use sro_layout::tree::{Art, CtlKey, IRect, LayoutDoc, LayoutNode, LayoutWindow};

use super::{place, REGISTER_FILE};
use crate::bind::WindowPlace;
use crate::command::WindowId;

/// The controls a register block adds to its window: the frame, the title over
/// it, and the (X) beside the title.
const REGISTER_FRAME: &str = "REGISTER_FRAME";
const REGISTER_TITLE: &str = "REGISTER_TITLE";
const REGISTER_CLOSE: &str = "REGISTER_CLOSE";

/// Where the original's main frame puts its title and its (X), in design pixels
/// [F OpenVSRO, e404152d5]: the title's left, its top, by how much it is
/// narrower than the window, and its height; the (X)'s distance from the
/// window's right side to its left one, its top and its side.
const TITLE_BAND: (i32, i32, i32, i32) = (10, 12, 21, 12);
const CLOSE_SQUARE: (i32, i32, i32) = (26, 10, 16);
const CLOSE_ART: &str = "interface\\ifcommon\\com_windowclose.ddj";
/// The title stands in the middle of its band. The block's own `HAlign` and
/// `VAlign` are the window's and do not move it (0 and 0 in `GDR_SYSTEM`, whose
/// title the original centres).
const CENTRED: i32 = 1;

/// A window the service is to build, as far as its layout and its frame go.
#[derive(Clone, Copy)]
pub(super) struct Wanted<'a> {
    pub(super) id: WindowId,
    pub(super) file: &'a str,
    pub(super) section: &'a str,
    pub(super) class: Option<&'static str>,
    pub(super) register: Option<&'static str>,
    pub(super) counted_from: WindowPlace,
}

/// The window of `doc` that `wanted` names (placed by `places` where the window
/// has a file of our own), sized and framed by its register block, and the
/// name of that block for the root to carry. The caller loads the files.
pub(super) fn compose(
    wanted: &Wanted,
    doc: LayoutDoc,
    places: Option<&InterfaceText>,
    register: Option<&Register>,
) -> Option<(LayoutWindow, Option<String>)> {
    let Wanted {
        id,
        file,
        section,
        class,
        register: named,
        counted_from,
    } = *wanted;
    let found = match places {
        None => doc.windows.into_iter().find(|w| w.section == section),
        Some(ours) => ours
            .0
            .iter()
            .find(|s| s.name == section)
            .map(|ours| sro_layout::places::place_window(&doc, section, ours))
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
        match register.block(class, named) {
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
    let own = window.rect;
    window.rect = place(block.map(|block| block.rect), own);
    if counted_from != WindowPlace::Design {
        // `0,0` is the point itself there, not a place left open
        (window.rect.x, window.rect.y) = (own.x, own.y);
    }
    let mut root = block
        .map(|block| register_nodes(block, window.rect))
        .unwrap_or_default();
    root.append(&mut window.root);
    window.root = root;
    Some((window, block.map(|block| block.name.clone())))
}

/// What a register block adds in front of its window's own controls: its frame
/// over the whole window, its title and its (X). A block whose art is no frame
/// (an image, or none) adds nothing; its window's layout draws what it draws.
fn register_nodes(block: &RegisterEntry, window: IRect) -> Vec<LayoutNode> {
    if !matches!(block.frame, Art::Frame { .. }) {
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
        art: block.frame.clone(),
        ..control(REGISTER_FRAME, "CIFFrame", whole)
    };
    let mut nodes = vec![frame];
    if let Some(title) = &block.title_key {
        let (x, y, narrower, h) = TITLE_BAND;
        let band = IRect {
            x,
            y,
            w: window.w - narrower,
            h,
        };
        nodes.push(LayoutNode {
            text_key: Some(title.clone()),
            halign: CENTRED,
            valign: CENTRED,
            ..control(REGISTER_TITLE, "CIFStatic", band)
        });
        let (from_right, y, side) = CLOSE_SQUARE;
        let corner = IRect {
            x: window.w - from_right,
            y,
            w: side,
            h: side,
        };
        nodes.push(LayoutNode {
            art: Art::Image(CLOSE_ART.into()),
            ..control(REGISTER_CLOSE, "CIFCloseButton", corner)
        });
    }
    nodes
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::bind::{Bind, LayoutRef, WindowSpec};
    use crate::command::{UiCtl, UiRef};
    use crate::focus::HudWindow;
    use crate::loader::InterfaceTextAsset;
    use crate::strings::UiStrings;
    use crate::windows::{
        ClosesWindow, UiAppExt, UiStringsSource, WindowRegister, WindowRoot, WindowServicePlugin,
        WindowStack, Windows,
    };

    fn rect(x: i32, y: i32, w: i32, h: i32) -> IRect {
        IRect { x, y, w, h }
    }

    const FRAME: &str = "interface\\\\frame\\\\mframe_wnd_";

    /// One block of a resinfo file; `title` is a text key, or none. The title is
    /// set in font 2, colour `255,10,20,30`; the block says nothing of its place.
    fn block(name: &str, class: &str, rect: &str, ddj: &str, title: &str) -> String {
        let title = match title {
            "" => String::new(),
            key => format!("Text=STRING,\"{key}\"\n"),
        };
        format!(
            "{name}:{class}\n{{\nRect=RECT,\"{rect}\"\nDDJ=STRING,\"{ddj}\"\n\
             FontColor=COLOR,\"255,10,20,30\"\nFontIndex=INTEGER,\"2\"\nHAlign=INTEGER,\"0\"\n\
             VAlign=INTEGER,\"0\"\n{title}}}\n"
        )
    }

    /// A resinfo file of one section.
    fn texts(blocks: &[String]) -> InterfaceText {
        let text = format!(
            "Section = Create,\"0,0,0,0\",\"0\"\n{{\n{}}}",
            blocks.concat()
        );
        InterfaceText::from(text.lines().map(str::to_string).collect::<Vec<_>>())
    }

    /// The blocks the guild's warehouse and the plain one have in the register.
    /// The guild's has a size of its own, so a test sees which block a window
    /// took; the data says 254x317 for both.
    fn storage_blocks() -> [String; 2] {
        [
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
        ]
    }

    /// The register of a class that has several blocks, one that has one, and
    /// two whose art is no frame.
    fn ginterface() -> Register {
        let underbar = "interface\\\\underbar\\\\ub_window_01.ddj";
        let [storage, guild] = storage_blocks();
        let blocks = [
            storage,
            guild,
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
        Register::from_doc(&LayoutDoc::from_resinfo("ginterface.txt", &texts(&blocks)))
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
            counted_from: WindowPlace::Design,
        }
    }

    /// The block gives the window its size, a frame over all of it, its title in
    /// the middle and its (X) in front of the window's own controls, and its name
    /// to the root.
    #[test]
    fn a_register_block_sizes_and_frames_its_window() {
        let register = ginterface();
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
                (REGISTER_TITLE, rect(10, 12, 239, 12)),
                (REGISTER_CLOSE, rect(234, 10, 16, 16)),
                ("GDR_STORAGE_LABEL", rect(12, 40, 50, 12)),
            ]
        );
        assert!(matches!(window.root[0].art, Art::Frame { .. }));
        let title = &window.root[1];
        assert_eq!(title.text_key.as_deref(), Some("UIIT_STT_GUILD_WAREHOUSE"));
        let font = (
            title.font_index,
            title.font_color,
            title.halign,
            title.valign,
        );
        assert_eq!(font, (2, 0xFF0A141E, 1, 1));

        let exchange = wanted(Some("CIFExchange"), None);
        let (window, _) = compose(&exchange, layout_doc(), None, Some(&register)).unwrap();
        assert_eq!(window.rect, rect(200, 200, 254, 361));
    }

    /// A window counted from a point of the screen stands at it with `0,0`: neither the
    /// middle of the design space nor its register's place is added to that.
    #[test]
    fn nought_is_the_point_of_the_screen() {
        let register = ginterface();
        let corner = WindowPlace::ScreenPoint(1.0, 0.0);
        for (class, counted_from) in [
            ("CIFExchange", WindowPlace::ScreenCenter),
            ("CIFSystemMessage", corner),
        ] {
            let window = Wanted {
                counted_from,
                ..wanted(Some(class), None)
            };
            let (window, _) = compose(&window, layout_doc(), None, Some(&register)).unwrap();
            assert_eq!((window.rect.x, window.rect.y), (0, 0), "{class}");
        }
    }

    /// A block whose art is no frame sizes its window and adds nothing; a class
    /// with several blocks and no name, and a window with no register, take none.
    #[test]
    fn a_window_takes_only_what_its_register_block_has() {
        let register = ginterface();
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

    #[derive(Resource)]
    struct NoState;

    /// The guild's warehouse: the class of the warehouse, whose register has two
    /// blocks, so the window names its own.
    struct GuildStorage;

    impl WindowSpec for GuildStorage {
        const ID: WindowId = WindowId("guild_storage");
        const LAYOUT: LayoutRef = LayoutRef::Class("CIFStorageRoom");
        const REGISTER: Option<&'static str> = Some("GDR_GUILDSTORAGEROOM");
        type Zustand = NoState;
        fn bind(_: &NoState, _: &mut Bind) {}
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
    /// pointer over its frame is the window's. Its (X) closes it, and Escape
    /// finds that (X).
    #[test]
    fn a_window_is_built_with_the_frame_of_its_register_block() {
        let mut app = crate::build::test::ui_app();
        app.init_asset::<InterfaceTextAsset>()
            .init_resource::<NoStrings>()
            .add_plugins(WindowServicePlugin::<NoStrings>::default())
            .add_window::<GuildStorage>();
        let register = app.world().resource::<WindowRegister>();
        assert_eq!(register.class_of(GuildStorage::ID), Some("CIFStorageRoom"));

        app.world_mut()
            .run_system_once(|mut windows: Windows| windows.open(GuildStorage::ID))
            .unwrap();
        app.update();
        let label = block("GDR_STORAGE_LABEL", "CIFStatic", "12,40,50,12", "", "");
        plant(&mut app, "ifstorageroom.txt", texts(&[label]));
        plant(&mut app, REGISTER_FILE, texts(&storage_blocks()));
        app.update();

        let root = app.world().resource::<WindowStack>().built[&GuildStorage::ID];
        let world = app.world();
        assert_eq!(
            world.get::<WindowRoot>(root),
            Some(&WindowRoot(GuildStorage::ID))
        );
        let node = world.get::<Node>(root).unwrap();
        assert_eq!((node.width, node.height), (Val::Px(260.0), Val::Px(320.0)));
        let address = UiRef {
            window: GuildStorage::ID,
            key: CtlKey("GDR_GUILDSTORAGEROOM".into()),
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
        let close = named(&mut app, REGISTER_CLOSE);
        let world = app.world();
        assert_eq!(
            world.get::<ClosesWindow>(close),
            Some(&ClosesWindow(GuildStorage::ID))
        );
        assert_eq!(world.get::<HudWindow>(root).unwrap().close_button, close);
    }
}
