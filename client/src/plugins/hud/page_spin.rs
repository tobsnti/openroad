//! The page of a list between two arrows, the original's `CIFSpinButtonCtrl`
//! `[F OpenVSRO, e404152d5]`.
//!
//! A window puts [`PageSpin`] on the control, and fills its list with the page that stands
//! there: the arrows turn it.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::assets::FontAssets;
use crate::plugins::hud::modal_dialog::{plate_node, Area};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::ui_v2::style::ImageButtonStyle;

const ARROW: f32 = 16.0;
const LEFT_ART: &str = "media://interface/ifcommon/com_left_arrow.ddj";
const RIGHT_ART: &str = "media://interface/ifcommon/com_right_arrow.ddj";
/// Between the arrows.
const NUMBER: Area = (16.0, 2.0, 18.0, 12.0);

pub struct PageSpinPlugin;

impl Plugin for PageSpinPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, draw_spins.run_if(super::hud_scenes));
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PageSpin {
    pub pages: u8,
    /// The page that shows, from 0.
    pub page: u8,
}

/// Turns `spin` to the page `to`.
#[derive(Component)]
struct Arrow {
    spin: Entity,
    to: u8,
}

fn draw_spins(
    spins: Query<(Entity, &PageSpin), Changed<PageSpin>>,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    mut commands: Commands,
) {
    let font = TextFont {
        font: fonts.two.clone().into(),
        font_size: FontSize::Px(text_px(8.0, hud_scale())),
        ..default()
    };
    for (spin, &PageSpin { pages, page }) in &spins {
        let last = pages.saturating_sub(1);
        commands.entity(spin).despawn_children();
        commands.entity(spin).with_children(|parent| {
            for (x, art, to) in [
                (0.0, LEFT_ART, page.saturating_sub(1)),
                (NUMBER.0 + NUMBER.2, RIGHT_ART, last.min(page + 1)),
            ] {
                let image = asset_server.load(art);
                let mut arrow = parent.spawn((
                    Arrow { spin, to },
                    plate_node((x, 0.0, ARROW, ARROW)),
                    ImageNode::new(image.clone()),
                    Button,
                    Hovered::default(),
                ));
                if let Some(faces) = ImageButtonStyle::from_base(&asset_server, art, image) {
                    arrow.insert(faces);
                }
                arrow.observe(turn);
            }
            parent.spawn((
                Text::new((page + 1).to_string()),
                font.clone(),
                TextLayout::justify(Justify::Center),
                plate_node(NUMBER),
                Pickable::IGNORE,
            ));
        });
    }
}

fn turn(press: On<Activate>, arrows: Query<&Arrow>, mut spins: Query<&mut PageSpin>) {
    let Ok(&Arrow { spin, to }) = arrows.get(press.entity) else {
        return;
    };
    if let Ok(mut spin) = spins.get_mut(spin) {
        let turned = PageSpin { page: to, ..*spin };
        spin.set_if_neq(turned);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::message_box::testing::box_app;

    #[test]
    fn the_arrows_turn_the_page_as_far_as_there_are_pages() {
        let mut app = box_app();
        app.add_systems(Update, draw_spins);
        let spin = app.world_mut().spawn(PageSpin { pages: 3, page: 1 }).id();
        app.update();
        let mut press = |right: bool| {
            let world = app.world_mut();
            let mut arrows = world.query_filtered::<Entity, With<Arrow>>();
            let arrows: Vec<_> = arrows.iter(world).collect();
            let children = world.get::<Children>(spin).unwrap().iter();
            let mut arrows = children.filter(|child| arrows.contains(child));
            let entity = arrows.nth(usize::from(right)).unwrap();
            world.trigger(Activate { entity });
            app.update();
            app.world().get::<PageSpin>(spin).unwrap().page
        };
        let pages = [true, true, false, false, false].map(&mut press);
        assert_eq!(pages, [2, 2, 1, 0, 0]);
    }
}
