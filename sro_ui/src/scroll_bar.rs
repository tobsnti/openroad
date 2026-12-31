//! A list that scrolls, and its bar, a `CIFVerticalScroll` with the parts of
//! `resinfo/ifverticalscroll.txt`.
//!
//! The `Rect` of a bar is the way of the upper edge of its thumb. So its track is longer by the
//! thumb, and its arrows are above and below that
//! [F OpenVSRO, e404152d5: `CIFVerticalScroll::DrawPrimaryTexture`, `Initialize`].

use bevy::input::mouse::{MouseScrollPixelsPerLine, MouseScrollUnit, MouseWheel};
use bevy::picking::events::PointerScroll;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{ComputedNode, ScrollPosition};
use bevy::ui_widgets::{Activate, Button};

use crate::node::abs_node;
use crate::screen::UiScreen;
use crate::skin::ImageButtonStyle;

pub struct ScrollBarPlugin;

impl Plugin for ScrollBarPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, place_scroll_thumbs);
    }
}

const TRACK_DDJ: &str = "media://interface/ifcommon/com_scroll_bar.ddj";
const THUMB_DDJ: &str = "media://interface/ifcommon/com_scroll_button.ddj";
const UP_DDJ: &str = "media://interface/chattingwnd/chat_arrow_up.ddj";
const DOWN_DDJ: &str = "media://interface/chattingwnd/chat_arrow_down.ddj";

/// How high an arrow and the thumb are.
const PIECE: f32 = 16.0;

/// The thumb of the bar of `list`. It lies on the track.
#[derive(Component)]
struct ScrollThumb {
    list: Entity,
}

/// What scrolls: a node with its place in what does not fit.
pub type Lists<'w, 's> = Query<'w, 's, (&'static mut ScrollPosition, &'static ComputedNode)>;

/// How far down a list goes.
fn depth(list: &ComputedNode) -> f32 {
    ((list.content_size().y - list.size().y) * list.inverse_scale_factor()).max(0.0)
}

fn scroll(lists: &mut Lists, list: Entity, by: f32) {
    if let Ok((mut position, node)) = lists.get_mut(list) {
        position.y = (position.y + by).clamp(0.0, depth(node));
    }
}

/// How far down a list goes when the wheel tells `y`: `step` for each notch. A trackpad and the
/// Magic Mouse of a Mac tell pixels of the screen instead, and the list goes with the fingers.
pub fn wheel_way(unit: MouseScrollUnit, y: f32, step: f32, list: &ComputedNode) -> f32 {
    let one = match unit {
        MouseScrollUnit::Line => step,
        MouseScrollUnit::Pixel => list.inverse_scale_factor(),
    };
    -y * one
}

/// The notches the wheel has turned, for what does not move by pixels.
pub fn notches(wheel: &MouseWheel, pixels_per_line: MouseScrollPixelsPerLine) -> f32 {
    match wheel.unit {
        MouseScrollUnit::Line => wheel.y,
        MouseScrollUnit::Pixel => wheel.y / pixels_per_line,
    }
}

/// The wheel moves the list under the pointer, see [`wheel_way`].
pub fn turn_wheel(wheel: &mut On<PointerScroll>, lists: &mut Lists, step: f32) {
    let Ok((_, list)) = lists.get(wheel.entity) else {
        return;
    };
    let way = wheel_way(wheel.unit, wheel.y, step, list);
    scroll(lists, wheel.entity, way);
    wheel.propagate(false);
}

/// Spawns a list at `place` that scrolls, and its bar with the `Rect` `bar`. A notch of the
/// wheel and a press of an arrow move it by `step`.
pub fn spawn_scroll_list<'a>(
    window: &'a mut ChildSpawnerCommands<'_>,
    asset_server: &AssetServer,
    place: (f32, f32, f32, f32),
    bar: (f32, f32, f32, f32),
    step: f32,
    s: f32,
) -> EntityCommands<'a> {
    let node = Node {
        overflow: Overflow::scroll_y(),
        ..abs_node(place, s)
    };
    let list = window
        .spawn((node, ScrollPosition::default(), Hovered::default()))
        .observe(move |mut wheel: On<PointerScroll>, mut lists: Lists| {
            turn_wheel(&mut wheel, &mut lists, step * s);
        })
        .id();
    spawn_scroll_bar(window, asset_server, bar, list, step, s);
    window.commands_mut().entity(list)
}

fn spawn_scroll_bar(
    window: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    (x, y, w, h): (f32, f32, f32, f32),
    list: Entity,
    step: f32,
    s: f32,
) {
    let art = |path: &'static str| ImageNode {
        image: asset_server.load(path),
        image_mode: NodeImageMode::Stretch,
        ..default()
    };
    let h = h + PIECE;
    for (path, top, by) in [(UP_DDJ, y - PIECE, -step), (DOWN_DDJ, y + h, step)] {
        let image = art(path);
        let style = ImageButtonStyle::from_base(asset_server, path, image.image.clone());
        let place = abs_node((x, top, w, PIECE), s);
        let mut arrow = window.spawn((Button, Hovered::default(), place, image));
        arrow.observe(move |_: On<Activate>, mut lists: Lists| scroll(&mut lists, list, by * s));
        if let Some(style) = style {
            arrow.insert(style);
        }
    }
    let track = (abs_node((x, y, w, h), s), art(TRACK_DDJ), Pickable::IGNORE);
    window.spawn(track).with_children(|track| {
        let place = abs_node((0.0, 0.0, w, PIECE), s);
        track
            .spawn((ScrollThumb { list }, place, art(THUMB_DDJ)))
            .observe(on_drag);
    });
}

/// How far the thumb goes on its track.
fn travel(track: &ComputedNode, thumb: &ComputedNode) -> f32 {
    ((track.size().y - thumb.size().y) * track.inverse_scale_factor()).max(0.0)
}

fn on_drag(
    drag: On<PointerDrag>,
    thumbs: Query<(&ScrollThumb, &ChildOf)>,
    nodes: Query<&ComputedNode>,
    mut lists: Lists,
    screen: UiScreen,
) {
    let Ok((thumb, track)) = thumbs.get(drag.entity) else {
        return;
    };
    let Ok([track, node]) = nodes.get_many([track.parent(), drag.entity]) else {
        return;
    };
    let whole = lists.get(thumb.list).map_or(0.0, |(_, list)| depth(list));
    let by = screen.ui(drag.delta).y / travel(track, node).max(1.0) * whole;
    scroll(&mut lists, thumb.list, by);
}

/// Shows by the thumbs where the lists are.
fn place_scroll_thumbs(
    lists: Query<(&ScrollPosition, &ComputedNode)>,
    nodes: Query<&ComputedNode>,
    mut thumbs: Query<(Entity, &ScrollThumb, &ChildOf, &mut Node)>,
) {
    for (entity, thumb, track, mut place) in &mut thumbs {
        let Ok((position, list)) = lists.get(thumb.list) else {
            continue;
        };
        let Ok([track, node]) = nodes.get_many([track.parent(), entity]) else {
            continue;
        };
        let share = position.y / depth(list).max(1.0);
        let top = Val::Px(travel(track, node) * share.clamp(0.0, 1.0));
        if place.top != top {
            place.top = top;
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::build::test::ui_app;
    use bevy::camera::NormalizedRenderTarget;
    use bevy::input::touch::TouchPhase;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::Pointer;
    use bevy::picking::pointer::{Location, PointerId};

    /// A list that is 100 px high and has 180 px in it.
    fn app_with_a_list() -> (App, Entity) {
        let mut app = ui_app();
        app.add_plugins(ScrollBarPlugin);
        let assets = app.world().resource::<AssetServer>().clone();
        let window = app.world_mut().spawn(Node::default()).id();
        let mut list = window;
        let mut commands = app.world_mut().commands();
        commands.entity(window).with_children(|window| {
            let (place, bar) = ((0.0, 0.0, 50.0, 100.0), (50.0, 16.0, 16.0, 50.0));
            list = spawn_scroll_list(window, &assets, place, bar, 23.0, 1.0)
                .with_child(abs_node((0.0, 0.0, 50.0, 180.0), 1.0))
                .id();
        });
        app.world_mut().flush();
        app.update();
        (app, list)
    }

    #[test]
    fn a_trackpad_moves_the_list_as_far_as_the_fingers() {
        let (mut app, list) = app_with_a_list();
        let target = NormalizedRenderTarget::None {
            width: 1,
            height: 1,
        };
        let position = Vec2::ZERO;
        let pointer = Pointer::new(PointerId::Mouse, Location { target, position });
        let hit = HitData::new(list, 0.0, None, None);
        for (unit, y, position) in [
            (MouseScrollUnit::Line, -1.0, 23.0),
            (MouseScrollUnit::Pixel, -4.0, 27.0),
            (MouseScrollUnit::Pixel, 7.0, 20.0),
        ] {
            app.world_mut().trigger(PointerScroll {
                entity: list,
                pointer: pointer.clone(),
                unit,
                x: 0.0,
                y,
                hit: hit.clone(),
                phase: TouchPhase::Moved,
            });
            app.update();
            let world = app.world();
            assert_eq!(world.get::<ScrollPosition>(list).unwrap().y, position);
        }
    }

    #[test]
    fn the_arrows_move_the_list_as_far_as_it_goes() {
        let (mut app, list) = app_with_a_list();
        let world = app.world_mut();
        let mut arrows = world.query_filtered::<(Entity, &Node), With<Button>>();
        let mut arrow = |top| {
            let mut arrows = arrows.iter(world);
            arrows.find(|(_, node)| node.top == Val::Px(top)).unwrap().0
        };
        let (up, down) = (arrow(0.0), arrow(82.0));
        for (arrow, position, thumb) in [
            (down, 23.0, 14.375),
            (down, 46.0, 28.75),
            (down, 69.0, 43.125),
            (down, 80.0, 50.0),
            (up, 57.0, 35.625),
        ] {
            app.world_mut().trigger(Activate { entity: arrow });
            app.update();
            let world = app.world_mut();
            assert_eq!(world.get::<ScrollPosition>(list).unwrap().y, position);
            let mut thumbs = world.query_filtered::<&Node, With<ScrollThumb>>();
            assert_eq!(thumbs.single(world).unwrap().top, Val::Px(thumb));
        }
    }
}
