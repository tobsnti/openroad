//! How the one tooltip (`sro_ui::tooltip`) looks in this client: its layer,
//! font and text colour. The tooltip itself is `sro_ui`'s.

use bevy::prelude::*;
use sro_ui::tooltip::{TooltipLook, TooltipPlugin};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::hud::layer;
use crate::plugins::textdata::Tables;

/// The parchment tone of the options' labels, which the tooltip took over
/// from the options' help line.
const TEXT_COLOR: Color = Color::srgb(1.0, 0.965, 0.827);

pub struct TooltipLookPlugin;

impl Plugin for TooltipLookPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(TooltipPlugin::<Tables>::default())
            .insert_resource(TooltipLook {
                font: TextFont::default(),
                color: TEXT_COLOR,
                layer: layer::HELP,
            })
            .add_systems(Update, use_the_ui_font.run_if(resource_added::<FontAssets>));
    }
}

fn use_the_ui_font(fonts: Res<FontAssets>, mut look: ResMut<TooltipLook>) {
    look.font = TextFont {
        font: fonts.two.clone().into(),
        font_size: FontSize::Px(font_index_px(0)),
        ..default()
    };
}

#[cfg(test)]
mod tests {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::backend::HitData;
    use bevy::picking::pointer::{Location, PointerId};
    use sro_ui::tooltip::{Tooltip, TooltipSource};

    use super::*;
    use crate::plugins::hud::window_smoke::layout_app;

    /// The size of the bubble of a control that reads `text`, and of the text in it.
    fn bubble_of(text: &str) -> [Vec2; 2] {
        let (mut app, _) = layout_app(UVec2::new(1440, 900));
        app.init_resource::<Tables>()
            .add_plugins(TooltipPlugin::<Tables>::default());
        let source = TooltipSource(Tooltip::plain(text));
        let control = app.world_mut().spawn((Node::default(), source)).id();
        let target = NormalizedRenderTarget::None {
            width: 1440,
            height: 900,
        };
        let at = Location {
            target,
            position: Vec2::ZERO,
        };
        app.world_mut().trigger(PointerOver {
            entity: control,
            pointer: Pointer::new(PointerId::Mouse, at),
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
        });
        app.update();
        let mut lines = app
            .world_mut()
            .query::<(&ComputedNode, &ChildOf, &TextFont)>();
        let (line, bubble, _) = lines.single(app.world()).unwrap();
        let bubble = app.world().get::<ComputedNode>(bubble.parent()).unwrap();
        [bubble.size(), line.size()]
    }

    /// The frame is drawn around the bubble, so the bubble holds every line of its text.
    #[test]
    fn a_bubble_is_as_high_as_its_text() {
        let word = "colour ";
        let [one, two] = [word.repeat(5), word.repeat(15)].map(|text| bubble_of(&text));
        assert!(
            two[1].y > 1.5 * one[1].y,
            "more than one line: {two:?} {one:?}"
        );
        assert!(two[0].x <= 400.0, "{two:?}");
        for [bubble, line] in [one, two] {
            assert_eq!(bubble, line + 12.0, "six pixels on each side");
        }
    }
}
