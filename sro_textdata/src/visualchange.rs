//! What a character wears beyond the models of its items (`charactervisualchange.txt`; all
//! its columns are in `docs/formats/textdata-charactervisualchange.md`).

use std::collections::HashMap;

use crate::{LoadError, Row, Table};

/// `ConditionID` of the rows that name an item.
const OF_ITEM: u8 = 4;

#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["charactervisualchange.txt"], columns = 21)]
pub struct VisualChangeRow {
    /// `ConditionID`: what the row is for.
    #[row(skip = 3)]
    pub condition: u8,
    /// `StrPram1`: the code name of the item or the skill, or `xxx`.
    #[row(skip = 5)]
    pub code_name: String,
    /// `AnimationName`: a clip set of the character, or `xxx`.
    #[row(skip = 8)]
    pub clips: String,
    /// `BsrName(M)` and `BsrName(F)`: the model on a man and on a woman, or `xxx`.
    pub on_man: String,
    pub on_woman: String,
}

/// The model an item brings on top of its own, by its code name: the wings of the Angel Wing
/// Dress [F OpenVSRO, e404152d5: CCObjCharacter::LoadEquipmentVisual]. With it goes the clip set
/// its wearer moves with.
#[derive(Debug, Clone, Default)]
pub struct AddedModels(HashMap<String, (String, Option<String>)>);

impl AddedModels {
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<VisualChangeRow>::parse(content)?.into_rows();
        // An item is cut for a man or a woman, so one of the two models is set.
        let model = |row: VisualChangeRow| {
            let mut models = [row.on_man, row.on_woman].into_iter();
            let model = models.find(|model| model != "xxx")?;
            let clips = Some(row.clips).filter(|clips| clips != "xxx");
            Some((row.code_name, (model.replace('\\', "/"), clips)))
        };
        let of_items = rows.into_iter().filter(|row| row.condition == OF_ITEM);
        Ok(Self(of_items.filter_map(model).collect()))
    }

    /// The path of the model in the data archive.
    pub fn of(&self, code_name: &str) -> Option<&str> {
        self.0.get(code_name).map(|(model, _)| model.as_str())
    }

    /// The clip set of the character: `avatar_wing`, with which one flies who would run.
    pub fn clips(&self, code_name: &str) -> Option<&str> {
        self.0.get(code_name)?.1.as_deref()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// Rows of the file: a costume by its type, the wings of a dress and those of a woman's.
    const FIXTURE: &str =
        "1\t68\t아바타(MAIL)-의상 골드(투구 없음)\t2\t1\t5804\t0x023E\t0\t0\txxx\txxx\txxx\txxx\t0x023E\t0x0200\t1\t70\t0\txxx\txxx\txxx\r\n\
        1\t154\t아바타부착(천사날개-남)\t4\t1\t0\t0\t0\t0\tITEM_MALL_AVATAR_M_ANGEL_WING_DRESS\txxx\txxx\txxx\t1854\t0\t0\t70\t0\tavatar_wing\tres\\item\\avatar\\avatar_m_angel_wing.bsr\txxx\r\n\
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
}
