//! The numbers of a list's pages, four at a time, the original's `CNIFPageManager`
//! `[F OpenVSRO, e404152d5: CNIFPageManager::InitializePageButtons, ::OnPrevGroupClicked]`.
//!
//! The window that has the strip writes [`PageStrip`] and observes [`TurnTo`].

use std::ops::Range;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::ui_v2::style::ImageButtonStyle;

/// The size of the control in the layouts, without the brackets and the arrows beside it.
const SIZE: (f32, f32) = (91.0, 17.0);
const GROUP: u8 = 4;
const NUMBER_WIDTH: f32 = 20.0;
const BRACKET_WIDTH: f32 = 4.0;
const ARROW: (f32, f32) = (36.0, 12.0);
/// Between a bracket and the arrow beside it.
const ARROW_GAP: f32 = 13.0;
const PREVIOUS_ART: &str = "media://interface/mall/mall_page_prev.ddj";
const NEXT_ART: &str = "media://interface/mall/mall_page_next.ddj";
/// The page that shows, and the one under the pointer.
const LIT: Color = Color::srgb_u8(0xFF, 0x99, 0x51);

pub struct PageStripPlugin;

impl Plugin for PageStripPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (draw_strips, tint_numbers).run_if(super::hud_scenes),
        );
    }
}

/// Without pages the strip is empty.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct PageStrip {
    pub pages: u8,
    /// The page that shows, from 0.
    pub page: u8,
}

/// The player picked a page of this strip.
#[derive(EntityEvent)]
pub struct TurnTo {
    pub entity: Entity,
    pub page: u8,
}

#[derive(Component)]
struct LeadsTo {
    strip: Entity,
    page: u8,
}

/// The pages whose numbers stand in the strip, and where its arrows lead.
fn group(strip: &PageStrip) -> (Range<u8>, Option<u8>, Option<u8>) {
    let first = strip.page / GROUP * GROUP;
    let end = strip.pages.min(first.saturating_add(GROUP));
    let after = (end < strip.pages).then_some(end);
    (first..end, first.checked_sub(1), after)
}

fn draw_strips(
    strips: Query<(Entity, &PageStrip), Changed<PageStrip>>,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    mut commands: Commands,
) {
    let font = TextFont {
        font: fonts.two.clone().into(),
        font_size: FontSize::Px(text_px(font_index_px(0), hud_scale())),
        ..default()
    };
    let (width, height) = SIZE;
    for (strip, shown) in &strips {
        commands.entity(strip).despawn_children();
        if shown.pages == 0 {
            continue;
        }
        let (pages, before, after) = group(shown);
        commands.entity(strip).with_children(|parent| {
            for (x, bracket) in [(-BRACKET_WIDTH, "["), (width, "]")] {
                parent
                    .spawn((cell((x, 0.0, BRACKET_WIDTH, height)), Pickable::IGNORE))
                    .with_child(words(bracket, &font, Color::WHITE));
            }
            let indent = (width - NUMBER_WIDTH * f32::from(GROUP)) / 2.0;
            for (place, page) in pages.enumerate() {
                let x = indent + NUMBER_WIDTH * place as f32;
                let mut number = parent.spawn(cell((x, 0.0, NUMBER_WIDTH, height)));
                let shows = page == shown.page;
                if !shows {
                    number
                        .insert((LeadsTo { strip, page }, Button, Hovered::default()))
                        .observe(turn);
                }
                let color = if shows { LIT } else { Color::WHITE };
                let text = (u16::from(page) + 1).to_string();
                number.with_child(words(&text, &font, color));
            }
            let (arrow_width, arrow_height) = ARROW;
            let beside = BRACKET_WIDTH + ARROW_GAP;
            let y = (height - arrow_height) / 2.0;
            for (to, art, x) in [
                (before, PREVIOUS_ART, -beside - arrow_width),
                (after, NEXT_ART, width + beside),
            ] {
                let Some(page) = to else {
                    continue;
                };
                let image = asset_server.load(art);
                let mut arrow = parent.spawn((
                    LeadsTo { strip, page },
                    plate_node((x, y, arrow_width, arrow_height)),
                    ImageNode::new(image.clone()),
                    Button,
                    Hovered::default(),
                ));
                if let Some(faces) = ImageButtonStyle::from_base(&asset_server, art, image) {
                    arrow.insert(faces);
                }
                arrow.observe(turn);
            }
        });
    }
}

/// The place of a number or a bracket.
fn cell(rect: (f32, f32, f32, f32)) -> Node {
    Node {
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..plate_node(rect)
    }
}

fn words(text: &str, font: &TextFont, color: Color) -> impl Bundle {
    let layout = TextLayout::no_wrap();
    let (text, font) = (Text::new(text), font.clone());
    (text, font, TextColor(color), layout, Pickable::IGNORE)
}

fn turn(activate: On<Activate>, buttons: Query<&LeadsTo>, mut commands: Commands) {
    if let Ok(&LeadsTo { strip, page }) = buttons.get(activate.entity) {
        commands.trigger(TurnTo {
            entity: strip,
            page,
        });
    }
}

fn tint_numbers(
    numbers: Query<(&Hovered, &Children), (With<LeadsTo>, Changed<Hovered>)>,
    mut texts: Query<&mut TextColor>,
) {
    for (hovered, children) in &numbers {
        for text in children.iter() {
            if let Ok(mut color) = texts.get_mut(text) {
                color.0 = if hovered.get() { LIT } else { Color::WHITE };
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::message_box::testing::box_app;

    #[test]
    fn a_strip_shows_four_pages_and_leads_to_the_others() {
        let of = |pages, page| group(&PageStrip { pages, page });
        assert_eq!(of(3, 1), (0..3, None, None));
        assert_eq!(of(10, 0), (0..4, None, Some(4)));
        assert_eq!(of(10, 5), (4..8, Some(3), Some(8)));
        assert_eq!(of(10, 9), (8..10, Some(7), None));
        assert_eq!(of(u8::MAX, 254), (252..255, Some(251), None));
    }

    #[derive(Resource, Default)]
    struct Turned(Vec<u8>);

    #[test]
    fn a_click_on_a_number_turns_to_its_page() {
        let mut app = box_app();
        app.init_resource::<Turned>()
            .add_systems(Update, draw_strips);
        let shown = PageStrip { pages: 6, page: 1 };
        app.world_mut()
            .spawn(shown)
            .observe(|to: On<TurnTo>, mut turned: ResMut<Turned>| turned.0.push(to.page));
        app.update();
        let world = app.world_mut();
        let mut buttons = world.query_filtered::<Entity, With<LeadsTo>>();
        for entity in buttons.iter(world).collect::<Vec<_>>() {
            world.trigger(Activate { entity });
        }
        world.flush();
        let turned = &mut world.resource_mut::<Turned>().0;
        turned.sort_unstable();
        // the other three of its group, and the arrow to the next
        assert_eq!(*turned, [0, 2, 3, 4]);
    }
}
