//! Rect and text size at the HUD scale: the step from a layout's design-space
//! numbers to Bevy UI pixels, shared by every window.

use bevy::prelude::*;

/// `(x, y, w, h)` scaled uniformly — the resinfo-rect-to-pixels step shared by
/// all HUD windows.
pub fn scaled(rect: (f32, f32, f32, f32), s: f32) -> (f32, f32, f32, f32) {
    (rect.0 * s, rect.1 * s, rect.2 * s, rect.3 * s)
}

/// Absolutely positioned node from a `(x, y, w, h)` resinfo rect at scale `s`, with
/// its edges on whole pixels.
///
/// Bevy rounds where a node begins from its parent, and how wide it is from where it
/// begins and ends on the screen. Two rects that share an edge between two pixels came
/// out a pixel apart, with the background between them.
pub fn abs_node((x, y, w, h): (f32, f32, f32, f32), s: f32) -> Node {
    let edge = |design: f32| (design * s).round();
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(edge(x)),
        top: Val::Px(edge(y)),
        width: Val::Px(edge(x + w) - edge(x)),
        height: Val::Px(edge(y + h) - edge(y)),
        ..default()
    }
}

/// Scale a **text** size the way the client's `hud_scale` scales a rect, then round to a
/// whole pixel.
///
/// The rounding is the point. At the shipped scale 1.5 every odd design value
/// becomes a half (`11 -> 16.5`, `9 -> 13.5`, `8.5 -> 12.75`), and a fractional em
/// rasterises the glyphs off the pixel grid. That is the blurry half of "font and spacing
/// do not fit" — the one open `[U]` the font arc left
/// (`FONT-PX-REST-UND-BILANZ.md`).
///
/// One rule, one place; a surface that writes `FontSize::Px(design * s)`
/// itself is the bug this replaces.
///
/// # What is taken from where
///
/// The *rule* is the one `port/07-hud-frame` `1a19b65dc` already settled.
/// Two deliberate differences from that branch:
///
/// * **Its font ladder is not taken.** Ours lives in
///   `font_index_px` (client, `assets::resinfo::interface_text`) and falls back
///   to slot **0** — the index 3547 of 3739 authored controls use — where that
///   branch clamps to the largest slot. Ours is the corpus-backed one.
/// * **The scale is a parameter, not a global read.** That branch's helper
///   reads `hud_scale` because its call sites had no scale in hand; nearly
///   every surface here already holds one (`let s = hud_scale()`, or an `s:
///   f32` a window builder was handed), and silently re-reading the global
///   would ignore the value the caller passed.
pub fn text_px(design_px: f32, scale: f32) -> f32 {
    (design_px * scale).round()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rects_that_share_an_edge_share_it_on_whole_pixels() {
        for s in [0.75, 1.0, 1.15, 1.5, 1.85] {
            for x in 0_u8..40 {
                let x = f32::from(x);
                let [a, b] = [(x, 0.0, 9.0, 1.0), (x + 9.0, 0.0, 5.0, 1.0)].map(|rect| {
                    let node = abs_node(rect, s);
                    let (Val::Px(left), Val::Px(width)) = (node.left, node.width) else {
                        panic!("{node:?}");
                    };
                    (left, left + width)
                });
                assert_eq!(a.1, b.0, "{x} at {s}");
                assert_eq!([a.0, a.1, b.1].map(f32::fract), [0.0; 3], "{x} at {s}");
            }
        }
    }
}
