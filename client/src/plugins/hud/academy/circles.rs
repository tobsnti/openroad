//! The circles of a box, of which the player fills one.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::plugins::hud::modal_dialog::{Area, BoxBuilder};

const EMPTY_DDJ: &str = "media://interface/ifcommon/com_radiobutton_off.ddj";
const FILLED_DDJ: &str = "media://interface/ifcommon/com_radiobutton_on.ddj";

/// On the box: the value of the circle that is filled.
#[derive(Component)]
pub struct Picked(pub u8);

/// On a circle: what it stands for.
#[derive(Component)]
pub struct Circle(pub u8);

/// Puts the circle for `value` on the plate of a box.
pub fn spawn_circle<'a>(
    plate: &'a mut ChildSpawnerCommands,
    boxes: &BoxBuilder,
    at: Area,
    value: u8,
) -> EntityCommands<'a> {
    let mut circle = plate.spawn((Circle(value), boxes.art(at, EMPTY_DDJ)));
    circle
        .insert((Button, Hovered::default(), Pickable::default()))
        .observe(on_circle);
    circle
}

/// One box is open at a time.
fn on_circle(press: On<Activate>, circles: Query<&Circle>, mut boxes: Query<&mut Picked>) {
    if let (Ok(circle), Ok(mut picked)) = (circles.get(press.entity), boxes.single_mut()) {
        picked.0 = circle.0;
    }
}

/// Fills the circle that the player has picked.
pub fn mark_circle(
    boxes: Query<&Picked, Changed<Picked>>,
    mut circles: Query<(&Circle, &mut ImageNode)>,
    asset_server: Res<AssetServer>,
) {
    let Ok(picked) = boxes.single() else {
        return;
    };
    for (circle, mut art) in &mut circles {
        let is_picked = circle.0 == picked.0;
        art.image = asset_server.load(if is_picked { FILLED_DDJ } else { EMPTY_DDJ });
    }
}
