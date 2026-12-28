//! The slider (`CIFHScroll_Option`, KONZEPT/06 §6.2.2 group 8, `Slider`): a
//! thumb on a track, with an arrow at either end.
//!
//! Idea: the control is built the way a window is, from data, and it is
//! driven by `bevy_ui_widgets`' own `Slider`. The class table names a prototype
//! file whose `Create` section holds the thumb and both arrows as controls of
//! their own, placed from the corner of the host; [`resolve_sliders`] spawns them
//! under the host once the file has loaded. Dragging and clicking the track are
//! the widget's (it measures the thumb and the pointer itself, so the scale of
//! the window does not matter); this file moves the thumb to the value and makes
//! the arrows step it. The slider is controlled: it keeps no value. The window
//! says its share as it does for a gauge (`Bind::progress`, [`Gauge`]), a drag or
//! an arrow reports the new one as `UiArt::Value`, and the window says it again.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::ui_widgets::{
    Activate, Slider, SliderOrientation, SliderRange, SliderStep, SliderThumb, SliderValue,
};
use sro_layout::register::{read_class_layouts, CLASS_LAYOUTS};
use sro_layout::resinfo::{Element, InterfaceText, Section};

use crate::command::{UiArt, UiCommand, UiCtl};
use crate::gauge::Gauge;
use crate::layout::{control_by_id, spawn_controls, HudLayouts};
use crate::loader::InterfaceTextAsset;

// The prototype's controls by `ID` (`ifhscroll_option.txt`).
const LEFT: i32 = 0;
const RIGHT: i32 = 1;
const THUMB: i32 = 2;

/// What one arrow moves the value by: a tenth of the range, so the whole
/// range is ten clicks. The data has no step [U].
const STEP: f32 = 0.1;

/// A slider that waits for its prototype file.
#[derive(Component)]
pub(crate) struct LayoutSlider {
    pub(crate) class: String,
    pub(crate) font: TextFont,
    pub(crate) scale: f32,
}

/// What was built under a slider: its thumb, and how far the thumb can move
/// along the slider, in pixels.
#[derive(Component, Clone, Copy)]
struct SliderParts {
    thumb: Entity,
    travel: f32,
}

/// An arrow, and the way it moves its slider: -1 or 1.
#[derive(Component)]
struct SliderArrow {
    host: Entity,
    way: f32,
}

/// The file and section the class table gives `class`.
fn prototype(class: &str) -> Option<(String, String)> {
    let rows = read_class_layouts(CLASS_LAYOUTS).ok()?;
    let row = rows.into_iter().find(|row| row.class == class)?;
    Some((row.file?, row.section?))
}

/// The section `name` of the prototype, if it has the thumb and both arrows.
fn section_of<'a>(text: &'a InterfaceText, name: &str) -> Option<&'a Section> {
    let section = text.0.iter().find(|section| section.name == name)?;
    let whole = [LEFT, RIGHT, THUMB]
        .into_iter()
        .all(|id| control_by_id(section, id).is_some());
    whole.then_some(section)
}

pub(crate) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (
            resolve_sliders.run_if(any_with_component::<LayoutSlider>),
            show_sliders,
            place_thumbs,
        ),
    );
}

/// Builds the parts of each waiting slider once its prototype has loaded.
fn resolve_sliders(
    waiting: Query<(Entity, &LayoutSlider)>,
    mut layouts: ResMut<HudLayouts>,
    texts: Res<Assets<InterfaceTextAsset>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (host, slider) in &waiting {
        let Some((file, name)) = prototype(&slider.class) else {
            warn!("slider: {} is not in class_layouts.tsv", slider.class);
            commands.entity(host).try_remove::<LayoutSlider>();
            continue;
        };
        layouts.request(&asset_server, &file);
        let Some(text) = layouts.get(&file, &texts) else {
            if layouts.failed(&file, &asset_server) {
                warn!("slider: {file} did not load");
                commands.entity(host).try_remove::<LayoutSlider>();
            }
            continue;
        };
        let Some(section) = section_of(text, &name) else {
            warn!("slider: {file} has no section {name} with its three controls");
            commands.entity(host).try_remove::<LayoutSlider>();
            continue;
        };
        let server = AssetServer::clone(&asset_server);
        let build = grow(
            section.structs.clone(),
            server,
            slider.font.clone(),
            slider.scale,
        );
        commands.entity(host).queue_silenced(build);
    }
}

/// Puts the prototype's controls under the host and makes the host a `Slider`,
/// in one step: a window closed in the frame its file arrived has taken the
/// host away by then, and nothing is left behind.
fn grow(
    controls: Vec<Element>,
    server: AssetServer,
    font: TextFont,
    scale: f32,
) -> impl FnOnce(EntityWorldMut) + Send + 'static {
    move |mut entity: EntityWorldMut| {
        entity.remove::<LayoutSlider>();
        let host = entity.id();
        let host_width = entity.get::<Node>().map(|node| node.width);
        entity.world_scope(|world| {
            // the controls name no text keys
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
            let (left, right) = (built.by_id[&LEFT], built.by_id[&RIGHT]);
            let thumb = built.by_id[&THUMB];
            for (arrow, way) in [(left, -1.0), (right, 1.0)] {
                let mut arrow = commands.entity(arrow);
                arrow.insert(SliderArrow { host, way }).observe(nudge);
            }
            commands.entity(thumb).insert(SliderThumb);
            world.flush();
            let thumb_width = world.get::<Node>(thumb).map(|node| node.width);
            let travel = match (host_width, thumb_width) {
                (Some(Val::Px(wide)), Some(Val::Px(thick))) => (wide - thick).max(0.0),
                _ => 0.0,
            };
            world.entity_mut(host).insert((
                Slider {
                    orientation: SliderOrientation::Horizontal,
                    ..default()
                },
                SliderStep(STEP),
                SliderParts { thumb, travel },
                Pickable::default(),
            ));
        });
    }
}

/// The share the window says is the slider's value.
fn show_sliders(
    sliders: Query<(Entity, &Gauge), (With<SliderParts>, Or<(Changed<Gauge>, Added<SliderParts>)>)>,
    mut commands: Commands,
) {
    for (slider, &Gauge(share)) in &sliders {
        let share = share.clamp(0.0, 1.0);
        commands.entity(slider).try_insert(SliderValue(share));
    }
}

/// Puts each thumb as far along its slider as the value says.
fn place_thumbs(
    sliders: Query<
        (&SliderValue, &SliderRange, &SliderParts),
        Or<(Changed<SliderValue>, Added<SliderParts>)>,
    >,
    mut nodes: Query<&mut Node>,
) {
    for (value, range, parts) in &sliders {
        if let Ok(mut node) = nodes.get_mut(parts.thumb) {
            node.left = Val::Px(range.thumb_position(value.0) * parts.travel);
        }
    }
}

/// An arrow was activated: the value one step on, if there is one.
fn nudge(
    activate: On<Activate>,
    arrows: Query<&SliderArrow>,
    sliders: Query<(&SliderValue, &SliderRange, &SliderStep, &UiCtl)>,
    mut out: MessageWriter<UiCommand>,
) {
    let Ok(&SliderArrow { host, way }) = arrows.get(activate.entity) else {
        return;
    };
    let Ok((value, range, step, ctl)) = sliders.get(host) else {
        return;
    };
    let to = range.clamp(value.0 + way * step.0);
    if to != value.0 {
        out.write(UiCommand {
            ui: ctl.0.clone(),
            art: UiArt::Value(to),
        });
    }
}

#[cfg(test)]
mod test {
    use sro_layout::preprocess::Defines;
    use sro_layout::tree::{read_resinfo, read_resinfo_text, CtlKey};

    use super::*;
    use crate::command::{UiRef, WindowId};
    use crate::layout::{spawn_node, HudLayoutPlugin};

    /// The prototype as the data has it (`ifhscroll_option.txt`, `Create`): the
    /// thumb and the two arrows.
    const PROTOTYPE: &str = "Interface Text\nSection = Create,\"0,0,0,0\",\"0\"\n{\n\
        GDR_IFHS_BTN_SCROLLTHUMB:CIFButton\n{\nID=INTEGER,\"2\"\nRect=RECT,\"0,0,16,16\"\n\
        DDJ=STRING,\"interface\\\\ifcommon\\\\com_scroll_button.ddj\"\n}\n\
        GDR_IFHS_BTN_SCROLLRIGHT:CIFButton\n{\nID=INTEGER,\"1\"\nRect=RECT,\"186,-3,24,24\"\n\
        DDJ=STRING,\"interface\\\\ifcommon\\\\com_right_bigarrow.ddj\"\n}\n\
        GDR_IFHS_BTN_SCROLLLEFT:CIFButton\n{\nID=INTEGER,\"0\"\nRect=RECT,\"-21,-3,24,24\"\n\
        DDJ=STRING,\"interface\\\\ifcommon\\\\com_left_bigarrow.ddj\"\n}\n}\n";

    /// A pane with a slider, as `ifoption_audio.txt` has it.
    const HOST: &str = "Interface Text\nSection = Create,\"0,0,364,219\",\"0\"\n{\n\
        GDR_OPT_AUDIO_BGM_SCROLL:CIFHScroll_Option\n{\nRect=RECT,\"38,42,207,16\"\n\
        DDJ=STRING,\"\"\n}\n}\n";

    fn host_ui() -> UiRef {
        UiRef {
            window: WindowId("options"),
            key: CtlKey("GDR_OPT_AUDIO_BGM_SCROLL".into()),
            cell: None,
        }
    }

    /// An app with a slider in it and its prototype already loaded: the file
    /// the window service would have read from `Media.pk2`.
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
        let (file, _) = prototype("CIFHScroll_Option").unwrap();
        // the request keeps the handle; the asset goes in under the path it loads from
        world.resource_mut::<HudLayouts>().request(&server, &file);
        let handle = server.load::<InterfaceTextAsset>(format!("media://resinfo/{file}"));
        let text = read_resinfo_text(PROTOTYPE.as_bytes(), &Defines::default()).unwrap();
        let mut assets = world.resource_mut::<Assets<InterfaceTextAsset>>();
        assets.insert(&handle, text.into()).unwrap();
        let doc = read_resinfo("ifoption_audio.txt", HOST.as_bytes(), &Defines::default()).unwrap();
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

    /// The window says its share; two frames on, the thumb shows it.
    fn say(app: &mut App, host: Entity, share: f32) {
        app.world_mut().entity_mut(host).insert(Gauge(share));
        app.update();
        app.update();
    }

    fn arrow(app: &App, host: Entity, way: f32) -> Entity {
        let world = app.world();
        let kids = world.get::<Children>(host).unwrap();
        let found = kids.iter().find(|kid| {
            let arrow = world.get::<SliderArrow>(**kid);
            arrow.is_some_and(|arrow| arrow.way == way)
        });
        *found.unwrap()
    }

    /// Once its prototype has loaded, the slider is a `Slider` with the thumb
    /// and the arrows of the prototype at their own rects.
    #[test]
    fn a_slider_gets_the_controls_of_its_prototype_and_a_thumb_to_drag() {
        let (mut app, host) = app();
        assert!(app.world().get::<SliderParts>(host).is_none());
        app.update();
        let world = app.world();
        assert!(world.get::<LayoutSlider>(host).is_none());
        assert!(world.get::<Slider>(host).is_some());
        let parts = *world.get::<SliderParts>(host).unwrap();
        assert!(world.get::<SliderThumb>(parts.thumb).is_some());
        assert_eq!(parts.travel, 207.0 - 16.0);
        let rect = |entity: Entity| {
            let node = world.get::<Node>(entity).unwrap();
            [node.left, node.top, node.width, node.height].map(|side| match side {
                Val::Px(px) => px,
                other => panic!("{other:?}"),
            })
        };
        assert_eq!(rect(parts.thumb), [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(rect(arrow(&app, host, -1.0)), [-21.0, -3.0, 24.0, 24.0]);
        assert_eq!(rect(arrow(&app, host, 1.0)), [186.0, -3.0, 24.0, 24.0]);
        for part in [parts.thumb, arrow(&app, host, -1.0), arrow(&app, host, 1.0)] {
            assert_eq!(world.get::<ChildOf>(part).unwrap().parent(), host);
        }
    }

    /// The thumb sits the share of its travel along the slider, and a share
    /// outside 0 to 1 is held to the ends.
    #[test]
    fn the_thumb_goes_to_the_share_the_window_says() {
        let (mut app, host) = app();
        app.update();
        let thumb = app.world().get::<SliderParts>(host).unwrap().thumb;
        let left = |app: &App| app.world().get::<Node>(thumb).unwrap().left;
        say(&mut app, host, 0.5);
        assert_eq!(
            app.world().get::<SliderValue>(host),
            Some(&SliderValue(0.5))
        );
        assert_eq!(left(&app), Val::Px(95.5));
        say(&mut app, host, 1.0);
        assert_eq!(left(&app), Val::Px(191.0));
        say(&mut app, host, 7.0);
        assert_eq!(left(&app), Val::Px(191.0));
        say(&mut app, host, 0.0);
        assert_eq!(left(&app), Val::Px(0.0));
    }

    /// An arrow says the value one step on, as the control's own command; at
    /// the ends there is none.
    #[test]
    fn an_arrow_reports_the_value_one_step_on_and_none_past_the_ends() {
        let (mut app, host) = app();
        app.update();
        let (prev, next) = (arrow(&app, host, -1.0), arrow(&app, host, 1.0));
        let press = |app: &mut App, share: f32, arrow: Entity| -> Vec<UiCommand> {
            say(app, host, share);
            let world = app.world_mut();
            world.trigger(Activate { entity: arrow });
            world
                .resource_mut::<Messages<UiCommand>>()
                .drain()
                .collect()
        };
        let value = |sent: Vec<UiCommand>| -> Vec<f32> {
            let own = |command: UiCommand| {
                assert_eq!(command.ui, host_ui());
                match command.art {
                    UiArt::Value(value) => value,
                    other => panic!("{other:?}"),
                }
            };
            sent.into_iter().map(own).collect()
        };
        let on = value(press(&mut app, 0.5, next));
        assert!(on.len() == 1 && (on[0] - 0.6).abs() < 1e-6, "{on:?}");
        let back = value(press(&mut app, 0.5, prev));
        assert!(back.len() == 1 && (back[0] - 0.4).abs() < 1e-6, "{back:?}");
        assert!(press(&mut app, 1.0, next).is_empty());
        assert!(press(&mut app, 0.0, prev).is_empty());
    }

    /// A window closed in the frame its prototype arrived has taken the host
    /// away: the parts are not built, and none is left without a parent.
    #[test]
    fn a_host_taken_away_before_its_parts_are_built_leaves_nothing() {
        let (mut app, host) = app();
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let text = read_resinfo_text(PROTOTYPE.as_bytes(), &Defines::default()).unwrap();
        let controls = text.0[0].structs.clone();
        world.commands().entity(host).despawn();
        let build = grow(controls, server, TextFont::default(), 1.0);
        world.commands().entity(host).queue_silenced(build);
        world.flush();
        let mut roots = world.query_filtered::<(), (With<Node>, Without<ChildOf>)>();
        assert_eq!(roots.iter(world).count(), 1);
    }

    /// The prototype of the data has the thumb and the two arrows, by their
    /// `ID`s, at the rects the control is placed by.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p sro_ui slider -- --ignored --nocapture`.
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
        let (file, name) = prototype("CIFHScroll_Option").unwrap();
        let bytes = std::fs::read(media.join("resinfo").join(&file)).unwrap();
        let doc = read_resinfo(&file, &bytes, &defines).unwrap();
        let window = doc.windows.iter().find(|w| w.section == name).unwrap();
        let shape = |id| {
            let node = window.root.iter().find(|node| node.id == id).unwrap();
            let rect = node.rect;
            (node.class.clone(), [rect.x, rect.y, rect.w, rect.h])
        };
        assert_eq!(shape(LEFT), ("CIFButton".to_string(), [-21, -3, 24, 24]));
        assert_eq!(shape(RIGHT), ("CIFButton".to_string(), [186, -3, 24, 24]));
        assert_eq!(shape(THUMB), ("CIFButton".to_string(), [0, 0, 16, 16]));
    }
}
