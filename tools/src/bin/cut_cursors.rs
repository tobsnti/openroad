//! Cuts the cursor images (`assets/cursors/*.png`) out of the cursor sheet
//! `.raw/Cursors.png`, 23 loose painted sprites (THIRD-PARTY.md says where it
//! comes from).
//!
//! Idea: each entry of [`CURSORS`] is the rectangle of one sprite's visible
//! pixels on the sheet. The sprite shrinks until its longer side is 32 pixels,
//! the size of the three cursors cut by hand before. A cursor pixel is the area
//! average of the sheet pixels it covers, taken over premultiplied alpha, so the
//! colour of a transparent sheet pixel does not bleed into an edge. The sprite
//! sits in the top-left corner: every hotspot lies near that corner, and the
//! picture does not jump when the cursor changes. The tool prints each cursor's
//! tip, the first opaque pixel from the corner; that is its hotspot in
//! `client/src/plugins/cursor/mod.rs`.
//!
//! Usage: `cargo run -p tools --bin cut_cursors` from the repository root.

use image::{Rgba, RgbaImage};

const SIZE: u32 = 32;

/// File in `assets/cursors/` and `[left, top, right, bottom]` of its sprite on
/// the sheet.
const CURSORS: [(&str, [u32; 4]); 8] = [
    ("Cursor3.png", [20, 0, 146, 120]),                   // arrow
    ("cursor_attack.png", [32, 160, 236, 361]),           // sword
    ("cursor_talk.png", [815, 162, 976, 311]),            // speech bubble
    ("cursor_pick_up.png", [294, 178, 488, 360]),         // open hand
    ("cursor_pick_up_pressed.png", [296, 384, 488, 575]), // closed hand
    ("cursor_teleport.png", [40, 810, 223, 983]),         // amulet
    ("cursor_stall.png", [536, 803, 739, 992]),           // bag
    ("cursor_targeting.png", [296, 816, 456, 976]),       // arrow with a cross
];

fn main() {
    let sheet = image::open(".raw/Cursors.png")
        .expect("read .raw/Cursors.png (run from the repository root)")
        .to_rgba8();
    for (name, rect) in CURSORS {
        let cursor = cut(&sheet, rect);
        let path = format!("assets/cursors/{name}");
        cursor.save(&path).expect("write the cursor image");
        println!("{path}: hotspot {:?}", tip(&cursor));
    }
}

/// The sprite in `rect`, shrunk into the top-left corner of a `SIZE` square.
fn cut(sheet: &RgbaImage, [left, top, right, bottom]: [u32; 4]) -> RgbaImage {
    // The side of a sheet pixel in cursor pixels. It is below 1, so a sheet
    // pixel covers at most two cursor pixels each way.
    let scale = f64::from(SIZE) / f64::from((right - left).max(bottom - top));
    let mut sums = vec![[0.0; 4]; (SIZE * SIZE) as usize];
    for y in top..bottom {
        let y0 = f64::from(y - top) * scale;
        for x in left..right {
            let x0 = f64::from(x - left) * scale;
            let [r, g, b, a] = sheet.get_pixel(x, y).0.map(|c| f64::from(c) / 255.0);
            for cy in y0 as u32..=((y0 + scale) as u32).min(SIZE - 1) {
                for cx in x0 as u32..=((x0 + scale) as u32).min(SIZE - 1) {
                    let area = overlap(x0, scale, cx) * overlap(y0, scale, cy);
                    let cell = &mut sums[(cy * SIZE + cx) as usize];
                    for (total, value) in cell.iter_mut().zip([r * a, g * a, b * a, a]) {
                        *total += value * area;
                    }
                }
            }
        }
    }
    RgbaImage::from_fn(SIZE, SIZE, |x, y| {
        let [r, g, b, a] = sums[(y * SIZE + x) as usize];
        let alpha = (a * 255.0).round() as u8;
        if alpha == 0 {
            return Rgba([0; 4]);
        }
        let straight = |c: f64| (c / a * 255.0).round() as u8;
        Rgba([straight(r), straight(g), straight(b), alpha])
    })
}

/// How much of `[start, start + len)` lies in the cursor pixel `[cell, cell + 1)`.
fn overlap(start: f64, len: f64, cell: u32) -> f64 {
    let cell = f64::from(cell);
    ((start + len).min(cell + 1.0) - start.max(cell)).max(0.0)
}

/// The first opaque pixel from the top-left corner: the least `x + y`, then the
/// least `y`.
fn tip(cursor: &RgbaImage) -> (u32, u32) {
    cursor
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel.0[3] >= 128)
        .map(|(x, y, _)| (x, y))
        .min_by_key(|&(x, y)| (x + y, y))
        .expect("every cursor has an opaque pixel")
}
