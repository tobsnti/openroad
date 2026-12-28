//! `atstructeffect.txt`: how a structure of a fortress looks as it is hurt [V PK2].
//!
//! The idea: a structure wears one of three models (whole, damaged, broken) and, besides, burns
//! with the effects of one of six stages of damage. The table says which, by the codename of the
//! structure's characterdata row; at which stage a structure stands follows from its HP and
//! state, which the client works out.
//!
//! The file is UTF-16 with tabs. Its first lines name the values of the last column of an effect,
//! `downgrade=1` and `upgrade=2`. Then come blocks: a `#TARGET <codename>` line, followed by its
//! `#BSR <stage> <model>`, `#SOUND <stage> <sound> <shake>` and
//! `#EFFECT <stage> <efp> <x> <y> <z> <rotation> <loop> <when>` lines.
//!
//! Measured in the user's copy: 57 blocks, 53 models and 9 effects, all of them in the user's
//! archives. A gate has a sound for its broken stage and no effect. The rotation is 0 and no
//! effect has `upgrade`, in every row.

use std::collections::HashMap;

use crate::{LoadError, Row, Table};

/// The models of a structure: whole, damaged, broken.
pub const MODEL_STAGES: usize = 3;
/// The stages of damage that carry effects, 0 to 5.
pub const DAMAGE_STAGES: usize = 6;

/// A line of the file. The two that name `when` read as rows of their own keyword.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["atstructeffect.txt"], columns = 10)]
pub struct StructEffectRow {
    /// `#TARGET`, `#BSR`, `#SOUND` or `#EFFECT`.
    tag: String,
    /// The codename of a `#TARGET`, else the stage.
    what: Option<String>,
    /// The model, the sound or the effect.
    path: Option<String>,
    /// Of an effect, where it burns on the model. Of a sound, the first is above 0 where the
    /// stage shakes the camera.
    place: [Option<f32>; 3],
    #[row(skip = 1)]
    looping: Option<u8>,
    when: Option<u8>,
}

/// When an effect starts, by how the stage of damage changes [F OpenVSRO, e404152d5].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// At every change, and when the structure first shows.
    Always,
    /// Only when the stage grows: the structure is hurt more than it was.
    Downgrade,
    /// Only when the stage shrinks: the structure is mended.
    Upgrade,
}

impl When {
    /// The column's 1 and 2; what is not of them counts as always.
    fn of(column: Option<u8>) -> Self {
        match column {
            Some(1) => When::Downgrade,
            Some(2) => When::Upgrade,
            _ => When::Always,
        }
    }
}

/// One effect of a stage of damage.
#[derive(Debug, Clone, PartialEq)]
pub struct StageEffect {
    /// An `.efp` of `Particles.pk2`, with forward slashes.
    pub path: String,
    /// Where it burns, in the model's own units.
    pub offset: [f32; 3],
    /// Whether it goes on until the stage changes. Else it plays once.
    pub looping: bool,
    pub when: When,
}

impl StageEffect {
    /// Whether it starts as the stage goes from `before` to `now`. `None` is the first stage that
    /// the structure shows.
    pub fn starts(&self, before: Option<usize>, now: usize) -> bool {
        match (self.when, before) {
            (When::Always, _) => true,
            (_, None) => false,
            (When::Downgrade, Some(before)) => now > before,
            (When::Upgrade, Some(before)) => now < before,
        }
    }
}

/// The sound of reaching a model stage.
#[derive(Debug, Clone, PartialEq)]
pub struct StageSound {
    /// Its handle in `effectsound.txt`.
    pub handle: String,
    /// Whether reaching the stage shakes the camera.
    pub shake: bool,
}

/// What one structure looks like.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StructLook {
    /// The `.bsr` of each model stage, with forward slashes. A blank one leaves the model as it is.
    pub models: [Option<String>; MODEL_STAGES],
    pub sounds: [Option<StageSound>; MODEL_STAGES],
    pub effects: [Vec<StageEffect>; DAMAGE_STAGES],
}

/// The looks of all structures, by the codename of their characterdata row.
#[derive(Debug, Clone, Default)]
pub struct StructEffects(HashMap<String, StructLook>);

impl StructEffects {
    pub fn parse(text: &str) -> Result<Self, LoadError> {
        let mut looks: HashMap<String, StructLook> = HashMap::new();
        let mut target: Option<String> = None;
        for row in Table::<StructEffectRow>::parse(text)?.into_rows() {
            if row.tag == "#TARGET" {
                target = row.what.map(|name| name.trim().to_owned());
                if let Some(name) = &target {
                    looks.entry(name.clone()).or_default();
                }
                continue;
            }
            let Some(look) = target.as_ref().and_then(|name| looks.get_mut(name)) else {
                continue;
            };
            let stage = row
                .what
                .as_deref()
                .and_then(|what| what.trim().parse::<usize>().ok());
            let Some(stage) = stage else {
                continue;
            };
            let path = row.path.map(|path| path.trim().replace('\\', "/"));
            let [x, y, z] = row.place;
            match (row.tag.as_str(), path) {
                ("#BSR", path) => {
                    if let Some(model) = look.models.get_mut(stage) {
                        *model = path;
                    }
                }
                ("#SOUND", Some(handle)) => {
                    if let Some(sound) = look.sounds.get_mut(stage) {
                        let shake = x.is_some_and(|shake| shake > 0.0);
                        *sound = Some(StageSound { handle, shake });
                    }
                }
                ("#EFFECT", Some(path)) => {
                    if let Some(effects) = look.effects.get_mut(stage) {
                        effects.push(StageEffect {
                            path,
                            offset: [x, y, z].map(|axis| axis.unwrap_or(0.0)),
                            looping: row.looping.is_some_and(|looping| looping > 0),
                            when: When::of(row.when),
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(Self(looks))
    }

    pub fn get(&self, codename: &str) -> Option<&StructLook> {
        self.0.get(codename)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// Rows of the user's `atstructeffect.txt`, tabs and all: the two lines that name `when`,
    /// the models and sounds of the guard tower with a flame and a bomb of it, then a gate.
    const SAMPLE: &str = "downgrade=1\n\
upgrade=2\t\n\
#TARGET\tSTRUCTURE_GUARD_TOWER_01\t\t\t\t\t\t\t\t\n\
#BSR\t0\tres\\artifact\\guild\\guard tower\\guard_tower.bsr\t\t\t\t\t\t\t\n\
#BSR\t1\tres\\artifact\\guild\\guard tower\\guard_tower_dmg_00.bsr\t\t\t\t\t\t\t\n\
#BSR\t2\tres\\artifact\\guild\\guard tower\\guard_tower_destory.bsr\t\t\t\t\t\t\t\n\
#SOUND\t1\tSND_STRUCT1\t1\t\t\t\t\t\t\n\
#SOUND\t2\tSND_STRUCT2\t2\t\t\t\t\t\t\n\
#EFFECT\t1\tmap\\guild\\structure_damage_fire_b.efp\t-60\t4.6\t-17\t0\t1\t0\t\n\
#EFFECT\t5\tmap\\guild\\structure_distroy_bomb_a.efp\t0\t210.4\t-0.4\t0\t0\t1\t\n\
#TARGET\tSTRUCTURE_BIG_GATE_JA_01\t\t\t\t\t\t\t\t\n\
#BSR\t0\tres\\bldg\\guild\\jangan\\big_gate_ja.bsr\t\t\t\t\t\t\t\n\
#BSR\t1\tres\\bldg\\guild\\jangan\\big_gate_ja.bsr\t\t\t\t\t\t\t\n\
#BSR\t2\tres\\bldg\\guild\\jangan\\big_gate_ja_destroy.bsr\t\t\t\t\t\t\t\n\
#SOUND\t2\tSND_STRUCT2\t1\t\t\t\t\t\t\n";

    #[test]
    fn a_block_gives_the_models_sounds_and_effects_of_one_structure() {
        let looks = StructEffects::parse(SAMPLE).unwrap();
        let tower = looks.get("STRUCTURE_GUARD_TOWER_01").unwrap();
        let broken = "res/artifact/guild/guard tower/guard_tower_destory.bsr";
        assert_eq!(tower.models[2].as_deref(), Some(broken));
        let sound = tower.sounds[1].as_ref().unwrap();
        assert_eq!((sound.handle.as_str(), sound.shake), ("SND_STRUCT1", true));
        let fire = &tower.effects[1][0];
        assert_eq!(fire.offset, [-60.0, 4.6, -17.0]);
        assert_eq!((fire.looping, fire.when), (true, When::Always));
        let bomb = &tower.effects[5][0];
        assert_eq!((bomb.looping, bomb.when), (false, When::Downgrade));

        // A gate has no flames, and a sound for its broken stage only.
        let gate = looks.get("STRUCTURE_BIG_GATE_JA_01").unwrap();
        assert!(gate.effects.iter().all(Vec::is_empty));
        assert_eq!(
            gate.sounds.each_ref().map(Option::is_some),
            [false, false, true]
        );
    }

    #[test]
    fn an_effect_starts_by_how_the_stage_changes() {
        let effect = |when| StageEffect {
            path: String::new(),
            offset: [0.0; 3],
            looping: false,
            when,
        };
        // What a structure shows first, only what is always started.
        assert!(effect(When::Always).starts(None, 3));
        assert!(!effect(When::Downgrade).starts(None, 3));
        assert!(effect(When::Downgrade).starts(Some(2), 3));
        assert!(!effect(When::Downgrade).starts(Some(4), 3));
        assert!(effect(When::Upgrade).starts(Some(4), 3));
        assert!(!effect(When::Upgrade).starts(Some(2), 3));
    }
}
