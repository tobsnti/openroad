//! The windows that are open, from the back to the front.
//!
//! One that opens comes to lie in front of the others, and so does one that is taken
//! by its title bar [F OpenVSRO, e404152d5: `CGInterface::OnWndToggled`,
//! `CIFDragableArea`]. A press anywhere else in it does the same
//! (`hud.raise_on_click`); the original leaves the window where it is then, and one
//! whose title bar lies under another cannot be fetched. A
//! message box is no window, it lies over all of them ([`crate::plugins::hud::layer`]).
//!
//! A window is open for as long as its root is shown. Some roots are built when
//! their window opens, some once and are hidden after that, and many are built anew
//! whenever what they show changes. The last opens nothing and closes nothing: it is
//! the same window, by the place in the code that builds it ([`WindowAnchor`]).

use bevy::picking::PickingSystems;
use bevy::prelude::*;
use bevy::ui::UiSystems;
use sro_ui::focus::is_shown;
use sro_ui::windows::{WindowClosing, WindowRegister, WindowRoot};

use crate::core::window_glue::layer_of;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::game_window::{ChromeDragTarget, WindowAnchor};
use crate::plugins::hud::inventory::ui::InventoryRoot;
use crate::plugins::hud::layer;

#[derive(Resource, Default)]
pub struct WindowOrder {
    /// The open windows, the foremost at the end.
    open: Vec<WindowAnchor>,
    /// Those that were open when [`WindowToggled`] was told last.
    told: Vec<WindowAnchor>,
}

/// Windows have opened or closed, however many at once. Where one gives way to
/// another, that other one has opened.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowToggled {
    Opened,
    Closed,
}

pub struct WindowOrderPlugin;

impl Plugin for WindowOrderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WindowOrder>()
            .add_message::<WindowToggled>()
            .add_observer(anchor_service_window)
            .add_message::<PointerPress>()
            // at once: what was pressed may be built anew in the same frame
            .add_systems(
                PreUpdate,
                raise_by_press.after(PickingSystems::Last).run_if(raises),
            )
            .add_systems(PostUpdate, order_windows.before(UiSystems::Stack));
    }
}

/// A window the window service built takes its place in the order by its name.
/// One whose class stands on the screen (`standing`, `standing_popup` in
/// `class_layouts.tsv`, as the chat) belongs to the HUD and is no window of the
/// order: it gets no anchor, so it neither sounds when it opens or closes nor
/// comes to the front.
fn anchor_service_window(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    register: Res<WindowRegister>,
    mut commands: Commands,
) {
    let Ok(WindowRoot(id)) = roots.get(add.entity) else {
        return;
    };
    let standing = [layer::STANDING, layer::STANDING_POPUP];
    if standing.contains(&layer_of(register.class_of(*id))) {
        return;
    }
    commands
        .entity(add.entity)
        .insert(WindowAnchor::named(id.0));
}

impl WindowOrder {
    /// Take over which windows are open now, and which of them is the bag. What changes
    /// together may take two frames to do so, each window has its own systems: it is told
    /// once nothing changes any more.
    fn update(&mut self, now: &[WindowAnchor], bag: Option<WindowAnchor>) -> Option<WindowToggled> {
        let before = self.open.len();
        self.open.retain(|window| now.contains(window));
        let kept = self.open.len();
        for window in now {
            if self.open.contains(window) {
                continue;
            }
            // the bag lies behind the shop, the storage or the exchange it opens with
            let mut place = self.open.len();
            if bag == Some(*window) {
                place -= self.just_opened();
            }
            self.open.insert(place, *window);
        }
        if kept < before || kept < self.open.len() {
            return None;
        }
        let opened = self.open.iter().any(|window| !self.told.contains(window));
        let closed = self.told.iter().any(|window| !self.open.contains(window));
        self.told.clone_from(&self.open);
        if opened {
            Some(WindowToggled::Opened)
        } else if closed {
            Some(WindowToggled::Closed)
        } else {
            None
        }
    }

    /// How many of the foremost windows have opened since [`WindowToggled`] was told last.
    fn just_opened(&self) -> usize {
        let foremost = self.open.iter().rev();
        foremost
            .take_while(|window| !self.told.contains(window))
            .count()
    }

    pub(super) fn raise(&mut self, window: WindowAnchor) {
        if let Some(place) = self.open.iter().position(|open| *open == window) {
            self.open[place..].rotate_left(1);
        }
    }
}

/// A window that fades out has closed already, so its sound comes at once.
fn order_windows(
    mut order: ResMut<WindowOrder>,
    mut windows: Query<
        (
            &WindowAnchor,
            &Node,
            &Visibility,
            &mut ZIndex,
            Has<InventoryRoot>,
        ),
        Without<WindowClosing>,
    >,
    mut toggled: MessageWriter<WindowToggled>,
) {
    let mut open = Vec::new();
    let mut bag = None;
    for (window, node, visibility, _, is_bag) in &windows {
        if is_shown(node, visibility) {
            open.push(*window);
            bag = bag.or(is_bag.then_some(*window));
        }
    }
    toggled.write_batch(order.update(&open, bag));
    for (window, _, _, mut z, _) in &mut windows {
        if let Some(place) = order.open.iter().position(|open| open == window) {
            z.set_if_neq(ZIndex(place as i32));
        }
    }
}

fn raises(config: Option<Res<ClientConfig>>) -> bool {
    config.is_some_and(|config| config.hud.raise_on_click)
}

/// Reads the presses themselves and not an observer on the window: many a control keeps
/// its press from the window around it.
fn raise_by_press(
    mut presses: MessageReader<PointerPress>,
    parents: Query<&ChildOf>,
    windows: Query<&WindowAnchor>,
    mut order: ResMut<WindowOrder>,
) {
    let pressed = presses
        .read()
        .filter(|press| press.button == PointerButton::Primary)
        .filter_map(|press| {
            std::iter::once(press.entity)
                .chain(parents.iter_ancestors(press.entity))
                .find_map(|part| windows.get(part).ok())
        });
    // a press may reach through one window to another
    let place = |window: &&WindowAnchor| order.open.iter().position(|open| open == *window);
    if let Some(window) = pressed.max_by_key(place) {
        order.raise(*window);
    }
}

/// On the title bar of every window.
pub(super) fn raise_by_title_bar(
    press: On<PointerPress>,
    bars: Query<&ChromeDragTarget>,
    windows: Query<&WindowAnchor>,
    mut order: ResMut<WindowOrder>,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    let window = bars.get(press.entity).and_then(|bar| windows.get(bar.0));
    if let Ok(window) = window {
        order.raise(*window);
    }
}

#[cfg(test)]
mod test {
    use sro_ui::bind::{Bind, LayoutRef, WindowSpec};
    use sro_ui::command::WindowId;
    use sro_ui::windows::UiAppExt;

    use super::*;

    #[derive(Resource)]
    struct NoState;

    struct Chat;

    impl WindowSpec for Chat {
        const ID: WindowId = WindowId("chat");
        const LAYOUT: LayoutRef = LayoutRef::Class("CIFChatViewer");
        type Zustand = NoState;
        fn bind(_: &NoState, _: &mut Bind) {}
    }

    struct SystemMenu;

    impl WindowSpec for SystemMenu {
        const ID: WindowId = WindowId("system_menu");
        const LAYOUT: LayoutRef = LayoutRef::Class("CIFSystemWnd");
        type Zustand = NoState;
        fn bind(_: &NoState, _: &mut Bind) {}
    }

    /// The chat stands on the screen (`standing` in `class_layouts.tsv`), the
    /// system menu is a window (`system`): only the menu takes a place in the
    /// order.
    #[test]
    fn a_standing_window_is_no_window_of_the_order() {
        let mut app = App::new();
        app.add_plugins(WindowOrderPlugin)
            .insert_resource(NoState)
            .add_window::<Chat>()
            .add_window::<SystemMenu>();
        let anchored = |app: &mut App, id| {
            let root = app
                .world_mut()
                .spawn((WindowRoot(id), Node::default()))
                .id();
            app.world_mut().flush();
            app.world().get::<WindowAnchor>(root).is_some()
        };
        assert!(!anchored(&mut app, Chat::ID));
        assert!(anchored(&mut app, SystemMenu::ID));
    }

    #[test]
    fn a_window_opens_in_front_but_the_bag_behind_what_it_opens_with() {
        let [map, bag, shop] = [
            WindowAnchor::here(),
            WindowAnchor::here(),
            WindowAnchor::here(),
        ];
        let after = |frames: &[&[WindowAnchor]]| {
            let mut order = WindowOrder::default();
            order.update(&[map], None);
            order.update(&[map], None);
            for now in frames {
                order.update(now, now.contains(&bag).then_some(bag));
            }
            order
        };
        let with_shop = [map, bag, shop];
        assert_eq!(after(&[&[map, bag]]).open, [map, bag]);
        assert_eq!(after(&[&[map, shop, bag]]).open, with_shop);
        assert_eq!(after(&[&[map, shop], &with_shop]).open, with_shop);
        assert_eq!(after(&[&[map, bag], &with_shop]).open, with_shop);

        // the player takes the bag, and later opens the shop again
        let mut order = after(&[&with_shop, &with_shop]);
        order.raise(bag);
        assert_eq!(order.open, [map, shop, bag]);
        order.update(&with_shop, Some(bag));
        assert_eq!(order.open, [map, shop, bag]);
        order.update(&[map, bag], Some(bag));
        order.raise(shop);
        assert_eq!(order.open, [map, bag]);
        order.update(&with_shop, Some(bag));
        assert_eq!(order.open, with_shop);
    }

    /// A left press on any part of a window brings it to the front, unless
    /// `hud.raise_on_click` is off.
    #[test]
    fn a_press_anywhere_in_a_window_brings_it_to_the_front() {
        use bevy::camera::NormalizedRenderTarget;
        use bevy::picking::backend::HitData;
        use bevy::picking::pointer::{Location, PointerId};

        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../config.example");
        let raised = |on: bool, button: PointerButton| {
            let mut config = ClientConfig::from_file(path).expect("the example loads");
            config.hud.raise_on_click = on;
            let mut app = App::new();
            app.add_plugins(WindowOrderPlugin).insert_resource(config);
            let [behind, front] = [WindowAnchor::here(), WindowAnchor::here()];
            let world = app.world_mut();
            let root = world.spawn((behind, Node::default())).id();
            let plate = world.spawn((Node::default(), ChildOf(root))).id();
            let entity = world.spawn((Node::default(), ChildOf(plate))).id();
            world.spawn((front, Node::default()));
            app.update();
            app.world_mut().resource_mut::<WindowOrder>().raise(front);
            let somewhere = Location {
                target: NormalizedRenderTarget::None {
                    width: 1,
                    height: 1,
                },
                position: Vec2::ZERO,
            };
            app.world_mut().write_message(PointerPress {
                entity,
                pointer: Pointer::new(PointerId::Mouse, somewhere),
                button,
                hit: HitData::new(entity, 0.0, None, None),
                count: 1,
            });
            app.update();
            app.world().resource::<WindowOrder>().open.last() == Some(&behind)
        };
        assert!(raised(true, PointerButton::Primary));
        assert!(!raised(true, PointerButton::Secondary));
        assert!(!raised(false, PointerButton::Primary));
    }

    #[test]
    fn a_window_built_anew_has_not_opened() {
        let mut app = App::new();
        app.add_plugins(WindowOrderPlugin);
        let toggled = |app: &mut App| {
            app.update();
            app.update();
            let mut messages = app.world_mut().resource_mut::<Messages<WindowToggled>>();
            messages.drain().collect::<Vec<_>>()
        };
        let show = |app: &mut App, window: Entity, display| {
            app.world_mut().get_mut::<Node>(window).unwrap().display = display;
        };
        let shop = WindowAnchor::here();
        let bag = app
            .world_mut()
            .spawn((WindowAnchor::here(), Node::default()))
            .id();
        show(&mut app, bag, Display::None);
        assert_eq!(toggled(&mut app), []);

        // a shop and the bag beside it are one opening
        let built = app.world_mut().spawn((shop, Node::default())).id();
        app.update();
        show(&mut app, bag, Display::Flex);
        assert_eq!(toggled(&mut app), [WindowToggled::Opened]);

        app.world_mut().despawn(built);
        let built = app.world_mut().spawn((shop, Node::default())).id();
        assert_eq!(toggled(&mut app), []);

        app.world_mut().despawn(built);
        assert_eq!(toggled(&mut app), [WindowToggled::Closed]);

        // one gives way to another
        show(&mut app, bag, Display::None);
        app.update();
        app.world_mut().spawn((shop, Node::default()));
        assert_eq!(toggled(&mut app), [WindowToggled::Opened]);
    }
}
