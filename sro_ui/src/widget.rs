//! The button family on `bevy_ui_widgets` (KONZEPT/06 §6.2.2 group 2, PLAN
//! M3.2d).
//!
//! Idea: `spawn_node` gives each control of the family its headless widget,
//! so that input arrives as the widget's own event: `Activate` from a
//! button, `ValueChange<bool>` from a box, `ValueChange<Entity>` from a radio
//! group. M3.2e turns these into `UiCommand`. A widget keeps no state of its
//! own: whether a box is ticked is the window's to say (it sets `Checked`),
//! as the binding will (M3.3). The images follow the state in the one system
//! [`update_image_button_visuals`](crate::skin::update_image_button_visuals).

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Button, Checkbox, RadioGroup};
use sro_layout::kind::Kind;

use crate::skin::{CheckedImage, ImageButtonStyle};

/// Make `entity`, a control of building block `kind`, its widget. `art` is
/// its image from the data (path and handle), if it has one.
pub(crate) fn insert_widget(
    entity: &mut EntityCommands,
    asset_server: &AssetServer,
    kind: Kind,
    art: Option<(&str, &Handle<Image>)>,
) {
    let pointer = (Hovered::default(), Pickable::default());
    match kind {
        Kind::Button | Kind::Close | Kind::DropDown => entity.insert((Button, pointer)),
        Kind::Check => entity.insert((Checkbox, pointer)),
        // the options the window adds are what the pointer hits
        Kind::Radio => entity.insert(RadioGroup),
        // no input: drawn by `spawn_node` ([`crate::gauge`])
        Kind::Gauge => return,
        // its parts come from a prototype file ([`crate::slider`])
        Kind::Slider => return,
        // its text child is the input (`spawn_node`)
        Kind::Edit => return,
    };
    let Some((path, image)) = art else {
        return;
    };
    if let Some(style) = ImageButtonStyle::from_base(asset_server, path, image.clone()) {
        entity.insert(style);
    }
    // 42 of the 48 boxes name their `_off` image (V data test below)
    if let (Kind::Check, Some(stem)) = (kind, path.strip_suffix("_off.ddj")) {
        entity.insert(CheckedImage(asset_server.load(format!("{stem}_on.ddj"))));
    }
}

#[cfg(test)]
mod test {
    use std::collections::HashMap;

    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::{Pointer, PointerClick, PointerPress, PointerRelease};
    use bevy::picking::pointer::{Location, PointerButton, PointerId};
    use bevy::ui::Checked;
    use bevy::ui_widgets::{
        Activate, ButtonPlugin, CheckboxPlugin, RadioButton, RadioGroupPlugin, ValueChange,
    };
    use bevy::window::{PrimaryWindow, Window, WindowRef};
    use sro_layout::preprocess::Defines;
    use sro_layout::tree::read_resinfo;

    use super::*;

    /// What the widgets reported, in order.
    #[derive(Resource, Default)]
    struct Heard(Vec<String>);

    fn app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .add_plugins((
            crate::layout::HudLayoutPlugin,
            ButtonPlugin,
            CheckboxPlugin,
            RadioGroupPlugin,
        ))
        .init_resource::<Heard>()
        .add_observer(
            |e: On<Activate>, mut heard: ResMut<Heard>, names: Query<&Name>| {
                heard
                    .0
                    .push(format!("Activate {}", names.get(e.entity).unwrap()));
            },
        )
        .add_observer(
            |e: On<ValueChange<bool>>, mut heard: ResMut<Heard>, names: Query<&Name>| {
                let name = names.get(e.source).map_or("option", Name::as_str);
                heard.0.push(format!("ValueChange {name} {}", e.value));
            },
        )
        .add_observer(
            |e: On<ValueChange<Entity>>, mut heard: ResMut<Heard>, names: Query<&Name>| {
                let name = names.get(e.source).unwrap();
                let option = names.get(e.value).map_or("option", Name::as_str);
                heard.0.push(format!("ValueChange {name} {option}"));
            },
        );
        let window = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        (app, window)
    }

    /// Press, click and release on `target`, in the order the picking
    /// backend sends them: a button activates on the click only while it
    /// is `Pressed`.
    fn click(app: &mut App, target: Entity, window: Entity) {
        let location = Location {
            target: NormalizedRenderTarget::Window(
                WindowRef::Entity(window).normalize(Some(window)).unwrap(),
            ),
            position: Vec2::ZERO,
        };
        let pointer = Pointer::new(PointerId::Mouse, location);
        let (button, hit) = (
            PointerButton::Primary,
            HitData::new(window, 0.0, None, None),
        );
        let world = app.world_mut();
        world.trigger(PointerPress {
            entity: target,
            pointer: pointer.clone(),
            button,
            hit: hit.clone(),
            count: 1,
        });
        // the widget's `Pressed` is a command; picking sends the click later
        world.flush();
        world.trigger(PointerClick {
            entity: target,
            pointer: pointer.clone(),
            button,
            hit: hit.clone(),
            duration: std::time::Duration::from_millis(10),
            count: 1,
        });
        world.trigger(PointerRelease {
            entity: target,
            pointer,
            button,
            hit,
        });
        app.update();
    }

    /// PLAN M3.2d "Klick/Wert": a layout's button, box and radio group,
    /// built by `spawn_node`, report a click as their widget event. The box
    /// shows its `_on` image once the window ticks it.
    #[test]
    fn the_button_family_reports_a_click() {
        let text = "Interface Text\nSection = Create,\"0,0,200,40\",\"0\"\n{\n\
            GDR_OK:CIFButton\n{\nRect=RECT,\"10,10,44,20\"\n\
            DDJ=STRING,\"interface\\\\x\\\\b.ddj\"\n}\n\
            GDR_TICK:CIFCheckBox\n{\nRect=RECT,\"60,10,16,16\"\n\
            DDJ=STRING,\"interface\\\\x\\\\box_off.ddj\"\n}\n\
            GDR_PICK:CIFRadioButton\n{\nRect=RECT,\"80,10,100,16\"\n}\n}\n";
        let doc = read_resinfo("ifx.txt", text.as_bytes(), &Defines::default()).unwrap();
        let (mut app, window) = app();
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let parent = world.spawn(Node::default()).id();
        let strings: HashMap<String, String> = HashMap::new();
        // by name: the tree lists the file's controls back to front
        let [ok, tick, pick] = ["GDR_OK", "GDR_TICK", "GDR_PICK"].map(|name| {
            let node = doc.windows[0].root.iter().find(|n| n.name == name).unwrap();
            crate::layout::spawn_node(
                &mut world.commands(),
                &server,
                &strings,
                &TextFont::default(),
                node,
                parent,
                1.0,
            )
            .0
        });
        world.flush();
        // the window's options, as it adds them
        let option = world.spawn((RadioButton, ChildOf(pick))).id();
        world.flush();

        click(&mut app, ok, window);
        click(&mut app, tick, window);
        click(&mut app, option, window);
        assert_eq!(
            app.world().resource::<Heard>().0,
            [
                "Activate GDR_OK",
                "ValueChange GDR_TICK true",
                "ValueChange option true",
                "ValueChange GDR_PICK option",
            ]
        );

        let world = app.world_mut();
        let on = world.get::<CheckedImage>(tick).unwrap().0.clone();
        assert_eq!(
            on.path().unwrap().to_string(),
            "media://interface/x/box_on.ddj"
        );
        world
            .resource_mut::<Assets<Image>>()
            .insert(&on, Image::default())
            .unwrap();
        world.entity_mut(tick).insert(Checked);
        app.update();
        assert_eq!(app.world().get::<ImageNode>(tick).unwrap().image, on);
    }

    /// KONZEPT/06 §6.2.2 "Daten-Lauf zaehlt Bloecke je Kind", for every row
    /// of `CLASS_KIND` (the gauges since M3.2d "Anzeige"), and the boxes whose `_on` image lies next to their
    /// `_off` image in Media.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p sro_ui widget -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn every_block_of_the_button_family_has_its_kind() {
        use std::collections::BTreeMap;
        use std::path::PathBuf;

        use sro_layout::kind::kind_of;
        use sro_layout::resinfo::DEFINE_FILE;
        use sro_layout::tree::{Art, LayoutNode};
        use sro_textdata::decode_textdata;

        fn walk(nodes: &[LayoutNode], f: &mut impl FnMut(&LayoutNode)) {
            for node in nodes {
                f(node);
                walk(&node.children, f);
            }
        }
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let mut kinds = BTreeMap::<String, usize>::new();
        let mut boxes_with_on = 0;
        for entry in std::fs::read_dir(media.join("resinfo")).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let Ok(doc) = read_resinfo(&name, &std::fs::read(&path).unwrap(), &defines) else {
                continue;
            };
            for window in &doc.windows {
                walk(&window.root, &mut |node| {
                    let Some(kind) = kind_of(&node.class) else {
                        return;
                    };
                    *kinds.entry(format!("{kind:?}")).or_default() += 1;
                    if let (Kind::Check, Art::Image(path)) = (kind, &node.art) {
                        let path = crate::layout::media_path(path);
                        let stem = path.strip_prefix("media://").unwrap();
                        let on = stem.strip_suffix("_off.ddj").map(|s| format!("{s}_on.ddj"));
                        boxes_with_on += usize::from(on.is_some_and(|on| media.join(on).exists()));
                    }
                });
            }
        }
        println!("blocks by kind: {kinds:?}, boxes with an _on image: {boxes_with_on}");
        let kinds: Vec<_> = kinds.iter().map(|(k, n)| (k.as_str(), *n)).collect();
        assert_eq!(
            kinds,
            [
                ("Button", 511),
                ("Check", 48),
                ("Close", 6),
                ("DropDown", 2),
                ("Edit", 69),
                ("Gauge", 63),
                ("Radio", 11),
                ("Slider", 3)
            ]
        );
        assert_eq!(boxes_with_on, 42);
    }
}
