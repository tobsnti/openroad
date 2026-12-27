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
pub fn abs_node(rect: (f32, f32, f32, f32), s: f32) -> Node {
    let (left, top, width, height) = on_pixels(rect, s);
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(left),
        top: Val::Px(top),
        width: Val::Px(width),
        height: Val::Px(height),
        ..default()
    }
}

fn on_pixels((x, y, w, h): (f32, f32, f32, f32), s: f32) -> (f32, f32, f32, f32) {
    let edge = |design: f32| (design * s).round();
    let (left, top) = (edge(x), edge(y));
    (left, top, edge(x + w) - left, edge(y + h) - top)
}

/// Where upright art lies to cover `rect` after a quarter turn: what is its left edge
/// lies at the top then, its right edge at the bottom.
///
/// The layout puts the corner of the upright node on a whole pixel, and the node turns
/// about its middle. So it hangs from the corner of `rect` and is moved by half of what
/// its two sides differ.
pub fn quarter_turned(rect: (f32, f32, f32, f32), s: f32) -> (Node, UiTransform) {
    let (.., width, height) = on_pixels(rect, s);
    let mut node = abs_node(rect, s);
    std::mem::swap(&mut node.width, &mut node.height);
    let shift = (width - height) / 2.0;
    let turn = UiTransform {
        translation: Val2::px(shift, -shift),
        rotation: Rot2::FRAC_PI_2,
        ..default()
    };
    (node, turn)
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

    #[test]
    fn a_quarter_turn_lays_the_left_edge_on_top() {
        let px = |x: Val, y: Val| {
            let (Val::Px(x), Val::Px(y)) = (x, y) else {
                panic!("{x:?} {y:?}");
            };
            Vec2::new(x, y)
        };
        let rect = (7.0, 11.0, 101.0, 4.0);
        for s in [0.75, 1.0, 1.15, 1.5, 1.85] {
            let (upright, turn) = quarter_turned(rect, s);
            let half = px(upright.width, upright.height) / 2.0;
            let moved = px(turn.translation.x, turn.translation.y);
            let middle = px(upright.left, upright.top) + half + moved;
            let lower_left = middle + turn.rotation * Vec2::new(-half.x, half.y);
            let upper_right = middle + turn.rotation * Vec2::new(half.x, -half.y);

            let covered = abs_node(rect, s);
            let corner = px(covered.left, covered.top);
            assert!(lower_left.abs_diff_eq(corner, 1e-3), "{lower_left} at {s}");
            let far = corner + px(covered.width, covered.height);
            assert!(upper_right.abs_diff_eq(far, 1e-3), "{upper_right} at {s}");
        }
    }
}
