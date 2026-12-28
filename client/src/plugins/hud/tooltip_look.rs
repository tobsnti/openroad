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
