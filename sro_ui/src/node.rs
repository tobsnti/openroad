//! Rect and text size at the HUD scale: the step from a layout's design-space
//! numbers to Bevy UI pixels, shared by every window.

use bevy::prelude::*;

/// `(x, y, w, h)` scaled uniformly — the resinfo-rect-to-pixels step shared by
/// all HUD windows.
pub fn scaled(rect: (f32, f32, f32, f32), s: f32) -> (f32, f32, f32, f32) {
    (rect.0 * s, rect.1 * s, rect.2 * s, rect.3 * s)
}

/// Absolutely positioned node from a `(x, y, w, h)` resinfo rect at scale `s`.
pub fn abs_node(rect: (f32, f32, f32, f32), s: f32) -> Node {
    let (x, y, w, h) = scaled(rect, s);
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(x),
        top: Val::Px(y),
        width: Val::Px(w),
        height: Val::Px(h),
        ..default()
    }
}

/// Scale a **text** size the way the client's `hud_scale` scales a rect, then round to a
/// whole pixel.
///
/// The rounding is the point. A rect may land on a half pixel — that is half a
/// pixel of stretched texture and nobody sees it — but a font size may not:
/// at the shipped scale 1.5 every odd design value becomes a half
/// (`11 -> 16.5`, `9 -> 13.5`, `8.5 -> 12.75`), and a fractional em rasterises
/// the glyphs off the pixel grid. That is the blurry half of "font and spacing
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
