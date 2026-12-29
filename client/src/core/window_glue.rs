//! Puts a window the window service built onto this client's interface.
//!
//! Idea: `sro_ui` builds a window from data and knows neither the camera of the
//! screen nor the layers of the client. One observer, the same in every scene,
//! gives each new root what the rest of the client looks for on it: the UI
//! camera, and the layer its class stands on. The class names its layer in the
//! `ebene` column of `class_layouts.tsv`, by a constant of [`layer`] in lower
//! case (`system`); no name is a window. What a scene has put on a root itself
//! stays.

use bevy::prelude::*;
use bevy::ui::{GlobalZIndex, UiTargetCamera};
use sro_layout::register::{read_class_layouts, CLASS_LAYOUTS};
use sro_ui::windows::{WindowRegister, WindowRoot};

use crate::plugins::hud::layer;

pub struct WindowGluePlugin;

impl Plugin for WindowGluePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(put_on_the_interface);
    }
}

fn put_on_the_interface(
    add: On<Add<WindowRoot>>,
    roots: Query<(&WindowRoot, Has<UiTargetCamera>, Has<GlobalZIndex>)>,
    register: Res<WindowRegister>,
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let Ok((WindowRoot(id), on_camera, on_layer)) = roots.get(add.entity) else {
        return;
    };
    let mut root = commands.entity(add.entity);
    if !on_camera {
        if let Some(camera) = cameras.iter().next() {
            root.insert(UiTargetCamera(camera));
        }
    }
    if !on_layer {
        root.insert(layer_of(register.class_of(*id)));
    }
}

/// The layer a class stands on: the one its row names, a window if it names
/// none or the class has no row.
fn layer_of(class: Option<&str>) -> GlobalZIndex {
    let row = class.and_then(|class| {
        let rows = read_class_layouts(CLASS_LAYOUTS).ok()?;
        rows.into_iter().find(|row| row.class == class)
    });
    match row.and_then(|row| row.layer) {
        None => layer::WINDOW,
        Some(name) => layer_named(&name).unwrap_or_else(|| {
            warn!("class_layouts.tsv: {name:?} is no layer, the window stands on `window`");
            layer::WINDOW
        }),
    }
}

/// The constants of [`layer`] by name.
fn layer_named(name: &str) -> Option<GlobalZIndex> {
    Some(match name {
        "debug" => layer::DEBUG,
        "lightning" => layer::LIGHTNING,
        "nameplate" => layer::NAMEPLATE,
        "message" => layer::MESSAGE,
        "damage" => layer::DAMAGE,
        "standing" => layer::STANDING,
        "standing_popup" => layer::STANDING_POPUP,
        "window" => layer::WINDOW,
        "menu" => layer::MENU,
        "question" => layer::QUESTION,
        "notice" => layer::NOTICE,
        "tooltip" => layer::TOOLTIP,
        "dragged" => layer::DRAGGED,
        "system" => layer::SYSTEM,
        "help" => layer::HELP,
        "disconnected" => layer::DISCONNECTED,
        "fade" => layer::FADE,
        "loading" => layer::LOADING,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use bevy::camera::{NormalizedRenderTarget, RenderTarget};
    use bevy::ecs::system::RunSystemOnce;
    use bevy::picking::pointer::{Location, PointerLocation};
    use sro_ui::bind::{Bind, LayoutRef, WindowSpec};
    use sro_ui::command::WindowId;
    use sro_ui::layout::HudLayoutPlugin;
    use sro_ui::windows::{UiAppExt, WindowServicePlugin, Windows};

    use super::*;
    use crate::assets::resinfo::interface_text::{InterfaceText, InterfaceTextAsset};
    use crate::plugins::cursor::pointer_over_ui;
    use crate::plugins::hud::window_smoke::{layout_app, plant_tree};
    use crate::plugins::textdata::Tables;

    const SCREEN: UVec2 = UVec2::new(1024, 768);

    #[derive(Resource)]
    struct NoState;

    /// A window of a class the table puts on the system layer.
    struct SystemMenu;

    impl WindowSpec for SystemMenu {
        const ID: WindowId = WindowId("system_menu");
        const LAYOUT: LayoutRef = LayoutRef::Class("CIFSystemWnd");
        type Zustand = NoState;
        fn bind(_: &NoState, _: &mut Bind) {}
    }

    fn glue_app() -> (App, Entity) {
        let (mut app, camera) = layout_app(SCREEN);
        app.init_asset::<InterfaceTextAsset>()
            .init_resource::<Tables>()
            .add_plugins((
                HudLayoutPlugin,
                WindowServicePlugin::<Tables>::default(),
                WindowGluePlugin,
            ))
            .add_window::<SystemMenu>();
        app.world_mut()
            .entity_mut(camera)
            .insert(RenderTarget::None { size: SCREEN });
        (app, camera)
    }

    /// The register of the player's `ginterface.txt`, as far as the system window
    /// is in it: its place, and a frame.
    fn plant_register(app: &mut App) {
        let text = "Section = Create,\"0\",\"0\"\n{\nGDR_SYSTEM:CIFSystemWnd\n{\n\
                    Rect=RECT,\"300,200,214,245\"\n\
                    DDJ=STRING,\"interface\\\\frame\\\\mframe_wnd_\"\n}\n}";
        let text = InterfaceText::from(text.lines().map(str::to_string).collect::<Vec<_>>());
        let handle = app
            .world()
            .resource::<AssetServer>()
            .get_handle::<InterfaceTextAsset>("media://resinfo/ginterface.txt")
            .expect("the window asks for the register");
        app.world_mut()
            .resource_mut::<Assets<InterfaceTextAsset>>()
            .insert(&handle, text.into())
            .expect("the handle is alive");
    }

    /// Every name the table gives is a layer, the class of the system window
    /// stands on its own, and the rest stand on `window`.
    #[test]
    fn a_class_stands_on_the_layer_the_table_names() {
        let rows = read_class_layouts(CLASS_LAYOUTS).expect("the table reads");
        let unknown: Vec<_> = rows
            .iter()
            .filter(|row| {
                row.layer
                    .as_deref()
                    .is_some_and(|name| layer_named(name).is_none())
            })
            .map(|row| &row.class)
            .collect();
        assert!(unknown.is_empty(), "these name no layer: {unknown:?}");
        assert_eq!(layer_of(Some("CIFSystemWnd")), layer::SYSTEM);
        assert_eq!(layer_of(Some("CCountBox")), layer::WINDOW);
        assert_eq!(layer_of(None), layer::WINDOW);
    }

    /// A window the service built lies on the UI camera and on its layer, and
    /// the pointer over its frame is the window's and not the world's.
    #[test]
    fn a_built_window_lies_on_the_camera_and_the_layer_of_its_class() {
        let (mut app, camera) = glue_app();
        app.world_mut()
            .run_system_once(|mut windows: Windows| windows.open(SystemMenu::ID))
            .unwrap();
        app.update();
        plant_tree(&mut app, "ifsystemwnd.txt", &[("GDR_LABEL", 1)]);
        plant_register(&mut app);
        app.update();
        app.update();

        let world = app.world_mut();
        let mut roots = world.query::<(Entity, &WindowRoot)>();
        let root = roots
            .iter(world)
            .find(|(_, root)| root.0 == SystemMenu::ID)
            .map(|(entity, _)| entity)
            .expect("the window is built");
        assert_eq!(world.get::<UiTargetCamera>(root).map(|c| c.0), Some(camera));
        assert_eq!(world.get::<GlobalZIndex>(root), Some(&layer::SYSTEM));

        let mut taken = |position: Vec2| {
            let world = app.world_mut();
            let target = NormalizedRenderTarget::None {
                width: SCREEN.x,
                height: SCREEN.y,
            };
            let mut pointers = world.query::<&mut PointerLocation>();
            *pointers.single_mut(world).expect("one mouse") =
                PointerLocation::new(Location { target, position });
            app.update();
            app.world_mut()
                .run_system_cached(pointer_over_ui)
                .expect("pointer_over_ui failed")
        };
        assert!(taken(Vec2::new(400.0, 300.0)), "over the frame");
        assert!(!taken(Vec2::new(50.0, 50.0)), "beside the window");
    }

    /// What a scene has put on a root stays.
    #[test]
    fn what_a_root_has_it_keeps() {
        let (mut app, _) = glue_app();
        let mine = app.world_mut().spawn_empty().id();
        let root = app
            .world_mut()
            .spawn((
                WindowRoot(WindowId("mine")),
                UiTargetCamera(mine),
                layer::MENU,
            ))
            .id();
        app.update();
        let world = app.world();
        assert_eq!(world.get::<UiTargetCamera>(root).map(|c| c.0), Some(mine));
        assert_eq!(world.get::<GlobalZIndex>(root), Some(&layer::MENU));
    }
}
