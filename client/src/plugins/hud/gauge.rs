//! The gauge recipe lives in [`sro_ui::gauge`], which `spawn_node` builds
//! every `CIFGauge` of a layout with; here is its scene for the windows
//! built as scenes.

use bevy::prelude::*;
pub use sro_ui::gauge::{
    anchor_edges, gauge_art_node, gauge_crop_node, gauge_fill_width, GaugeAnchor, GAUGE_ANCHOR,
};

/// The art node of a gauge built by [`gauge`], so a site that repaints its art
/// (the target window swaps monster/NPC bars) can reach the `ImageNode`
/// without owning the recipe's node layout.
#[derive(Component, Default, Clone)]
pub struct GaugeArt;

/// The gauge as a BSN scene, for the `bsn!`-built windows: the returned scene's
/// root **is** the crop node, so a site adds its own fill marker next to it
/// (`MiniInfoHpFill gauge(..)`), exactly the way `label()` is used.
pub fn gauge(art: Handle<Image>, width: f32, height: f32) -> impl Scene {
    let (left, right) = anchor_edges();
    let fill = gauge_fill_width(1.0, width);
    bsn! {
        Node {
            position_type: PositionType::Absolute,
            left: {left},
            right: {right},
            top: px(0.0),
            width: {fill},
            height: px(height),
            overflow: {Overflow::clip()},
        }
        Pickable::IGNORE
        Children [
            GaugeArt
            ImageNode { image: {art}, image_mode: NodeImageMode::Stretch }
            Node {
                position_type: PositionType::Absolute,
                left: {left},
                right: {right},
                top: px(0.0),
                width: px(width),
                height: px(height),
            }
            Pickable::IGNORE
    ]
    }
}
