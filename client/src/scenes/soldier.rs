//! How a guild's mercenary looks. Its row names no model: it has the body of its owner, which
//! its record names, with the weapon that its first skill asks for and the armour that goes with
//! it, each of the highest degree there is up to that of its level [F OpenVSRO, e404152d5:
//! CICCos::ReadSpawnData, EquipGearByLevelImpl].

use super::robber::degree;
use crate::assets::textdata::characterdata::CharacterDataRow;
use crate::plugins::textdata::Tables;

/// What a skill asks for that asks for no weapon in particular: the mages of China.
const NO_WEAPON: u8 = 255;

/// What the code names of the weapons 2 to 15 have of them.
const WEAPONS: [&str; 14] = [
    "SWORD",
    "BLADE",
    "SPEAR",
    "TBLADE",
    "BOW",
    "SWORD",
    "TSWORD",
    "AXE",
    "DARKSTAFF",
    "TSTAFF",
    "CROSSBOW",
    "DAGGER",
    "HARP",
    "STAFF",
];

/// The weapons that a shield goes with: the sword and the blade of China, the sword and the
/// staff of Europe.
const WITH_SHIELD: [u8; 4] = [2, 3, 7, 15];

/// The ids of what a mercenary of `row` wears, which has the body of `owner`. Its head has a
/// hat, if `hat`, else a helmet; the original lets a coin say.
pub(super) fn wears(
    tables: &Tables,
    row: &CharacterDataRow,
    owner: &CharacterDataRow,
    hat: bool,
) -> Vec<u32> {
    let Some(level) = row.level() else {
        return Vec::new();
    };
    let europe = owner.country() == Some(1);
    let skill = row.default_skills().next();
    let skill = skill.and_then(|skill| tables.skill_data.get(&(skill as i32)));
    let weapon = skill.and_then(|skill| skill.required_weapons());
    let weapon = weapon.map_or(NO_WEAPON, |(weapon, _)| weapon);
    let armour = match (europe, weapon) {
        (true, 10 | 11 | 14 | 15) | (false, 1 | NO_WEAPON) => "CLOTHES",
        (true, 12 | 13) => "LIGHT",
        _ => "HEAVY",
    };
    gear(tables, owner, (weapon, armour), level, hat)
}

/// The ids of a weapon of the kind `weapon` and of armour of the kind `armour`, for who has the
/// body of `body`, each of the highest degree there is up to that of `level`. A shield comes with
/// the weapons that leave a hand free.
pub(super) fn gear(
    tables: &Tables,
    body: &CharacterDataRow,
    (weapon, armour): (u8, &str),
    level: u32,
    hat: bool,
) -> Vec<u32> {
    let people = if body.country() == Some(1) {
        "EU"
    } else {
        "CH"
    };
    let sex = if body.gender() == Some("Woman") {
        "W"
    } else {
        "M"
    };
    let head = if hat { "HA" } else { "CA" };
    let kind = usize::from(weapon).checked_sub(2);
    let kind = kind.and_then(|kind| WEAPONS.get(kind));
    let mut codes: Vec<String> = Vec::new();
    codes.extend(kind.map(|kind| format!("ITEM_{people}_{kind}_#_A")));
    let parts = [head, "SA", "BA", "LA", "AA", "FA"];
    codes.extend(parts.map(|part| format!("ITEM_{people}_{sex}_{armour}_#_{part}_A")));
    codes.extend(
        WITH_SHIELD
            .contains(&weapon)
            .then(|| format!("ITEM_{people}_SHIELD_#_A")),
    );

    // Where there is none of its degree, it is of the next lower one that there is.
    let degree = degree(level);
    let find = |code: String| {
        let id = |degree: usize| code.replace('#', &format!("{degree:02}"));
        let mut degrees = (1..=degree).rev();
        degrees.find_map(|degree| tables.item_index.id(&id(degree)))
    };
    codes
        .into_iter()
        .filter_map(find)
        .map(|id| id as u32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::skilldata::SkillData;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::{ClientItemIndex, ClientSkillData};

    fn character(columns: &[(usize, &str)]) -> CharacterDataRow {
        let mut row = vec![String::from("0"); 105];
        for (column, value) in columns {
            row[*column] = value.to_string();
        }
        test_row(row)
    }

    /// What a mercenary of level 30 wears, whose owner is a man of `country` and whose skill
    /// asks for the weapon `weapon`, where there are only `things`.
    fn worn<'a>(country: &str, weapon: &str, things: &[&'a str]) -> Vec<&'a str> {
        let owner = character(&[(9, "1"), (10, "1"), (14, country), (58, "1")]);
        let soldier = character(&[
            (9, "1"),
            (10, "2"),
            (11, "3"),
            (12, "5"),
            (57, "30"),
            (83, "5"),
        ]);
        let mut skill = vec![String::from("0"); 119];
        skill[50] = weapon.to_owned();
        let ids = (0..).zip(things).map(|(id, code)| (code.to_string(), id));
        let tables = Tables {
            skill_data: ClientSkillData::from_data(SkillData([(5, test_row(skill))].into())),
            item_index: ClientItemIndex::from_pairs(ids),
            ..Default::default()
        };
        let wears = wears(&tables, &soldier, &owner, false);
        wears.iter().map(|id| things[*id as usize]).collect()
    }

    /// Level 30 is of the fourth degree, and there is a shield of the third only.
    #[test]
    fn a_warrior_of_europe_wears_a_sword_a_shield_and_heavy_armour_of_its_degree() {
        let things = [
            "ITEM_EU_SWORD_04_A",
            "ITEM_EU_SWORD_05_A",
            "ITEM_EU_SHIELD_03_A",
            "ITEM_EU_M_HEAVY_04_CA_A",
            "ITEM_EU_M_HEAVY_04_SA_A",
            "ITEM_EU_M_HEAVY_04_BA_A",
            "ITEM_EU_M_HEAVY_04_LA_A",
            "ITEM_EU_M_HEAVY_04_AA_A",
            "ITEM_EU_M_HEAVY_03_FA_A",
        ];
        let [sword, _, shield, armour @ ..] = things;
        let mut expected = vec![sword];
        expected.extend(armour);
        expected.push(shield);
        assert_eq!(worn("1", "7", &things), expected);
    }

    /// A mage of China asks for no weapon, so it has none, and wears cloth.
    #[test]
    fn a_mage_of_china_wears_cloth_and_carries_nothing() {
        let things = [
            "ITEM_CH_SWORD_04_A",
            "ITEM_CH_M_HEAVY_04_BA_A",
            "ITEM_CH_M_CLOTHES_04_BA_A",
        ];
        assert_eq!(worn("0", "255", &things), [things[2]]);
    }
}
