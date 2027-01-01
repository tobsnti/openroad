//! The one `CIFGauge` recipe (KONZEPT/06 §6.2.2 group 7, PLAN M3.2d "Anzeige"):
//! `spawn_node` builds every gauge of the data with it, and a window only sets
//! [`Gauge`].
//!
//! **Idea.** A vanilla `CIFGauge` with `Style=0` draws its art at 1:1
//! texel-to-pixel scale and expresses "fill" by *cropping* along X — it never
//! resizes the bitmap. `docs/re/ui/hp-mp-gauge-widget.md` §3b/§3c proves this
//! from PK2 pixels alone: `delete_time_gauge.ddj` (280x8) carries 7 bands of
//! exactly 40 texels and its overlay's 6 engraved ticks sit pixel-exactly on
//! those band boundaries, an alignment only a 1:1 draw survives. Corpus-wide,
//! 33 of 59 de-duplicated `CIFGauge` arts equal their rect's exact pixel size
//! and 17 more declare `w=h=0` (sized from the texture).
//!
//! So a gauge is **three** nodes, not two, and the middle one is the whole
//! point (#630):
//!
//! ```text
//! track  authored rect, Overflow::clip()   <- never moves
//!  crop  plain Node, width = fill px, clip <- the ONLY node the fill drives
//!   art  ImageNode at the art's native px  <- never resized, so never squashed
//! ```
//!
//! Writing the percentage onto the `ImageNode` instead (what four of our seven
//! gauges did) stretches the bitmap: `bar.ddj`'s 1-texel rounded corners then
//! ride the fill front at every HP value, and `ub_sp_bar`'s 2-px border columns
//! travel inward as SP drains.

use bevy::prelude::*;

/// Edge the fill grows from. `[S]` — settled, but behind one name so a future
/// screenshot flips every site in a single edit: the gold->red ramp runs left
/// to right and `HAlign=2` appears on **no** `CIFGauge` in the corpus, so the
/// crop is left-anchored (`docs/re/ui/hp-mp-gauge-widget.md` §3c).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GaugeAnchor {
    Left,
    Right,
}

/// The anchor every gauge uses. One constant, four call sites.
pub const GAUGE_ANCHOR: GaugeAnchor = GaugeAnchor::Left;

/// Fill width in *whole pixels* for `fraction` of a `track_w`-px-wide gauge.
///
/// Rounding is a **choice, not a finding**: static data cannot say whether the
/// original floors, rounds or ceils `f * rect.w` (`hp-mp-gauge-widget.md` §7
/// leaves it `[U]`). We round, so a gauge reads full at 99.6 % and empty only
/// at true zero, and we do it in one place so all sites agree.
pub fn gauge_fill_width(fraction: f32, track_w: f32) -> Val {
    Val::Px((fraction.clamp(0.0, 1.0) * track_w).round())
}

/// `(left, right)` for the anchored edge — one of the two is `Val::Auto`.
pub fn anchor_edges() -> (Val, Val) {
    match GAUGE_ANCHOR {
        GaugeAnchor::Left => (Val::Px(0.0), Val::Auto),
        GaugeAnchor::Right => (Val::Auto, Val::Px(0.0)),
    }
}

/// Middle node: carries the fill width, clips the art. Sized in px (not
/// percent) because the crop is a texel count, and `gauge_fill_width` is where
/// that count is rounded.
pub fn gauge_crop_node(width: Val, height: f32) -> Node {
    let (left, right) = anchor_edges();
    Node {
        position_type: PositionType::Absolute,
        left,
        right,
        top: Val::Px(0.0),
        width,
        height: Val::Px(height),
        overflow: Overflow::clip(),
        ..default()
    }
}

/// Inner node: the art at its native size, absolutely placed at the crop's
/// anchored edge so cropping moves the *window*, never the bitmap.
pub fn gauge_art_node(width: f32, height: f32) -> Node {
    let (left, right) = anchor_edges();
    Node {
        position_type: PositionType::Absolute,
        left,
        right,
        top: Val::Px(0.0),
        width: Val::Px(width),
        height: Val::Px(height),
        ..default()
    }
}

/// How full a gauge is, from 0 to 1. The window sets it (the binding will,
/// M3.3); a gauge nobody fills stays full, as the image was drawn before.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Gauge(pub f32);

/// The crop and the art node of a gauge, and the size of its track in
/// pixels once it is known. A zero `Rect` extent (17 of the 57 gauges with
/// art) takes its size from the art.
#[derive(Component)]
pub struct GaugeParts {
    crop: Entity,
    art: Entity,
    image: Handle<Image>,
    art_sized: bool,
    scale: f32,
    track: Option<Vec2>,
}

impl GaugeParts {
    /// The node whose width is the share.
    pub fn crop(&self) -> Entity {
        self.crop
    }
}

/// The crop and the art of the gauge `entity`, whose image is `image`.
pub(crate) fn insert_gauge(
    entity: &mut EntityCommands,
    image: Handle<Image>,
    art_sized: bool,
    scale: f32,
) {
    let mut art = Entity::PLACEHOLDER;
    let mut crop = Entity::PLACEHOLDER;
    entity.with_children(|track| {
        let mut node = track.spawn((gauge_crop_node(Val::Px(0.0), 0.0), Pickable::IGNORE));
        node.with_children(|inner| {
            let image = ImageNode {
                image: image.clone(),
                image_mode: NodeImageMode::Stretch,
                ..default()
            };
            art = inner
                .spawn((gauge_art_node(0.0, 0.0), image, Pickable::IGNORE))
                .id();
        });
        crop = node.id();
    });
    entity.insert((
        Gauge(1.0),
        GaugeParts {
            crop,
            art,
            image,
            art_sized,
            scale,
            track: None,
        },
    ));
}

pub(crate) fn fill_gauges(
    images: Res<Assets<Image>>,
    mut gauges: Query<(Entity, Ref<Gauge>, &mut GaugeParts)>,
    mut nodes: Query<&mut Node>,
) {
    for (entity, gauge, mut parts) in &mut gauges {
        let known = parts.track;
        let track = match known {
            Some(_) if !gauge.is_changed() => continue,
            Some(track) => track,
            None => {
                let Ok(mut node) = nodes.get_mut(entity) else {
                    continue;
                };
                let track = if parts.art_sized {
                    let Some(image) = images.get(&parts.image) else {
                        continue;
                    };
                    let size = image.size_f32() * parts.scale;
                    (node.width, node.height) = (Val::Px(size.x), Val::Px(size.y));
                    size
                } else {
                    let (Val::Px(w), Val::Px(h)) = (node.width, node.height) else {
                        continue;
                    };
                    Vec2::new(w, h)
                };
                if let Ok(mut art) = nodes.get_mut(parts.art) {
                    *art = gauge_art_node(track.x, track.y);
                }
                parts.track = Some(track);
                track
            }
        };
        if let Ok(mut crop) = nodes.get_mut(parts.crop) {
            *crop = gauge_crop_node(gauge_fill_width(gauge.0, track.x), track.y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PLAN M3.2d "Wert": a layout's gauge, built by `spawn_node`, shows the
    /// share the window sets by the width of its crop, the art staying as
    /// wide as the track. The art is 124x12; one gauge has that rect, the
    /// other takes its size from the art.
    #[test]
    fn a_layout_gauge_shows_its_share() {
        use sro_layout::preprocess::Defines;
        use sro_layout::tree::read_resinfo;

        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .add_plugins(crate::layout::HudLayoutPlugin);
        let text = "Interface Text\nSection = Create,\"0,0,300,40\",\"0\"\n{\n\
            GDR_HP:CIFGauge\n{\nRect=RECT,\"10,10,124,12\"\n\
            DDJ=STRING,\"interface\\\\x\\\\bar.ddj\"\n}\n\
            GDR_SIZED:CIFGauge\n{\nRect=RECT,\"10,30,0,0\"\n\
            DDJ=STRING,\"interface\\\\x\\\\bar.ddj\"\n}\n}\n";
        let doc = read_resinfo("ifx.txt", text.as_bytes(), &Defines::default()).unwrap();
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let parent = world.spawn(Node::default()).id();
        let strings: std::collections::HashMap<String, String> = Default::default();
        let [hp, sized] = ["GDR_HP", "GDR_SIZED"].map(|name| {
            let node = doc.windows[0].root.iter().find(|n| n.name == name).unwrap();
            let font = TextFont::default();
            crate::layout::spawn_node(
                &mut world.commands(),
                &server,
                &strings,
                &font,
                node,
                parent,
                1.5,
            )
            .0
        });
        world.flush();
        let art = world.get::<GaugeParts>(hp).unwrap().image.clone();
        let image = Image::new_fill(
            bevy::render::render_resource::Extent3d {
                width: 124,
                height: 12,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            &[255; 4],
            bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::default(),
        );
        world
            .resource_mut::<Assets<Image>>()
            .insert(&art, image)
            .unwrap();
        app.update();

        let width = |app: &App, entity: Entity| app.world().get::<Node>(entity).unwrap().width;
        let parts = |app: &App, gauge: Entity| {
            let parts = app.world().get::<GaugeParts>(gauge).unwrap();
            (parts.crop, parts.art)
        };
        // full until the window says otherwise; 124 design px at 1.5
        for gauge in [hp, sized] {
            let (crop, art) = parts(&app, gauge);
            assert_eq!(width(&app, gauge), Val::Px(186.0));
            assert_eq!(width(&app, crop), Val::Px(186.0));
            assert_eq!(width(&app, art), Val::Px(186.0));
        }
        app.world_mut().entity_mut(hp).insert(Gauge(0.25));
        app.update();
        let (crop, art) = parts(&app, hp);
        assert_eq!(width(&app, crop), Val::Px(47.0)); // 46.5 -> 47
        assert_eq!(width(&app, art), Val::Px(186.0));
        assert_eq!(width(&app, hp), Val::Px(186.0));
    }

    /// The invariant this whole module exists for: the art node's size is a
    /// constant of the gauge, and only the crop node's width moves.
    #[test]
    fn only_the_crop_node_carries_the_fill() {
        let (w, h) = (144.0, 8.0);
        let art = gauge_art_node(w, h);
        assert_eq!(art.width, Val::Px(w));
        assert_eq!(art.height, Val::Px(h));

        let half = gauge_crop_node(gauge_fill_width(0.5, w), h);
        let full = gauge_crop_node(gauge_fill_width(1.0, w), h);
        assert_eq!(half.width, Val::Px(72.0));
        assert_eq!(full.width, Val::Px(144.0));
        // ...and the art is unchanged by either.
        assert_eq!(gauge_art_node(w, h).width, art.width);
    }

    /// A crop that does not clip is a no-op: the art is exactly as wide as the
    /// track, so without this the bar would always read full.
    #[test]
    fn the_crop_node_clips() {
        let crop = gauge_crop_node(gauge_fill_width(0.25, 100.0), 8.0);
        assert_eq!(crop.overflow, Overflow::clip());
        assert_eq!(crop.width, Val::Px(25.0));
    }

    /// Rounding is centralised and clamped (see `gauge_fill_width`).
    #[test]
    fn fill_width_rounds_and_clamps() {
        assert_eq!(gauge_fill_width(0.996, 124.0), Val::Px(124.0));
        assert_eq!(gauge_fill_width(0.5, 125.0), Val::Px(63.0)); // 62.5 -> 63
        assert_eq!(gauge_fill_width(0.0, 124.0), Val::Px(0.0));
        assert_eq!(gauge_fill_width(-1.0, 124.0), Val::Px(0.0));
        assert_eq!(gauge_fill_width(2.0, 124.0), Val::Px(124.0));
    }

    /// Left-anchored today; the constant is the single place that flips it.
    #[test]
    fn the_gauge_is_left_anchored() {
        assert_eq!(GAUGE_ANCHOR, GaugeAnchor::Left);
        assert_eq!(gauge_art_node(10.0, 2.0).left, Val::Px(0.0));
        assert_eq!(gauge_crop_node(Val::Px(5.0), 2.0).left, Val::Px(0.0));
    }
}
