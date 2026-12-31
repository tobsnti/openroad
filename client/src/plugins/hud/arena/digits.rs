//! Numbers that are made of pictures, one for each digit.

use sro_layout::tree::{Art, IRect, LayoutNode};

/// The pictures of a number.
pub(super) struct Digits {
    /// Where they are, up to the digit in the name.
    pub(super) art: &'static str,
    /// How large each of them is.
    pub(super) size: (i32, i32),
}

impl Digits {
    /// `number` from the left side of `place` on, or up to it.
    pub(super) fn write(&self, place: &LayoutNode, number: u32, up_to: bool) -> Vec<LayoutNode> {
        let number = number.to_string();
        let (w, h) = self.size;
        let before = if up_to { w * number.len() as i32 } else { 0 };
        let digit = |(digit, i): (char, i32)| LayoutNode {
            art: Art::Image(format!("{}_{digit}.ddj", self.art)),
            rect: IRect {
                x: place.rect.x - before + w * i,
                w,
                h,
                ..place.rect
            },
            ..place.clone()
        };
        number.chars().zip(0..).map(digit).collect()
    }

    /// The colon between two of them.
    pub(super) fn colon(&self) -> Art {
        Art::Image(format!("{}.ddj", self.art))
    }
}
