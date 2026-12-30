//! How the cuts of a blow lie [F OpenVSRO, e404152d5].

use std::borrow::Cow;

use crate::assets::textdata::skilleffect::{Cut, SkillEmission};

/// What a thrust shows instead.
const THRUST: &str = "hiteffect/hit_1_pierce_critical.efp";

/// By how many degrees each cut of an ordinary blow is rolled, by the type of its weapon and
/// by its clip, `ANI_ATTACK1` to `4`. A thrust is not among them.
fn degrees(weapon: u8, clip: u32) -> &'static [f32] {
    match (weapon, clip) {
        (2 | 3, 2 | 17) => &[30.0, 330.0],
        (2 | 3, 5) => &[150.0, 270.0],
        (2 | 3, 16) => &[45.0, 225.0],
        (4 | 5, 2) => &[270.0],
        (4 | 5, 5) => &[330.0],
        (4 | 5, 17) => &[45.0],
        (7, 2) => &[25.0],
        (7, 5) => &[270.0],
        (8, 2) => &[55.0],
        (8, 5) => &[155.0],
        (8, 16) => &[270.0],
        (9, 2) => &[45.0, 305.0],
        (9, 5) => &[90.0, 325.0],
        _ => &[],
    }
}

/// `row` as a blow of `weapon` with `clip` shows it. `None` for the cut of a blow that names no
/// angle: it does not show.
pub(super) fn swung(
    row: &SkillEmission,
    weapon: Option<u8>,
    clip: Option<u32>,
) -> Option<Cow<'_, SkillEmission>> {
    if row.act_type != "AT_DMG_POS" || matches!(row.cut, Some(Cut::Rolled(_))) {
        return Some(Cow::Borrowed(row));
    }
    let Some(Cut::ByWeapon) = row.cut else {
        return None;
    };
    let mut row = row.clone();
    let cuts = weapon.zip(clip).map(|(weapon, clip)| degrees(weapon, clip));
    let hit = (row.start_event as usize).saturating_sub(1);
    let cut = cuts.unwrap_or_default().get(hit);
    row.cut = Some(Cut::at(cut.copied().unwrap_or(0.0)));
    if cut.is_none() && matches!(weapon, Some(4 | 5)) {
        row.efp_path = THRUST.to_owned();
    }
    Some(Cow::Owned(row))
}

#[cfg(test)]
mod tests {
    use bevy::math::EulerRot;

    use super::*;
    use crate::assets::textdata::skilleffect::parse_skilleffect;

    /// The effects of the two hits of a blow, and by how many degrees they are rolled.
    fn cuts(weapon: Option<u8>, clip: u32) -> [(String, f32); 2] {
        ["1", "2"].map(|hit| {
            let mut row = [""; 28];
            [row[1], row[2], row[3]] = ["BLOW", "SHOT", hit];
            [row[13], row[18], row[25]] = ["AT_DMG_POS", "cut.efp", "SCT_RUT,-1"];
            let sheet = format!("#section\tskilleffectset\n{}", row.join("\t"));
            let table = parse_skilleffect(&sheet).unwrap();
            let row = swung(&table.skills[0].emissions[0], weapon, Some(clip)).unwrap();
            let Some(Cut::Rolled(turn)) = row.cut else {
                panic!("{:?}", row.cut);
            };
            let degrees = turn.to_euler(EulerRot::ZYX).0.to_degrees();
            (row.efp_path.clone(), degrees.rem_euclid(360.0).round())
        })
    }

    #[test]
    fn an_ordinary_blow_cuts_the_way_its_weapon_swings() {
        let cut = |degrees| ("cut.efp".to_owned(), degrees);
        assert_eq!(cuts(Some(3), 5), [cut(150.0), cut(270.0)]);
        assert_eq!(cuts(Some(9), 5), [cut(90.0), cut(325.0)]);
        assert_eq!(cuts(Some(4), 5)[0], cut(330.0));
        // The third clip of a spear is a thrust.
        assert_eq!(cuts(Some(4), 16)[0], (THRUST.to_owned(), 0.0));
        assert_eq!(cuts(None, 5), [cut(0.0), cut(0.0)]);
    }
}
