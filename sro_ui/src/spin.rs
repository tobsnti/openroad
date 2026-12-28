//! The page control (`CIFSpinButtonCtrl`, KONZEPT/06 §6.2.2 group 2): two
//! arrows with the page number between them.
//!
//! Idea: the control is built the way a window is, from data. The class table
//! names a prototype file whose `Create` section holds the arrows and the
//! number as three controls of their own, placed from the corner of the host.
//! Once that file has loaded and a window has said a page, [`resolve_spins`]
//! spawns them under the host. The host keeps no page: the window says it as
//! [`Spin`], [`show_spins`] writes it, and an arrow reports the page it would
//! turn to as `UiArt::Select`; the window sets that page and says it again. A
//! window that has not said a page, one that still draws its own arrows, keeps
//! its control as it is.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use sro_layout::register::{read_class_layouts, CLASS_LAYOUTS};
use sro_layout::resinfo::{Element, InterfaceText, Section};

use crate::command::{UiArt, UiCommand, UiCtl};
use crate::layout::{control_by_id, spawn_controls, HudLayouts};
use crate::loader::InterfaceTextAsset;

// The prototype's controls by `ID`, which is how the original's code finds them
// (`ifspincontrol.txt`; `ifspin_option.txt` has the same three).
const TEXT: i32 = 0;
const PREV: i32 = 1;
const NEXT: i32 = 2;

/// The page a window shows in a spin control, and how many pages there are.
/// `page` counts from 0; the number shown is one more.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spin {
    pub page: u16,
    pub pages: u16,
}

/// A spin control that waits for its prototype file and for its window's page.
#[derive(Component)]
pub(crate) struct LayoutSpin {
    pub(crate) class: String,
    pub(crate) font: TextFont,
    pub(crate) scale: f32,
}

/// What was built under a spin control: its arrows, and the `Text` of its number.
#[derive(Component, Clone, Copy)]
pub(crate) struct SpinParts {
    prev: Entity,
    next: Entity,
    text: Entity,
}

/// An arrow, and by how many pages it turns its control.
#[derive(Component)]
struct SpinArrow {
    host: Entity,
    step: i32,
}

/// The file and section the class table gives `class`.
fn prototype(class: &str) -> Option<(String, String)> {
    let rows = read_class_layouts(CLASS_LAYOUTS).ok()?;
    let row = rows.into_iter().find(|row| row.class == class)?;
    Some((row.file?, row.section?))
}

/// The section `name` of the prototype, if it has the three controls.
fn section_of<'a>(text: &'a InterfaceText, name: &str) -> Option<&'a Section> {
    let section = text.0.iter().find(|section| section.name == name)?;
    let whole = [TEXT, PREV, NEXT]
        .into_iter()
        .all(|id| control_by_id(section, id).is_some());
    whole.then_some(section)
}

/// Builds the parts of each waiting spin control whose window has said a page,
/// once its prototype has loaded.
pub(crate) fn resolve_spins(
    waiting: Query<(Entity, &LayoutSpin), With<Spin>>,
    mut layouts: ResMut<HudLayouts>,
    texts: Res<Assets<InterfaceTextAsset>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (host, spin) in &waiting {
        let Some((file, name)) = prototype(&spin.class) else {
            warn!("spin control: {} is not in class_layouts.tsv", spin.class);
            commands.entity(host).try_remove::<LayoutSpin>();
            continue;
        };
        layouts.request(&asset_server, &file);
        let Some(text) = layouts.get(&file, &texts) else {
            if layouts.failed(&file, &asset_server) {
                warn!("spin control: {file} did not load");
                commands.entity(host).try_remove::<LayoutSpin>();
            }
            continue;
        };
        let Some(section) = section_of(text, &name) else {
            warn!("spin control: {file} has no section {name} with its three controls");
            commands.entity(host).try_remove::<LayoutSpin>();
            continue;
        };
        let server = AssetServer::clone(&asset_server);
        let build = grow(
            section.structs.clone(),
            server,
            spin.font.clone(),
            spin.scale,
        );
        commands.entity(host).queue_silenced(build);
    }
}

/// Puts the prototype's controls under the host, in one step: a window closed in
/// the frame its file arrived has taken the host away by then, and nothing is
/// left behind.
fn grow(
    controls: Vec<Element>,
    server: AssetServer,
    font: TextFont,
    scale: f32,
) -> impl FnOnce(EntityWorldMut) + Send + 'static {
    move |mut entity: EntityWorldMut| {
        entity.remove::<LayoutSpin>();
        let host = entity.id();
        entity.world_scope(|world| {
            // the controls name no text keys; the number is written by `show_spins`
            let strings = HashMap::<String, String>::new();
            let mut commands = world.commands();
            let built = spawn_controls(
                &mut commands,
                &server,
                &strings,
                &font,
                controls.iter(),
                host,
                scale,
            );
            let (prev, next) = (built.by_id[&PREV], built.by_id[&NEXT]);
            let text = built.text_by_id[&TEXT];
            for (arrow, step) in [(prev, -1), (next, 1)] {
                let mut arrow = commands.entity(arrow);
                arrow.insert(SpinArrow { host, step }).observe(turn);
            }
            commands.entity(host).insert(SpinParts { prev, next, text });
            world.flush();
        });
    }
}

/// Writes each control's page: the number, and the arrow that has no page behind
/// it disabled (it then shows its `_disable` image).
pub(crate) fn show_spins(
    spins: Query<(&Spin, &SpinParts), Or<(Changed<Spin>, Added<SpinParts>)>>,
    mut texts: Query<&mut Text>,
    mut commands: Commands,
) {
    for (&Spin { page, pages }, parts) in &spins {
        let number = (u32::from(page) + 1).to_string();
        if let Ok(mut text) = texts.get_mut(parts.text) {
            if text.0 != number {
                text.0 = number;
            }
        }
        let ends = [
            (parts.prev, page == 0),
            (parts.next, u32::from(page) + 1 >= u32::from(pages)),
        ];
        for (arrow, at_end) in ends {
            let mut arrow = commands.entity(arrow);
            if at_end {
                arrow.try_insert(InteractionDisabled);
            } else {
                arrow.try_remove::<InteractionDisabled>();
            }
        }
    }
}

/// An arrow was activated: the page it turns to, if there is one.
fn turn(
    activate: On<Activate>,
    arrows: Query<&SpinArrow>,
    spins: Query<(&Spin, &UiCtl)>,
    mut out: MessageWriter<UiCommand>,
) {
    let Ok(&SpinArrow { host, step }) = arrows.get(activate.entity) else {
        return;
    };
    let Ok((spin, ctl)) = spins.get(host) else {
        return;
    };
    let Ok(index) = u16::try_from(i32::from(spin.page) + step) else {
        return;
    };
    if index < spin.pages {
        out.write(UiCommand {
            ui: ctl.0.clone(),
            art: UiArt::Select { index },
        });
    }
}

#[cfg(test)]
mod test {
    use bevy::ui_widgets::Button;
    use sro_layout::preprocess::Defines;
    use sro_layout::tree::{read_resinfo, read_resinfo_text, CtlKey};

    use super::*;
    use crate::command::{UiRef, WindowId};
    use crate::layout::{spawn_node, HudLayoutPlugin};

    /// The prototype as the data has it (`ifspincontrol.txt`, `Create`): the
    /// number and the two arrows.
    const PROTOTYPE: &str = "Interface Text\nSection = Create,\"0,0,0,0\",\"0\"\n{\n\
        GDR_SPIN_BTN_NEXT:CIFButton\n{\nID=INTEGER,\"2\"\nRect=RECT,\"34,0,16,16\"\n\
        DDJ=STRING,\"interface\\\\ifcommon\\\\com_right_arrow.ddj\"\n}\n\
        GDR_SPIN_BTN_PREV:CIFButton\n{\nID=INTEGER,\"1\"\nRect=RECT,\"0,0,16,16\"\n\
        DDJ=STRING,\"interface\\\\ifcommon\\\\com_left_arrow.ddj\"\n}\n\
        GDR_SPIN_TEXT_PAGE:CIFStatic\n{\nID=INTEGER,\"0\"\nRect=RECT,\"16,4,18,12\"\n\
        HAlign=INTEGER,\"1\"\nVAlign=INTEGER,\"1\"\n}\n}\n";

    /// A window with a page control, as `ifstorage.txt` has it.
    const HOST: &str = "Interface Text\nSection = Create,\"0,0,200,300\",\"0\"\n{\n\
        GDR_STORAGE_SPIN_PAGE:CIFSpinButtonCtrl\n{\nRect=RECT,\"102,254,50,16\"\n\
        DDJ=STRING,\"\"\n}\n}\n";

    fn host_ui() -> UiRef {
        UiRef {
            window: WindowId("storage"),
            key: CtlKey("GDR_STORAGE_SPIN_PAGE".into()),
            cell: None,
        }
    }

    fn prototype_text() -> InterfaceText {
        read_resinfo_text(PROTOTYPE.as_bytes(), &Defines::default()).unwrap()
    }

    /// An app with a page control in it and its prototype already loaded: the
    /// file the window service would have read from `Media.pk2`.
    fn app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_asset::<InterfaceTextAsset>()
        .add_plugins(HudLayoutPlugin)
        .add_message::<UiCommand>();
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let (file, _) = prototype("CIFSpinButtonCtrl").unwrap();
        // the request keeps the handle; the asset goes in under the path it loads from
        world.resource_mut::<HudLayouts>().request(&server, &file);
        let handle = server.load::<InterfaceTextAsset>(format!("media://resinfo/{file}"));
        let mut assets = world.resource_mut::<Assets<InterfaceTextAsset>>();
        assets.insert(&handle, prototype_text().into()).unwrap();
        let doc = read_resinfo("ifstorage.txt", HOST.as_bytes(), &Defines::default()).unwrap();
        let parent = world.spawn(Node::default()).id();
        let (host, _) = spawn_node(
            &mut world.commands(),
            &server,
            &HashMap::<String, String>::new(),
            &TextFont::default(),
            &doc.windows[0].root[0],
            parent,
            1.0,
        );
        world.flush();
        world.entity_mut(host).insert(UiCtl(host_ui()));
        (app, host)
    }

    /// The window says its page; the frame after, the control shows it.
    fn say(app: &mut App, host: Entity, page: u16, pages: u16) {
        let spin = Spin { page, pages };
        app.world_mut().entity_mut(host).insert(spin);
        app.update();
    }

    /// Nothing is built under a control no window has said a page for. Once
    /// one has, the controls of the prototype stand under the host at their
    /// own rects, and the arrows are buttons.
    #[test]
    fn a_spin_control_gets_the_controls_of_its_prototype_when_its_window_speaks() {
        let (mut app, host) = app();
        app.update();
        assert!(app.world().get::<SpinParts>(host).is_none());

        say(&mut app, host, 0, 3);
        let world = app.world();
        assert!(world.get::<LayoutSpin>(host).is_none());
        let parts = *world.get::<SpinParts>(host).unwrap();
        let rect = |entity: Entity| {
            let node = world.get::<Node>(entity).unwrap();
            [node.left, node.top, node.width, node.height].map(|side| match side {
                Val::Px(px) => px,
                other => panic!("{other:?}"),
            })
        };
        let label = world.get::<ChildOf>(parts.text).unwrap().parent();
        assert_eq!(rect(parts.prev), [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(rect(parts.next), [34.0, 0.0, 16.0, 16.0]);
        assert_eq!(rect(label), [16.0, 4.0, 18.0, 12.0]);
        for part in [parts.prev, parts.next, label] {
            assert_eq!(world.get::<ChildOf>(part).unwrap().parent(), host);
        }
        assert!(world.get::<Button>(parts.prev).is_some());
        assert!(world.get::<Button>(parts.next).is_some());
    }

    /// The number is the page plus one; an arrow with no page behind it is
    /// disabled.
    #[test]
    fn the_number_is_the_page_plus_one_and_an_arrow_at_an_end_is_disabled() {
        let (mut app, host) = app();
        say(&mut app, host, 0, 0);
        let parts = *app.world().get::<SpinParts>(host).unwrap();
        let show = |app: &mut App, page: u16, pages: u16| {
            say(app, host, page, pages);
            let world = app.world();
            let disabled = |arrow| world.get::<InteractionDisabled>(arrow).is_some();
            let number = world.get::<Text>(parts.text).unwrap().0.clone();
            (number, disabled(parts.prev), disabled(parts.next))
        };
        assert_eq!(show(&mut app, 0, 3), ("1".to_string(), true, false));
        assert_eq!(show(&mut app, 1, 3), ("2".to_string(), false, false));
        assert_eq!(show(&mut app, 2, 3), ("3".to_string(), false, true));
        assert_eq!(show(&mut app, 0, 1), ("1".to_string(), true, true));
    }

    /// An arrow says the page it turns to, as the control's own command; at the
    /// ends there is none.
    #[test]
    fn an_arrow_reports_the_page_it_turns_to_and_none_past_the_ends() {
        let (mut app, host) = app();
        say(&mut app, host, 0, 3);
        let parts = *app.world().get::<SpinParts>(host).unwrap();
        let press = |app: &mut App, page: u16, arrow: Entity| -> Vec<UiCommand> {
            let world = app.world_mut();
            world.entity_mut(host).insert(Spin { page, pages: 3 });
            world.trigger(Activate { entity: arrow });
            world
                .resource_mut::<Messages<UiCommand>>()
                .drain()
                .collect()
        };
        let select = |index| UiCommand {
            ui: host_ui(),
            art: UiArt::Select { index },
        };
        assert_eq!(press(&mut app, 1, parts.next), [select(2)]);
        assert_eq!(press(&mut app, 1, parts.prev), [select(0)]);
        assert!(press(&mut app, 2, parts.next).is_empty());
        assert!(press(&mut app, 0, parts.prev).is_empty());
    }

    /// A window closed in the frame its prototype arrived has taken the host
    /// away: the parts are not built, and none is left without a parent.
    #[test]
    fn a_host_taken_away_before_its_parts_are_built_leaves_nothing() {
        let (mut app, host) = app();
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let controls = prototype_text().0.remove(0).structs;
        world.commands().entity(host).despawn();
        let build = grow(controls, server, TextFont::default(), 1.0);
        world.commands().entity(host).queue_silenced(build);
        world.flush();
        let mut roots = world.query_filtered::<(), (With<Node>, Without<ChildOf>)>();
        assert_eq!(roots.iter(world).count(), 1);
    }

    /// The prototype of the data has the number and two arrows, by their
    /// `ID`s, at the rects the control is placed by.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p sro_ui spin -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn the_prototype_in_the_players_data_has_the_three_controls() {
        use std::path::PathBuf;

        use sro_layout::resinfo::DEFINE_FILE;
        use sro_textdata::decode_textdata;

        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let (file, name) = prototype("CIFSpinButtonCtrl").unwrap();
        let bytes = std::fs::read(media.join("resinfo").join(&file)).unwrap();
        let doc = read_resinfo(&file, &bytes, &defines).unwrap();
        let window = doc.windows.iter().find(|w| w.section == name).unwrap();
        let shape = |id| {
            let node = window.root.iter().find(|node| node.id == id).unwrap();
            let rect = node.rect;
            (node.class.clone(), [rect.x, rect.y, rect.w, rect.h])
        };
        assert_eq!(shape(TEXT), ("CIFStatic".to_string(), [16, 4, 18, 12]));
        assert_eq!(shape(PREV), ("CIFButton".to_string(), [0, 0, 16, 16]));
        assert_eq!(shape(NEXT), ("CIFButton".to_string(), [34, 0, 16, 16]));
    }
}
