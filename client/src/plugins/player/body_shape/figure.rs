//! What the byte for a character's body does to its skeleton [F OpenVSRO,
//! e404152d5]. Its low half is the height, which scales the whole skeleton with
//! what hangs on it. Its high half is the volume, which scales the skin of a few
//! bones, each around the bone; the bones behind them keep their size and place.
//! The two sliders of the create window go from 0 to 4 each. This file needs no
//! Bevy.

/// The byte of a character whose body nothing is known about.
const UNKNOWN: u8 = 0xFF;

/// The scales of the five heights.
const HEIGHTS: [f32; 5] = [0.94, 0.97, 1.0, 1.03, 1.06];

/// A bone that the volume scales, with its scales at 0 and at 4. The original has
/// numbers for the bones. They are the places in the user's `chinaman_skel.bsk`,
/// not counting `Spine_Base`, and the one behind the last is the bone of the chest
/// that only the women have.
type Bone = (&'static str, f32, f32);

const MAN: &[Bone] = &[
    ("Bip01 Pelvis", 0.90, 1.00),
    ("Bip01 Spine", 0.88, 1.10),
    ("Bip01 Spine1", 0.95, 1.11),
    ("Bip01 L UpperArm", 0.92, 1.20),
    ("Bip01 R UpperArm", 0.92, 1.20),
    ("Bip01 L Thigh", 0.90, 1.15),
    ("Bip01 R Thigh", 0.90, 1.15),
];

const WOMAN: &[Bone] = &[
    ("Bip01 Pelvis", 0.90, 1.08),
    ("Bip01 Spine", 0.95, 1.10),
    ("Bip01 Spine1", 0.95, 1.00),
    ("Bip01 L UpperArm", 0.95, 1.15),
    ("Bip01 R UpperArm", 0.95, 1.15),
    ("Bip01 L Thigh", 0.90, 1.15),
    ("Bip01 R Thigh", 0.90, 1.15),
    ("Bone01", 0.80, 1.18),
];

/// The scale of the whole character.
pub fn height(shape: u8) -> f32 {
    if shape == UNKNOWN {
        return 1.0;
    }
    let height = usize::from(shape & 0xF);
    HEIGHTS.get(height).copied().unwrap_or(HEIGHTS[0])
}

/// The scale of the skin at `bone`.
pub fn skin(shape: u8, woman: bool, bone: &str) -> f32 {
    let bones = if woman { WOMAN } else { MAN };
    let bone = bones.iter().find(|(name, ..)| *name == bone);
    let (Some((_, least, most)), true) = (bone, shape != UNKNOWN) else {
        return 1.0;
    };
    let volume = match shape >> 4 {
        8.. => 0.0,
        volume => f32::from(volume.min(4)),
    };
    if volume < 2.0 {
        least + (1.0 - least) * volume / 2.0
    } else {
        1.0 + (most - 1.0) * (volume - 2.0) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_low_half_is_the_height() {
        let heights = [0x20, 0x21, 0x22, 0x23, 0x24].map(height);
        assert_eq!(heights, [0.94, 0.97, 1.0, 1.03, 1.06]);
        assert_eq!(height(0x02), height(0x42));
        assert_eq!(height(0x25), 0.94);
    }

    #[test]
    fn the_high_half_is_the_volume() {
        let arm = |shape| skin(shape, false, "Bip01 L UpperArm");
        let arms = [0x02, 0x12, 0x22, 0x32, 0x42].map(arm);
        for (arm, original) in arms.into_iter().zip([0.92, 0.96, 1.0, 1.1, 1.2]) {
            assert!((arm - original).abs() < 1e-6, "{arm} {original}");
        }
        assert_eq!(arm(0x20), arm(0x24));
        assert_eq!(arm(0x72), arm(0x42));
        assert_eq!(arm(0x82), arm(0x02));
    }

    #[test]
    fn a_woman_has_scales_of_her_own() {
        assert_eq!(skin(0x02, true, "Bone01"), 0.80);
        assert_eq!(skin(0x02, false, "Bone01"), 1.0);
        assert_eq!(skin(0x42, true, "Bip01 Spine1"), 1.0);
        assert_eq!(skin(0x42, true, "Bip01 Head"), 1.0);
    }

    #[test]
    fn a_body_nothing_is_known_about_stays_as_it_is() {
        assert_eq!(height(0xFF), 1.0);
        assert_eq!(skin(0xFF, false, "Bip01 Spine"), 1.0);
    }
}
