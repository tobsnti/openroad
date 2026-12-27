//! An amount of gold as the original writes it.

use bevy::prelude::*;

/// The digits of `value` in groups of three.
pub fn format_thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The color of an amount tells how large it is, from white below ten thousand to a light green
/// from a hundred billion on `[F OpenVSRO, e404152d5: GetGoldAmountColor]`.
pub fn gold_color(gold: u64) -> Color {
    let (red, green, blue) = match gold {
        0..10_000 => (255, 255, 255),
        10_000..100_000 => (255, 250, 133),
        100_000..1_000_000 => (255, 211, 72),
        1_000_000..10_000_000 => (255, 173, 92),
        10_000_000..100_000_000 => (255, 154, 161),
        100_000_000..1_000_000_000 => (235, 161, 255),
        1_000_000_000..10_000_000_000 => (184, 187, 255),
        10_000_000_000..100_000_000_000 => (149, 222, 255),
        100_000_000_000.. => (139, 255, 229),
    };
    Color::srgb_u8(red, green, blue)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn thousands_grouping() {
        assert_eq!(format_thousands(0), "0");
        assert_eq!(format_thousands(999), "999");
        assert_eq!(format_thousands(1000), "1,000");
        assert_eq!(format_thousands(123_456_789), "123,456,789");
    }

    #[test]
    fn a_digit_more_is_another_color() {
        assert_eq!(gold_color(0).to_srgba(), Srgba::WHITE);
        for step in (4..12).map(|zeros| 10_u64.pow(zeros)) {
            assert_ne!(gold_color(step - 1), gold_color(step), "{step}");
            assert_eq!(gold_color(step), gold_color(step * 10 - 1), "{step}");
        }
    }
}
