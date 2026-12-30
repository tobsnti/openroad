//! What a character wears beyond the models of its items (`charactervisualchange.txt`; all
//! its columns are in `docs/formats/textdata-charactervisualchange.md`).

use std::collections::HashMap;

use crate::{LoadError, Row, Table};

/// `ConditionID` of the rows that name an item.
const OF_ITEM: u8 = 4;
/// And of those that dress the sides of a battle between many.
const OF_SIDE: u8 = 5;

#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["charactervisualchange.txt"], columns = 21)]
pub struct VisualChangeRow {
    /// `ConditionID`: what the row is for.
    #[row(skip = 3)]
    pub condition: u8,
    /// `StrPram1`: the code name of the item or the skill, or `xxx`.
    #[row(skip = 5)]
    pub code_name: String,
    /// `MaterialID`: which material set of the model it is.
    #[row(skip = 7)]
    pub material_set: u32,
    /// `AnimationName`: a clip set of the character, or `xxx`.
    pub clips: String,
    /// `BsrName(M)` and `BsrName(F)`: the model on a man and on a woman, or `xxx`.
    pub on_man: String,
    pub on_woman: String,
}

/// The model an item brings on top of its own, by its code name: the wings of the Angel Wing
/// Dress [F OpenVSRO, e404152d5: CCObjCharacter::LoadEquipmentVisual]. With it goes the clip set
/// its wearer moves with.
#[derive(Debug, Clone, Default)]
pub struct AddedModels {
    of_items: HashMap<String, (String, Option<String>)>,
    of_sides: HashMap<u32, [String; 2]>,
}

impl AddedModels {
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let path = |model: String| model.replace('\\', "/");
        let rows = Table::<VisualChangeRow>::parse(content)?.into_rows();
        let (of_sides, rows): (Vec<_>, Vec<_>) =
            rows.into_iter().partition(|row| row.condition == OF_SIDE);
        let sides = of_sides.into_iter();
        let sides = sides.map(|row| (row.material_set, [row.on_man, row.on_woman].map(path)));
        // An item is cut for a man or a woman, so one of the two models is set.
        let model = |row: VisualChangeRow| {
            let mut models = [row.on_man, row.on_woman].into_iter();
            let model = models.find(|model| model != "xxx")?;
            let clips = Some(row.clips).filter(|clips| clips != "xxx");
            Some((row.code_name, (path(model), clips)))
        };
        let of_items = rows.into_iter().filter(|row| row.condition == OF_ITEM);
        Ok(Self {
            of_items: of_items.filter_map(model).collect(),
            of_sides: sides.collect(),
        })
    }

    /// The path of the model in the data archive.
    pub fn of(&self, code_name: &str) -> Option<&str> {
        self.of_items
            .get(code_name)
            .map(|(model, _)| model.as_str())
    }

    /// The clip set of the character: `avatar_wing`, with which one flies who would run.
    pub fn clips(&self, code_name: &str) -> Option<&str> {
        self.of_items.get(code_name)?.1.as_deref()
    }

    /// The dress of a side in a battle between many, by the material set that is its colour: the
    /// models on a man and on a woman.
    pub fn of_side(&self, material_set: u32) -> Option<&[String; 2]> {
        self.of_sides.get(&material_set)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// Rows of the file: a costume by its type, the wings of a dress and those of a woman's, and
    /// between them the red dress of a battle.
    const FIXTURE: &str =
        "1\t68\t아바타(MAIL)-의상 골드(투구 없음)\t2\t1\t5804\t0x023E\t0\t0\txxx\txxx\txxx\txxx\t0x023E\t0x0200\t1\t70\t0\txxx\txxx\txxx\r\n\
        1\t154\t아바타부착(천사날개-남)\t4\t1\t0\t0\t0\t0\tITEM_MALL_AVATAR_M_ANGEL_WING_DRESS\txxx\txxx\txxx\t1854\t0\t0\t70\t0\tavatar_wing\tres\\item\\avatar\\avatar_m_angel_wing.bsr\txxx\r\n\
        1\t144\t대규모 전투복장(Red)\t5\t1\t3\t0\t0\t0\txxx\txxx\txxx\txxx\t0x073F\t0x0000\t0\t40\t3\txxx\tres\\item\\etc\\fort_man.bsr\tres\\item\\etc\\fort_woman.bsr\r\n\
        1\t155\t아바타부착(천사날개-여)\t4\t1\t0\t0\t0\t0\tITEM_MALL_AVATAR_W_ANGEL_WING_DRESS\txxx\txxx\txxx\t1854\t0\t0\t70\t0\tavatar_wing\txxx\tres\\item\\avatar\\avatar_w_angel_wing.bsr";

    #[test]
    fn a_dress_brings_its_wings() {
        let added = AddedModels::parse(FIXTURE).unwrap();
        let wings = |code_name: &str| added.of(&format!("ITEM_MALL_AVATAR_{code_name}"));
        let model = "res/item/avatar/avatar_m_angel_wing.bsr";
        assert_eq!(wings("M_ANGEL_WING_DRESS"), Some(model));
        let model = "res/item/avatar/avatar_w_angel_wing.bsr";
        assert_eq!(wings("W_ANGEL_WING_DRESS"), Some(model));
        assert_eq!(wings("M_PIRATE"), None);
        let clips = added.clips("ITEM_MALL_AVATAR_M_ANGEL_WING_DRESS");
        assert_eq!(clips, Some("avatar_wing"));
    }

    #[test]
    fn a_side_of_a_battle_has_a_dress_for_a_man_and_one_for_a_woman() {
        let added = AddedModels::parse(FIXTURE).unwrap();
        let red = ["man", "woman"].map(|who| format!("res/item/etc/fort_{who}.bsr"));
        assert_eq!(added.of_side(3), Some(&red));
        assert_eq!(added.of_side(0), None);
    }
}
