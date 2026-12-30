//! What a character wears beyond the models of its items (`charactervisualchange.txt`; all
//! its columns are in `docs/formats/textdata-charactervisualchange.md`).

use std::collections::HashMap;

use crate::{LoadError, Row, Table};

/// `ConditionID` of the rows that name a skill, and of those that name an item.
const OF_SKILL: u8 = 3;
const OF_ITEM: u8 = 4;

#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["charactervisualchange.txt"], columns = 21)]
pub struct VisualChangeRow {
    /// `ConditionID`: what the row is for.
    #[row(skip = 3)]
    pub condition: u8,
    /// `Pram2`: with a skill, what one stirs up who is changed by it ([`Stirs`]). A code in other
    /// rows.
    #[row(skip = 2)]
    pub stirs: String,
    /// `StrPram1`: the code name of the item or the skill, or `xxx`.
    #[row(skip = 2)]
    pub code_name: String,
    /// `StrPram2`: with a skill, the row of `skilleffect.txt` that is seen as long as it lasts.
    pub glow: String,
    /// `AnimationName`: a clip set of the character, or `xxx`.
    #[row(skip = 7)]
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

/// What one who is changed by a skill stirs up, `EFFECT_NASRUN_NASRUN_RUN_01` at a run and `_02`
/// at a walk [F OpenVSRO, e404152d5: CICUser::OnPendingStateEntered].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stirs {
    #[default]
    Nothing,
    AtARun,
    AtEachStep,
}

/// How a skill changes the one it is on: who has the power of a devil's spirit is a devil
/// [F OpenVSRO, e404152d5: CDataManager::ApplyMatchingSkillVisuals, Condition_SkillCodeName].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    /// The models that a man wears in place of his clothes, and those of a woman.
    pub on_man: Vec<String>,
    pub on_woman: Vec<String>,
    /// The clip set of the character, which goes before that of the weapon.
    pub clips: Option<String>,
    /// The row of `skilleffect.txt` that is seen as long as it lasts.
    pub glow: Option<String>,
    pub stirs: Stirs,
}

/// The changes, by the code name of the skill.
#[derive(Debug, Clone, Default)]
pub struct Changes(HashMap<String, Change>);

impl Changes {
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<VisualChangeRow>::parse(content)?.into_rows();
        let set = |cell: String| Some(cell).filter(|cell| cell != "xxx");
        let model = |cell: String| set(cell).map(|model| model.replace('\\', "/"));
        let mut changes = HashMap::<String, Change>::new();
        for row in rows.into_iter().filter(|row| row.condition == OF_SKILL) {
            let change = changes.entry(row.code_name).or_default();
            change.on_man.extend(model(row.on_man));
            change.on_woman.extend(model(row.on_woman));
            change.clips = change.clips.take().or(set(row.clips));
            change.glow = change.glow.take().or(set(row.glow));
            match row.stirs.as_str() {
                "2" => change.stirs = Stirs::AtARun,
                "3" => change.stirs = Stirs::AtEachStep,
                _ => {}
            }
        }
        // The capes of the free battle are rows of the same kind, without a clip set.
        changes.retain(|_, change| change.clips.is_some());
        Ok(Self(changes))
    }

    pub fn of(&self, skill: &str) -> Option<&Change> {
        self.0.get(skill)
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

    /// Rows of the file: the devil of an event, the body and the head of another one, and a cape.
    const SKILLS: &str = "1\t105\tname\t3\t1\t0\t1\t0\t0\tSKILL_EVENT_NASRUN_ECCENTRICDEMON_01\tAVATAR_EVENT_NASRUN_ECCENTRICDEMON_01\txxx\txxx\t0x073E\t0x0200\t2\t60\t0\tavatar_nasrun1\tres\\item\\avatar\\avatar_m_nasrun_event.bsr\tres\\item\\avatar\\avatar_w_nasrun_event.bsr\r\n\
        1\t107\tname\t3\t1\t0\t3\t0\t0\tSKILL_MALL_NASRUN_THEDEVILCONFUSION_01\tAVATAR_MALL_NASRUN_THEDEVILCONFUSION_01\txxx\txxx\t0x073A\t0x0200\t2\t60\t0\tavatar_nasrun3\tres\\item\\avatar\\avatar_m_nasrun.bsr\tres\\item\\avatar\\avatar_w_nasrun.bsr\r\n\
        1\t88\tname\t3\t1\t0\t0\t0\t0\tSKILL_MALL_NASRUN_THEDEVILCONFUSION_01\txxx\txxx\txxx\t0x0A01\t0x0200\t2\t60\t0\tavatar_nasrun3\tres\\item\\avatar\\avatar_m_nasrun_hat.bsr\tres\\item\\avatar\\avatar_w_nasrun_hat.bsr\r\n\
        1\t76\tname\t3\t1\t1\t0\t0\t0\tSYSTEM_FREEPVP_RED\txxx\txxx\txxx\t0x0500\t0x0200\t2\t60\t0\txxx\tres\\item\\china\\man_item\\frpvp_voucher_c.bsr\tres\\item\\china\\woman_item\\frpvp_voucher_c.bsr";

    #[test]
    fn a_skill_makes_a_devil_of_a_man() {
        let changes = Changes::parse(SKILLS).unwrap();
        let event = changes.of("SKILL_EVENT_NASRUN_ECCENTRICDEMON_01").unwrap();
        assert_eq!(event.on_man, ["res/item/avatar/avatar_m_nasrun_event.bsr"]);
        assert_eq!(event.stirs, Stirs::Nothing);
        let devil = changes.of("SKILL_MALL_NASRUN_THEDEVILCONFUSION_01");
        let devil = devil.unwrap();
        let of_woman =
            ["", "_hat"].map(|part| format!("res/item/avatar/avatar_w_nasrun{part}.bsr"));
        assert_eq!(devil.on_woman, of_woman);
        assert_eq!(devil.clips.as_deref(), Some("avatar_nasrun3"));
        let glow = "AVATAR_MALL_NASRUN_THEDEVILCONFUSION_01";
        assert_eq!(devil.glow.as_deref(), Some(glow));
        assert_eq!(devil.stirs, Stirs::AtEachStep);
        assert_eq!(changes.of("SYSTEM_FREEPVP_RED"), None);
    }
}
