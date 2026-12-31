//! How robbers look. Their rows name no model: each is a body that a player could choose,
//! with a weapon and clothes of its level under the suit of its side [F OpenVSRO,
//! e404152d5].

use crate::assets::textdata::characterdata::CharacterDataRow;
use crate::plugins::textdata::Tables;

/// The row whose model a robber has, and the items it wears.
pub(super) struct Dress<'a> {
    pub body: &'a CharacterDataRow,
    pub wears: Vec<u32>,
}

/// From which level on a robber has things of each degree.
const DEGREES: [u32; 14] = [1, 8, 16, 24, 32, 42, 52, 64, 76, 90, 104, 120, 141, 164];

/// The degree of the things that go with `level`: those of the highest it has reached.
pub(super) fn degree(level: u32) -> usize {
    DEGREES.iter().filter(|from| **from <= level).count()
}

/// The kinds of weapons that skills ask for, as the codes of China's have them. The robbers
/// of Europe have skills for others, of which China has none, and nothing in their hands.
const WEAPONS: [(u8, &str); 5] = [
    (2, "SWORD"),
    (3, "BLADE"),
    (4, "SPEAR"),
    (5, "TBLADE"),
    (6, "BOW"),
];

/// How the robber of `row` looks whose record has the byte `looks`; no other monster is
/// dressed. The original takes the body by that byte, and each client draws the suit and the
/// head for itself; here the byte says these too, so that all see the same. Only China's
/// bodies count: the filled-in European player rows are 1/1/0/0 too and would change how
/// every robber looks.
pub(super) fn dress<'a>(
    tables: &'a Tables,
    row: &CharacterDataRow,
    looks: u8,
) -> Option<Dress<'a>> {
    let side = match row.type_ids()? {
        (1, 2, 1, 2) => "THIEF",
        (1, 2, 1, 3) => "HUNTER",
        _ => return None,
    };
    let bodies = tables.character_data.data()?.iter();
    let mut bodies: Vec<_> = bodies
        .filter(|(_, row)| row.type_ids() == Some((1, 1, 0, 0)) && row.country() == Some(0))
        .collect();
    bodies.sort_unstable_by_key(|(id, _)| **id);
    let looks = usize::from(looks);
    let body = bodies.get(looks.checked_rem(bodies.len())?)?.1;
    let drawn = looks / bodies.len();

    let skill = row.default_skills().next();
    let skill = skill.and_then(|skill| tables.skill_data.get(&(skill as i32)));
    let weapon = skill.and_then(|skill| skill.required_weapons());
    let weapon = weapon.map_or(2, |(weapon, _)| weapon);
    let is_man = body.gender() == Some("Man");
    let mut codes = Vec::new();
    if let Some((_, name)) = WEAPONS.iter().find(|(kind, _)| *kind == weapon) {
        codes.push(format!("ITEM_CH_{name}_#_A"));
    }
    if matches!(weapon, 2 | 3 | 7 | 15) {
        codes.push("ITEM_CH_SHIELD_#_A".to_owned());
    }
    if side == "HUNTER" {
        let sex = if is_man { "M" } else { "W" };
        let kind = match weapon {
            2 | 4 | 10 | 11 | 14 | 15 => "CLOTHES",
            12 | 13 => "LIGHT",
            _ => "HEAVY",
        };
        let parts = [["CA", "HA"][drawn / 2 % 2], "SA", "BA", "LA", "AA", "FA"];
        codes.extend(parts.map(|part| format!("ITEM_CH_{sex}_{kind}_#_{part}_A")));
    }
    let sex = if is_man { "M" } else { "F" };
    codes.push(format!("ITEM_CH_{sex}_TRADE_{side}_0{}", 2 + drawn % 2));

    let level = row.level()?;
    let degree = degree(level);
    // Where there is none of its degree, it is of the next lower one that there is.
    let find = |code: String| {
        let mut degrees = (1..=degree).rev();
        let id = |degree: usize| code.replace('#', &format!("{degree:02}"));
        degrees.find_map(|degree| tables.item_index.id(&id(degree)))
    };
    let wears = codes.into_iter().filter_map(find);
    let wears = wears.map(|id| id as u32).collect();
    Some(Dress { body, wears })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::skilldata::SkillData;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::{ClientCharacterData, ClientItemIndex, ClientSkillData};

    const THIEF: &str = "2";
    const HUNTER: &str = "3";

    fn character(columns: &[(usize, &str)]) -> CharacterDataRow {
        let mut row = vec![String::from("0"); 105];
        for (column, value) in columns {
            row[*column] = value.to_string();
        }
        test_row(row)
    }

    /// Whether a robber of level 30 whose first skill asks for `weapon` looks like a man, and
    /// what it wears where there are only `things`.
    fn dressed<'a>(
        side: &str,
        weapon: &str,
        looks: u8,
        things: &[&'a str],
    ) -> Option<(bool, Vec<&'a str>)> {
        let body = |sex| character(&[(9, "1"), (10, "1"), (58, sex)]);
        let bodies = [(1907, body("1")), (1920, body("0"))];
        let mut skill = vec![String::from("0"); 119];
        skill[50] = weapon.to_owned();
        let ids = (0..).zip(things).map(|(id, code)| (code.to_string(), id));
        let tables = Tables {
            character_data: ClientCharacterData::from_table(CharacterData(bodies.into())),
            skill_data: ClientSkillData::from_data(SkillData([(5, test_row(skill))].into())),
            item_index: ClientItemIndex::from_pairs(ids),
            ..Default::default()
        };
        let robber = [
            (9, "1"),
            (10, "2"),
            (11, "1"),
            (12, side),
            (57, "30"),
            (83, "5"),
        ];
        let dress = dress(&tables, &character(&robber), looks)?;
        let wears = dress.wears.iter().map(|id| things[*id as usize]).collect();
        Some((dress.body.gender() == Some("Man"), wears))
    }

    #[test]
    fn a_thief_wears_the_suit_and_a_weapon_that_there_is_for_its_level() {
        let things = [
            "ITEM_CH_BOW_03_A",
            "ITEM_CH_BOW_05_A",
            "ITEM_CH_M_TRADE_THIEF_02",
            "ITEM_CH_F_TRADE_THIEF_02",
            "ITEM_CH_M_TRADE_THIEF_03",
        ];
        let [bow, _, man, woman, other] = things;
        let looks = [0, 1, 2].map(|looks| dressed(THIEF, "6", looks, &things));
        let expected = [(true, man), (false, woman), (true, other)];
        let expected = expected.map(|(is_man, suit)| Some((is_man, vec![bow, suit])));
        assert_eq!(looks, expected);
    }

    #[test]
    fn a_hunter_wears_armour_too_and_a_shield_with_its_sword() {
        let things = [
            "ITEM_CH_SWORD_04_A",
            "ITEM_CH_SHIELD_04_A",
            "ITEM_CH_M_CLOTHES_04_CA_A",
            "ITEM_CH_M_CLOTHES_04_SA_A",
            "ITEM_CH_M_CLOTHES_04_BA_A",
            "ITEM_CH_M_CLOTHES_04_LA_A",
            "ITEM_CH_M_CLOTHES_04_AA_A",
            "ITEM_CH_M_CLOTHES_04_FA_A",
            "ITEM_CH_M_TRADE_HUNTER_02",
        ];
        let hunter = dressed(HUNTER, "2", 0, &things);
        assert_eq!(hunter, Some((true, things.to_vec())));
    }

    #[test]
    fn no_other_monster_is_dressed() {
        assert_eq!(dressed("1", "6", 0, &[]), None);
    }
}
