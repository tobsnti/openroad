//! skilldata.txt — the skill reference table (id → codename, icon, display
//! name, activity class, leveling requirements). Same shard scheme as
//! itemdata: a master `skilldata.txt` lists the `skilldata_5000.txt`-style
//! shards, rows are tab-separated with the id in column 1. Column semantics
//! verified against the v1.188 corpus: activity (col 8) is 0 = passive,
//! 1 = instant/auto self-skill (imbues, GYEONGGONG, potion skills),
//! 2 = normal castable skill (all attacks, buffs, chain steps). Skill levels
//! of one skill share a `basic_group` codename (col 5, the join key into
//! skilleffect.txt) and a `group_id` (col 2, what prereq columns reference);
//! `basic_level` (col 7) orders the ladder. Trailing columns from 69 on are
//! a fourcc-tagged parameter stream (`'att'`, `'dura' <ms>`, ...).

#[cfg(feature = "bevy")]
use bevy::asset::Asset;
#[cfg(feature = "bevy")]
use bevy::prelude::TypePath;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::LazyLock;

use crate::{LoadError, Row, Table};

#[cfg_attr(feature = "bevy", derive(Asset, TypePath))]
#[derive(Debug, Clone)]
pub struct SkillData(pub HashMap<i32, SkillDataRow>);

/// One row of a `skilldata_*.txt` shard: the columns the game reads, named
/// once here; the accessors below give them their types and meaning.
#[derive(Debug, Clone, Row)]
#[row(
    files = [
        "skilldata_5000.txt",
        "skilldata_10000.txt",
        "skilldata_15000.txt",
        "skilldata_20000.txt",
        "skilldata_25000.txt",
        "skilldata_30000.txt",
        "skilldata_35000.txt"
    ],
    columns = 118
)]
pub struct SkillDataRow {
    #[row(skip = 1, key)]
    id: u32,
    group_id: i64,
    code_name: String,
    #[row(skip = 1)]
    basic_group: String,
    original: i64,
    basic_level: i64,
    activity: i64,
    chain_code: i64,
    #[row(skip = 1)]
    preparing_time: i64,
    casting_time: i64,
    action_duration: i64,
    reuse_delay: i64,
    #[row(skip = 1)]
    action_flying_speed: i64,
    #[row(skip = 1)]
    action_overlap: i64,
    action_auto_attack_type: i64,
    #[row(skip = 1)]
    action_range: i64,
    target_required: i64,
    #[row(skip = 3)]
    target_group_self: i64,
    target_group_ally: i64,
    target_group_party: i64,
    target_group_enemy_monster: i64,
    target_group_enemy_player: i64,
    #[row(skip = 2)]
    target_select_dead_body: i64,
    req_mastery1: i64,
    req_mastery2: i64,
    req_mastery_level1: i64,
    #[row(skip = 1)]
    req_str: i64,
    req_int: i64,
    req_skill_groups: [i64; 3],
    req_skill_levels: [i64; 3],
    req_learn_sp: i64,
    req_learn_race: i64,
    #[row(skip = 2)]
    req_cast_weapon1: i64,
    req_cast_weapon2: i64,
    consume_hp: i64,
    consume_mp: i64,
    #[row(skip = 3)]
    ui_tab: i64,
    ui_page: i64,
    ui_column: i64,
    ui_row: i64,
    icon_path: String,
    name_str_id: String,
    #[row(skip = 1)]
    tooltip_desc_id: String,
    study_desc_id: String,
    ai_attack_chance: i64,
    ai_type: i64,
    column_68: i64,
    params: [i64; 49],
}

impl SkillData {
    /// One `skilldata_*.txt` shard, keyed by the id column.
    pub fn parse_shard(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<SkillDataRow>::parse(content)?.into_rows();
        Ok(Self(
            rows.into_iter().map(|row| (row.id as i32, row)).collect(),
        ))
    }

    /// The basic attack of each weapon type (TypeID4; bare hands are type 1,
    /// which only the punch names): the player skill (`SKILL_`) of level 1 that
    /// is cast, stays out of the skill book (tab 255), needs no mastery level,
    /// and names the type among its cast weapons. The original names its basic
    /// attacks by their codes [V original server]; this rule needs no list of
    /// names. In the user's data it finds one row for each of 15 types, 13 rows
    /// in all, as sword and spear serve two types each. Should two rows name one
    /// type, the lower id wins; 255 is "any second weapon", no type.
    pub fn basic_attacks(&self) -> HashMap<u8, i32> {
        let mut index = HashMap::new();
        for (&id, row) in self.iter() {
            let basic = row.code_name().starts_with("SKILL_")
                && row.basic_level() == 1
                && row.activity() == 2
                && row.ui_grid().is_none()
                && row.mastery_req().is_none_or(|(_, level)| level == 0);
            let Some((first, second)) = row.required_weapons().filter(|_| basic) else {
                continue;
            };
            for kind in [first, second].into_iter().filter(|&kind| kind != 255) {
                let entry = index.entry(kind).or_insert(id);
                *entry = (*entry).min(id);
            }
        }
        index
    }
}

impl Deref for SkillData {
    type Target = HashMap<i32, SkillDataRow>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl SkillDataRow {
    /// Per-level codename (col 3), e.g. `SKILL_CH_SWORD_SMASH_A_01`.
    pub fn code_name(&self) -> &String {
        &self.code_name
    }

    /// UI icon of the skill as an asset path (`media://icon/...`), or `None`
    /// when the column is empty or a placeholder.
    pub fn icon_path(&self) -> Option<String> {
        authored(&self.icon_path).map(|path| crate::media_path(&format!("icon/{path}")))
    }

    /// Key of the skill's display name in the textdata name tables (`SN_*`).
    pub fn name_key(&self) -> Option<&str> {
        authored(&self.name_str_id)
    }

    /// Skill id (col 1).
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Skill group id (col 2) — shared by all levels of one skill and what
    /// the prereq columns of other skills reference.
    pub fn group_id(&self) -> i32 {
        self.group_id as i32
    }

    /// Level-less group codename (col 5), e.g. `SKILL_CH_SWORD_SMASH_A` —
    /// the join key into skilleffect.txt's aniset table.
    pub fn basic_group(&self) -> Option<&str> {
        authored(&self.basic_group)
    }

    /// The id of the skill that this one is a copy of (col 6), as most of the skills of
    /// monsters are: it is what the copy looks and sounds like [F OpenVSRO, e404152d5].
    pub fn original(&self) -> Option<u32> {
        u32::try_from(self.original).ok().filter(|id| *id != 0)
    }

    /// Skill level within its group ladder (1-based).
    pub fn basic_level(&self) -> u8 {
        self.basic_level as u8
    }

    /// Activity class: 0 = passive, 1 = instant/auto self-skill,
    /// 2 = normal castable skill.
    pub fn activity(&self) -> u8 {
        self.activity as u8
    }

    /// Whether the skill can be triggered by the player (activity 1 or 2).
    pub fn is_castable(&self) -> bool {
        matches!(self.activity(), 1 | 2)
    }

    /// Whether this row is the entry point of a learnable skill ladder:
    /// level 1, has an icon, and belongs to a mastery.
    pub fn is_learnable_root(&self) -> bool {
        self.basic_level() == 1 && self.icon_path().is_some() && self.mastery_req().is_some()
    }

    /// Chain code (col 9): the skill id of the NEXT segment of a combo,
    /// `None` on standalone skills and on the last segment of a chain.
    /// Consumed by `plugins::skills::cast::advance_chain_casts`.
    pub fn chain_code(&self) -> Option<i32> {
        match self.chain_code {
            0 => None,
            code => Some(code as i32),
        }
    }

    /// Pre-cast wind-up in milliseconds (col 11); together with
    /// [`Self::casting_time_ms`] this is the charge phase (ready animation +
    /// READY emissions) before the shot fires.
    pub fn preparing_time_ms(&self) -> u32 {
        self.preparing_time as u32
    }

    /// Cast wind-up in milliseconds (col 12).
    pub fn casting_time_ms(&self) -> u32 {
        self.casting_time as u32
    }

    /// Action duration in milliseconds (col 13) — roughly the shot animation.
    pub fn action_duration_ms(&self) -> u32 {
        self.action_duration as u32
    }

    /// Reuse delay (cooldown) in milliseconds (col 14).
    pub fn reuse_delay_ms(&self) -> u32 {
        self.reuse_delay as u32
    }

    /// Projectile flight speed in world units/sec (col 16,
    /// Action_FlyingSpeed); `None` when 0 = instant / no projectile.
    /// Corpus: 400 on bow/crossbow skills, 100-500 elsewhere.
    pub fn flying_speed(&self) -> Option<f32> {
        match self.action_flying_speed {
            0 => None,
            speed => Some(speed as f32),
        }
    }

    /// Auto-attack behaviour after the cast (col 19, Action_AutoAttackType):
    /// 0 = none (buffs), 1 = resume auto-attacking the target (most
    /// attacks), 2 = unverified variant on bow normal/call skills.
    pub fn auto_attack_type(&self) -> u8 {
        self.action_auto_attack_type as u8
    }

    /// Cast range in world units (col 21, Action_Range); `None` when 0,
    /// which on player weapon attacks means "use the equipped weapon's
    /// range".
    pub fn action_range(&self) -> Option<f32> {
        match self.action_range {
            0 => None,
            range => Some(range as f32),
        }
    }

    /// Whether casting needs a target entity (col 22).
    pub fn target_required(&self) -> bool {
        self.target_required != 0
    }

    /// Whether the skill applies to the caster (col 26).
    pub fn targets_self(&self) -> bool {
        self.target_group_self != 0
    }

    /// Whether the skill applies to hostile monsters or players (cols 29/30). The 18 rows with
    /// `'lkdh'` name both beside friends, but as they do no harm the original refuses them on
    /// who may be attacked [F OpenVSRO, e404152d5].
    pub fn targets_enemy(&self) -> bool {
        let enemy = self.target_group_enemy_monster != 0 || self.target_group_enemy_player != 0;
        enemy && !self.carries("lkdh")
    }

    /// Whether the skill is for a foe that is a character, or for one that is none: a few rows
    /// name only one of both (cols 30 and 29).
    pub fn is_for(&self, character: bool) -> bool {
        let others = self.target_group_enemy_monster != 0;
        let characters = self.target_group_enemy_player != 0;
        others == characters || characters == character
    }

    /// Whether the skill lands on friendly characters (cols 27/28,
    /// TargetGroup_Ally / TargetGroup_Party) — heals, resurrections and
    /// buffs castable on others.
    pub fn targets_ally(&self) -> bool {
        self.target_group_ally != 0 || self.target_group_party != 0
    }

    /// Whether those friendly characters are of the caster's party alone (col 28
    /// without 27).
    pub fn targets_party_only(&self) -> bool {
        self.target_group_party != 0 && self.target_group_ally == 0
    }

    /// Whether the target must be a dead body (col 33,
    /// TargetEtc_SelectDeadBody) — resurrection skills.
    pub fn targets_dead(&self) -> bool {
        self.target_select_dead_body != 0
    }

    /// Required mastery and mastery level to learn (cols 34/36); `None` for
    /// rows outside a mastery (system/NPC skills).
    pub fn mastery_req(&self) -> Option<(u32, u32)> {
        match self.req_mastery1 {
            0 => None,
            mastery => Some((mastery as u32, self.req_mastery_level1 as u32)),
        }
    }

    /// The skill's two masteries, ReqCommon_Mastery1 and 2 (cols 34/35), 0 for
    /// none.
    pub fn masteries(&self) -> (u32, u32) {
        (self.req_mastery1 as u32, self.req_mastery2 as u32)
    }

    /// Required previously-learned skill as (group id, level) — the group id
    /// references col 2 of the prerequisite ladder (cols 40/43).
    pub fn skill_prereq(&self) -> Option<(i32, u8)> {
        self.skill_prereqs().next()
    }

    /// All prerequisite skills as (group id, level) — up to three, from the
    /// paired column blocks 40-42 (groups) / 43-45 (levels). The second slot
    /// is used by ~900 rows, so branch chaining and learn checks must
    /// consider more than the first.
    pub fn skill_prereqs(&self) -> impl Iterator<Item = (i32, u8)> + '_ {
        (0..3).filter_map(|slot| match self.req_skill_groups[slot] {
            0 => None,
            group => Some((group as i32, self.req_skill_levels[slot] as u8)),
        })
    }

    /// SP cost to learn this level (col 46).
    pub fn sp_cost(&self) -> u32 {
        self.req_learn_sp as u32
    }

    /// STR and INT a character needs to learn this level (cols 38/39).
    pub fn stat_reqs(&self) -> (u32, u32) {
        (self.req_str as u32, self.req_int as u32)
    }

    /// Who may learn it (col 47): 0 Chinese, 1 European, 3 both. In the
    /// user's data every learnable row with 0 is a `SKILL_CH_*` (2169) and
    /// every one with 1 a `SKILL_EU_*` (3238); 3 is on 718, mostly item, mall,
    /// fortress and quest skills. That 3 admits both races is
    /// [F aegiscore, 076c63663].
    pub fn race(&self) -> u8 {
        self.req_learn_race as u8
    }

    /// Weapon classes (item tid4) the skill can be cast with — cols 50/51,
    /// `255` = unrestricted. Corpus-verified: sword skills carry (2,3) =
    /// sword+blade, spear (4,5), bow (6,255); EU 7=1h sword, 8=2h sword,
    /// 9=dual axe, 10=warlock rod, 11=staff, 12=crossbow, 13=dagger,
    /// 14=harp, 15=cleric rod.
    pub fn required_weapons(&self) -> Option<(u8, u8)> {
        let w1 = self.req_cast_weapon1 as u8;
        let w2 = self.req_cast_weapon2 as u8;
        (w1 != 255 && w1 != 0).then_some((w1, w2))
    }

    /// HP consumed per cast (col 52, Consume_HP); nonzero on ~11 rows
    /// corpus-wide.
    pub fn hp_cost(&self) -> u32 {
        self.consume_hp as u32
    }

    /// MP consumed per cast (col 53, the Consume_MP slot of the 52-56
    /// Consume_* block). 0 on passives and on chain CONTINUATION sub-steps —
    /// only the priced chain entry step carries the cost.
    pub fn mp_cost(&self) -> u32 {
        self.consume_mp as u32
    }

    /// The vanilla skill window's native placement of this skill (cols
    /// 57-60: UI_SkillTab, Page, Column, Row); `None` when the tab is 255 =
    /// hidden (monster/NPC rows). Corpus (Bicheon): the smash ladder sits at
    /// column 0 rows 0-5, chains column 1, shield column 2, …
    pub fn ui_grid(&self) -> Option<(u8, u8, u8, u8)> {
        let tab = self.ui_tab as u8;
        (tab != 255).then(|| {
            (
                tab,
                self.ui_page as u8,
                self.ui_column as u8,
                self.ui_row as u8,
            )
        })
    }

    /// The place of the skill on the strip of a devil's spirit; `None` is the next one
    /// `[F OpenVSRO, e404152d5: CIFEquipment::SetAvatarSlotItem]`.
    pub fn ui_row(&self) -> Option<u8> {
        u8::try_from(self.ui_row).ok().filter(|row| *row != 255)
    }

    /// Key of the skill's learn/study description (`SN_*_STUDY`, col 65) in
    /// the textdata name tables; `None` for the `xxx` placeholder.
    pub fn study_key(&self) -> Option<&str> {
        authored(&self.study_desc_id)
    }

    /// Key of the skill's tooltip description (`SN_*_TT_DESC`) in the
    /// textdata name tables.
    pub fn tooltip_key(&self) -> Option<&str> {
        authored(&self.tooltip_desc_id)
    }

    /// The parameters of the row (columns 69 to 117) in its order: each key
    /// with its arguments. Between them 1,405 rows of the user's skilldata
    /// have a 0.
    pub fn params(&self) -> impl Iterator<Item = (&'static str, &[i64])> {
        let mut rest = &self.params[..];
        std::iter::from_fn(move || {
            let keyed = |(at, number): (usize, &i64)| Some((at, key_of(*number)?));
            let (at, (key, count)) = rest.iter().enumerate().find_map(keyed)?;
            let behind = &rest[at + 1..];
            let (args, behind) = behind.split_at(count.min(behind.len()));
            rest = behind;
            Some((key, args))
        })
    }

    /// The arguments of the parameter `key`: the last one's where the row has
    /// it twice, as 136 rows have `'dura'` [F OpenVSRO, e404152d5].
    pub fn param(&self, key: &str) -> Option<&[i64]> {
        if !self.carries(key) {
            return None;
        }
        let own = self.params().filter(|(k, _)| *k == key);
        own.last().map(|(_, args)| args)
    }

    /// The first argument of a parameter.
    pub fn param_after(&self, tag: &str) -> Option<i64> {
        self.param_arg(tag, 0)
    }

    /// Action_Overlap (column 18); a value that is no `u32` reads as 0.
    pub fn action_overlap(&self) -> u32 {
        u32::try_from(self.action_overlap).unwrap_or(0)
    }

    /// The weight a monster chooses the skill with among its own (col 66,
    /// AI_AttackChance): 100 for 726 of the 770 attacks of the monsters in
    /// `npcpos.txt`.
    pub fn ai_attack_chance(&self) -> u32 {
        u32::try_from(self.ai_attack_chance).unwrap_or(0)
    }

    /// What a monster has the skill for (col 67), a letter: most are `P`; `S`
    /// it casts on itself when it appears, `D` when it dies [F OpenVSRO,
    /// e404152d5].
    pub fn ai_type(&self) -> u8 {
        u8::try_from(self.ai_type).unwrap_or(0)
    }

    /// Column 68, unnamed here; the server reads 3 in it as an imbue.
    pub fn column_68(&self) -> i64 {
        self.column_68
    }

    /// Whether the parameter stream holds the fourcc `tag` anywhere, as a tag
    /// or as an argument: `'MAAT'` only ever stands as the argument of
    /// `'getv'`.
    pub fn carries(&self, tag: &str) -> bool {
        fourcc(tag).is_some_and(|tag| self.params.contains(&tag))
    }

    /// Whether a hit of it can leave one of the [`STATES`] on its target.
    pub fn leaves_states(&self) -> bool {
        let state = |key| STATES.iter().any(|(state, ..)| *state == key);
        self.params().any(|(key, _)| state(key))
    }

    /// The helpers a monster calls with it (`'ssou'`, up to nine groups): of which model and
    /// class, and how many at least and at most [F OpenVSRO, e404152d5]. The groups of 55
    /// robbers and hunters say at most none: those are left out.
    pub fn helpers(&self) -> impl Iterator<Item = (u32, u8, u32, u32)> + '_ {
        let groups = self.param("ssou").unwrap_or_default().chunks_exact(4);
        groups.take(9).filter_map(|group| {
            let [model, class, least, most] = group else {
                return None;
            };
            let number = |value: &i64| u32::try_from(*value).ok();
            let model = number(model).filter(|model| *model != 0)?;
            let most = number(most).filter(|most| *most != 0)?;
            Some((model, (*class & 0xF) as u8, number(least)?, most))
        })
    }

    /// How it hides who has it (`'hide'`), or what it lets see through, its holder (`'dtt'`) or
    /// everybody who looks at him (`'dttp'`).
    pub fn veil(&self, key: &str) -> Option<Veil> {
        let whole = |n: i64| u32::try_from(n).ok();
        match self.param(key) {
            Some(&[kinds, level, ..]) => Some(Veil {
                kinds: whole(kinds)?,
                level: whole(level)?,
            }),
            _ => None,
        }
    }

    /// The shape that a monster has from this skill on (`'msch'`), see [`shape`].
    pub fn turns_into(&self) -> Option<u8> {
        self.param_after("msch").and_then(shape)
    }

    /// As whom who has it goes about (`'msch'`).
    pub fn masks(&self) -> Option<Masks> {
        let level = |n: i64| u8::try_from(n).ok();
        match *self.param("msch")? {
            [1, ..] => Some(Masks::Monster),
            [2, most, ..] => Some(Masks::Character(level(most)?)),
            [3, most, ..] => Some(Masks::Anybody(level(most)?)),
            _ => None,
        }
    }

    /// What this passive skill sets the value `name` to (`'setv'`): the skills it changes
    /// name that in their `'getv'` [F OpenVSRO, e404152d5].
    pub fn sets(&self, name: &str) -> Option<i64> {
        let name = fourcc(name)?;
        self.params().find_map(|(key, args)| match *args {
            [set, to, _] if key == "setv" && set == name => Some(to),
            _ => None,
        })
    }

    /// The `n`-th argument after a fourcc parameter tag, 0 being the one
    /// right after it.
    pub fn param_arg(&self, tag: &str, n: usize) -> Option<i64> {
        self.param(tag)?.get(n).copied()
    }

    /// The hits one use lands on its target: the second argument of `'mc'`,
    /// one for a row without it. The first argument is 2 in every one of the
    /// 25,577 rows that carry `'mc'`. On the wire [V capture, peer vSRO],
    /// `SKILL_CH_SWORD_BASE_01` (`'mc' 2 2`) landed two hits in all 4,551
    /// captured swings, `MSKILL_CH_MANGNYANG_ATTACK01` (`'mc' 2 1`) one in
    /// 17, `MSKILL_CH_MANGNYANG_ATTACK02` (`'mc' 2 2`) two in 7, and the
    /// spear's and the fist's basic attacks, without `'mc'`, one in 203.
    /// One attack of the user's skilldata, `MSKILL_EVENT_PANDORA_ATTACK01`, has
    /// `'mc' 2 0`; what a 0 there means is [U], and this reads it as 0.
    pub fn hit_count(&self) -> u8 {
        self.param_arg("mc", 1)
            .and_then(|hits| u8::try_from(hits).ok())
            .unwrap_or(1)
    }

    /// The share of the attacker's power one hit deals, in percent: the
    /// second argument of `'att'` (`'att' <kind> <pct> <min> <max> <x>`, as
    /// [`Self::stat_lines`] reads it).
    pub fn attack_percent(&self) -> Option<i64> {
        self.param_arg("att", 1)
    }

    /// How long the skill's effect lasts, in ms (`'dura'`). The table writes the
    /// number signed: 142 rows of the user's skilldata have -1,875,767,296, the
    /// 28 days `SKILL_MALL_PRE_APRU_4W_01` has in its name.
    pub fn duration_ms(&self) -> Option<u32> {
        Some(self.param_after("dura")? as u32)
    }

    /// The lines the original's tooltip has for the parameters read here (attack
    /// power, critical, duration, ...) [F OpenVSRO, e404152d5]; a number that is
    /// 0 has none. A chain, whose steps `skill` looks up, has the mean of their
    /// attacks, all their hits and the effects of each. `text` looks a name up in
    /// `textuisystem.txt`, with the word for it if the file lacks it. A space
    /// parts every number from the word behind it, which the original has in some
    /// lines only ("28Day"), and the hits that have an effect stand behind its
    /// chance, where the original has them in three places.
    pub fn stat_lines<'a>(
        &'a self,
        skill: impl Fn(i32) -> Option<&'a Self>,
        text: impl Fn(&'static str, &'static str) -> &'a str,
    ) -> Vec<String> {
        let steps = std::iter::successors(Some(self), |step| skill(step.chain_code()?));
        let steps: Vec<_> = steps.collect();
        let line = |name: &str, number: i64, unit: &str, what: &str| {
            (number != 0).then(|| format!("{name} {number}{unit} {what}"))
        };
        let more = text("PARAM_INCREASE", "increase");
        // the hits of the steps that have `key`
        let hits = |key: &str| -> u32 {
            let having = steps.iter().filter(|step| step.param(key).is_some());
            having.map(|step| u32::from(step.hit_count())).sum()
        };
        // the chance of an effect and, of a skill's several hits, those that have it
        let odds = |key: &str, pct: i64| match hits("att") {
            0 | 1 => format!("{pct}%"),
            _ => format!("{pct}% {} {}", hits(key), text("UIIT_STT_COUNT", "times")),
        };
        // the kind of an attack has the bit 4 if it is physical, else 8
        let power = |kind: i64| match kind & 4 {
            0 => text("PARAM_MA", "Magical attack power"),
            _ => text("PARAM_PA", "Physical attack power"),
        };
        // 46 of the 475 chains have an effect that only a later step brings
        let later = steps[1..].iter().flat_map(|step| step.params());
        let later = later.filter(|(key, _)| self.param(key).is_none());
        let mut lines = Vec::new();
        for (key, args) in self.params().chain(later) {
            let arg = |n: usize| args.get(n - 1).copied().unwrap_or(0);
            // <flat> <pct>
            let rate = |name: &str| {
                let (flat, pct) = (line(name, arg(1), "", more), line(name, arg(2), "%", more));
                flat.into_iter().chain(pct)
            };
            match key {
                // 'att' <kind> <pct> <min> <max> <x>, which no row with 'mc' lacks
                "att" => {
                    let mean = |n| {
                        let all = steps.iter().filter_map(|step| step.param_arg("att", n));
                        all.sum::<i64>() / steps.len() as i64
                    };
                    let (name, pct, min, max) = (power(arg(1)), mean(1), mean(2), mean(3));
                    if min != 0 && max != 0 {
                        lines.push(format!("{name} {min}~{max} ({pct}%)"));
                    }
                    let hits = hits(key);
                    if hits > 1 {
                        let name = text("PARAM_MC_COUNT", "Consecutive hits");
                        let times = text("UIIT_STT_COUNT", "times");
                        lines.push(format!("{name} {hits} {times}"));
                    }
                }
                // of two the last counts (`param`)
                "dura" if self.param(key) == Some(args) => {
                    lines.extend(self.duration_ms().map(|ms| duration_line(ms, &text)));
                }
                "cr" => lines.extend(rate(text("PARAM_CRITICAL", "Critical"))),
                "hr" => lines.extend(rate(text("PARAM_HR", "Hit rate"))),
                "er" => lines.extend(rate(text("PARAM_ER", "Parry rate"))),
                // 'ru' <reach>, 10 to the metre
                "ru" if arg(1) != 0 => {
                    let name = text("PARAM_RU", "Attack distance");
                    lines.push(format!("{name} {:.1}m {more}", arg(1) as f64 / 10.0));
                }
                // 'defp' <phy> <mag> <x>
                "defp" => {
                    let physical = text("PARAM_PD", "Physical defense power");
                    let magical = text("PARAM_MD", "Magical defense power");
                    lines.extend(line(physical, arg(1), "", more));
                    lines.extend(line(magical, arg(2), "", more));
                }
                // 'heal' <hp> <hp%> <mp> <mp%>
                "heal" => {
                    let recovery = text("PARAM_RECOVERY", "recovery");
                    let (hp, mp) = (text("PARAM_HP", "HP"), text("PARAM_MP", "MP"));
                    lines.extend(line(hp, arg(1), "", recovery));
                    lines.extend(line(hp, arg(2), "%", recovery));
                    lines.extend(line(mp, arg(3), "", recovery));
                    lines.extend(line(mp, arg(4), "%", recovery));
                }
                // 'summ' <lifetime_ms> <10> <3500> <power>: the attack hawk,
                // whose rows all have 'dura' too
                "summ" => lines.push(format!("{} {}", power(4), arg(4))),
                // 'da' <pct>: against a target on the ground, with 'reqc' only there
                "da" => {
                    let name = text("PARAM_DA", "Down-attack damage");
                    let only = text("PARAM_SKILL_ABILITY_NST", "(only)");
                    let more = match self.param("reqc") {
                        Some(_) => format!("{more} {only}"),
                        None => more.into(),
                    };
                    lines.extend(line(name, arg(1) - 100, "%", &more));
                }
                // 'kb' <prob%> <x>
                "kb" => {
                    let name = text("PARAM_KB", "Knock-back probability");
                    lines.push(format!("{name} {}", odds(key, arg(1))));
                }
                // 'ko' <level> <prob%>
                "ko" => {
                    let name = text("PARAM_KO", "Knock-down");
                    let level = format!("{} {}", text("UIIT_STT_LEVEL_LV", "Lv"), arg(1));
                    lines.push(format!("{name} {} ({level})", odds(key, arg(2))));
                }
                _ => lines.extend(state_line(key, arg, &odds(key, arg(2)), &text)),
            }
        }
        lines
    }
}

/// What hides someone, or sees through that [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Veil {
    /// The bits of the kinds: 1 for the stealth of a rogue, 2 for the invisibility of a
    /// wizard, 4 for a trap.
    pub kinds: u32,
    pub level: u32,
}

impl Veil {
    /// Whether who sees through this sees through `other`.
    pub fn covers(self, other: Veil) -> bool {
        self.kinds & other.kinds != 0 && self.level >= other.level
    }
}

/// As whom somebody goes about, by the first number of a skill's `'msch'`
/// [F OpenVSRO, e404152d5]. The 4 of the clerics changes no looks, and 5 and 6 are a
/// [`shape`] of a monster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Masks {
    /// As the monster that the item used was made of.
    Monster,
    /// As the character it is cast on, of this level at most.
    Character(u8),
    /// As somebody of this level at most, whom every client makes up by itself.
    Anybody(u8),
}

/// Which of the shapes of a monster `number` stands for, in a skill (`'msch'`) and in a spawn:
/// 1 for the second and 2 for the third [F OpenVSRO, e404152d5].
pub fn shape(number: i64) -> Option<u8> {
    match number {
        5 => Some(1),
        6 => Some(2),
        _ => None,
    }
}

/// A text column trimmed, `None` when empty or the `xxx` / `0` placeholder.
fn authored(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty() && value != "xxx" && value != "0").then_some(value)
}

/// The states a hit can leave on its target: the parameter, its name in
/// `textuisystem.txt` and a word for it [F OpenVSRO, e404152d5].
const STATES: [(&str, &str, &str); 22] = [
    // <effect> <prob%>, of which 'bu' tells its third, the level, too
    ("fz", "PARAM_FZ", "Freezing"),
    ("fb", "PARAM_FB", "Frostbite"),
    ("es", "PARAM_ES", "Electric shock"),
    ("bu", "PARAM_BU", "Burn"),
    ("ps", "PARAM_PS", "Poison"),
    // <duration_ms> <prob%> <level>
    ("se", "PARAM_SLEEP", "Sleep"),
    ("rt", "PARAM_ROOT", "Root"),
    ("sl", "PARAM_SLOW", "Slow"),
    ("fe", "PARAM_FEAR", "Fear"),
    ("my", "PARAM_MYOPIA", "Myopia"),
    ("bl", "PARAM_BLOOD", "Bleed"),
    ("dn", "PARAM_DN", "Darkness"),
    ("st", "PARAM_STUN", "Stun"),
    ("ds", "PARAM_DISEASE", "Disease"),
    ("ca", "PARAM_CHAOS", "Chaos"),
    ("cssr", "PARAM_CURSE_STR", "STR curse"),
    ("csit", "PARAM_CURSE_INT", "INT curse"),
    ("cspd", "PARAM_CURSE_PD", "Physical defense curse"),
    ("csmd", "PARAM_CURSE_MD", "Magical defense curse"),
    ("cshp", "PARAM_CURSE_HP", "HP curse"),
    ("csmp", "PARAM_CURSIE_MP", "MP curse"),
    // the time bomb, without a duration
    ("tb", "PARAM_TIME_BOMB", "Time bomb"),
];

/// The line of the state `key`, `None` if it is none of [`STATES`].
fn state_line<'a>(
    key: &str,
    arg: impl Fn(usize) -> i64,
    odds: &str,
    text: impl Fn(&'static str, &'static str) -> &'a str,
) -> Option<String> {
    let (_, name, word) = STATES.iter().find(|(state, ..)| *state == key)?;
    let name = text(name, word);
    let chance = format!("{} {odds}", text("UIIT_STT_PROBABILITY", "chance"));
    let effect = format!("{} {}", text("PARAM_POWER", "effect"), arg(1));
    let grade = format!("{} {}", arg(3), text("UIIT_STT_GRADE", "level"));
    Some(match key {
        "fz" | "fb" | "es" | "ps" => format!("{name} {chance} ({effect})"),
        "bu" => {
            let lv = text("UIIT_STT_LEVEL_LV", "Lv");
            format!("{name} {chance} ({effect}, {lv} {})", arg(3))
        }
        "tb" => format!("{name} {grade} ({chance})"),
        _ => {
            let (seconds, second) = (arg(1) as f64 / 1000.0, text("PARAM_SECOND", "seconds"));
            format!("{name} {grade} ({chance}, {seconds:.1} {second})")
        }
    })
}

/// How long a skill's effect lasts: with one decimal below ten seconds, and in
/// days from a day on, which are whole ones in the user's skilldata (3, 21, 28).
fn duration_line<'a>(ms: u32, text: impl Fn(&'static str, &'static str) -> &'a str) -> String {
    let name = text("PARAM_DURA", "Duration");
    let second = text("PARAM_SECOND", "seconds");
    match ms {
        0..10_000 => format!("{name} {:.1} {second}", f64::from(ms) / 1000.0),
        10_000..86_400_000 => format!("{name} {} {second}", ms / 1000),
        _ => format!("{name} {} {}", ms / 86_400_000, text("PARAM_DAY", "days")),
    }
}

/// The keys of a skill's parameters, by how many arguments follow each
/// [F OpenVSRO, e404152d5]; `'ssou'`, a monster's summons, takes the rest of
/// its row. All 30,661 rows of the user's skilldata read to their end with
/// them: no number is left over, and no argument is a key.
const KEYS: [(usize, &str); 8] = [
    (
        0,
        "ao bbuf cbuf efta eshp fitp hitm hntp lks2 nbuf nmf nmh php1 pmp1 reqn rpkt slcc \
         tctc trap",
    ),
    (
        1,
        "abnb alcu chcr ck cmcr cura da dcmp dcri dgmp dura gdr getv hst2 hst3 hste hwir \
         hwit lfst lkcp lkdd luck mscc msid mstc mwdt mwhh mwhs mwmh mwtt ovl2 pao pchr \
         pdm2 pdmg puls pwdt pwtt rcur reqa reqc rmut ru scls spi terd thld thrd tkss tpad \
         tpdd",
    ),
    (
        2,
        "abir apau apru ar atca bgra br cr curt dar defr dmgt dru dru2 dtnt dtt dttp er \
         esht expi expu fb fz hpi hr inti irgc kb ko lkag mc mcap mpi msch msr odar onff \
         pcdu pola reat reqi resu rhru saps spda stri tant tcmd tel2 tel3 tele tnt2 tran zb",
    ),
    (
        3,
        "bldr bu ca cnsm curl defp es fe hide lkdh lkdr ps real rt se setv skc sl st stns",
    ),
    (
        4,
        "csit csmd cspd cssr dmgr dn ds heal lnks mom my pmdg pmdp pmhp pmmp pw qest tb",
    ),
    (5, "att bl summ"),
    (6, "cshp csmp efr"),
    (usize::MAX, "ssou"),
];

/// [`KEYS`] by the number the row has for each, in the order of the numbers.
static ARGUMENTS: LazyLock<Vec<(i64, &str, usize)>> = LazyLock::new(|| {
    let keys = |(count, keys): (usize, &'static str)| {
        let numbered = move |key| Some((fourcc(key)?, key, count));
        keys.split(' ').filter_map(numbered)
    };
    let mut arguments: Vec<_> = KEYS.into_iter().flat_map(keys).collect();
    arguments.sort_unstable();
    arguments
});

/// The key that a row has `number` for, and how many arguments follow it.
fn key_of(number: i64) -> Option<(&'static str, usize)> {
    let at = ARGUMENTS.binary_search_by_key(&number, |(key, ..)| *key);
    let (_, key, count) = ARGUMENTS[at.ok()?];
    Some((key, count))
}

/// Encodes an ASCII tag (`att`, `dura`) as the big-endian integer the
/// skilldata parameter stream uses.
pub(crate) fn fourcc(tag: &str) -> Option<i64> {
    if tag.is_empty() || tag.len() > 4 || !tag.is_ascii() {
        return None;
    }
    Some(tag.bytes().fold(0i64, |acc, b| (acc << 8) | b as i64))
}

#[cfg(test)]
mod test {
    use super::*;

    fn row() -> SkillDataRow {
        let mut fields = vec![String::from("0"); 118];
        fields[1] = String::from("100");
        fields[2] = String::from("174");
        fields[3] = String::from("SKILL_CH_COLD_BINGBYEOK_B_01");
        fields[5] = String::from("SKILL_CH_COLD_BINGBYEOK_B");
        fields[7] = String::from("1");
        fields[8] = String::from("2");
        fields[12] = String::from("411");
        fields[14] = String::from("3000");
        fields[22] = String::from("1");
        fields[29] = String::from("1");
        fields[34] = String::from("273");
        fields[36] = String::from("7");
        fields[46] = String::from("2");
        fields[61] = String::from("skill\\china\\cold_bingbyeok_b.ddj");
        fields[62] = String::from("SN_SKILL_CH_COLD_BINGBYEOK_B");
        // fourcc parameter stream: 'dura' 6000, 'att' 8
        fields[69] = String::from("1685418593");
        fields[70] = String::from("6000");
        fields[71] = String::from("6386804");
        fields[72] = String::from("8");
        Table::<SkillDataRow>::parse(&fields.join("\t"))
            .unwrap()
            .into_rows()
            .remove(0)
    }

    #[test]
    fn icon_path_builds_media_icon_url() {
        assert_eq!(
            row().icon_path(),
            Some(String::from(
                "media://icon/skill/china/cold_bingbyeok_b.ddj"
            ))
        );
        // a placeholder yields no icon
        let mut placeholder = row();
        placeholder.icon_path = String::from("xxx");
        assert_eq!(placeholder.icon_path(), None);
    }

    #[test]
    fn name_key_and_codename() {
        assert_eq!(row().name_key(), Some("SN_SKILL_CH_COLD_BINGBYEOK_B"));
        assert_eq!(row().code_name(), "SKILL_CH_COLD_BINGBYEOK_B_01");
    }

    /// SKILL_CH_COLD_SHIELD_B_01 asks INT 150 (`skilldata_10000.txt:2384`);
    /// a European row says race 1.
    #[test]
    fn learning_asks_stats_and_a_race() {
        let mut shield = row();
        (shield.req_int, shield.req_learn_race) = (150, 1);
        assert_eq!((shield.stat_reqs(), shield.race()), ((0, 150), 1));
    }

    #[test]
    fn activity_classes() {
        assert!(row().is_castable());
        let mut passive = row();
        passive.activity = 0;
        assert!(!passive.is_castable());
        let mut instant = row();
        instant.activity = 1;
        assert!(instant.is_castable());
    }

    #[test]
    fn leveling_columns() {
        let row = row();
        assert_eq!(row.group_id(), 174);
        assert_eq!(row.basic_group(), Some("SKILL_CH_COLD_BINGBYEOK_B"));
        assert_eq!(row.basic_level(), 1);
        assert!(row.is_learnable_root());
        assert_eq!(row.mastery_req(), Some((273, 7)));
        assert_eq!(row.sp_cost(), 2);
        assert_eq!((row.stat_reqs(), row.race()), ((0, 0), 0));
        assert_eq!(row.skill_prereq(), None);
        assert_eq!(row.casting_time_ms(), 411);
        assert_eq!(row.reuse_delay_ms(), 3000);
        assert!(row.target_required());
        assert!(row.targets_enemy());
        assert!(!row.targets_self());
    }

    /// An attack's hits and share are the second arguments of `'mc'` and
    /// `'att'`, here as `MSKILL_CH_MANGNYANG_ATTACK01` has them (one hit on the
    /// wire); a row without `'mc'` lands one hit.
    #[test]
    fn hits_and_attack_share_come_from_the_parameters() {
        let mut attack = row();
        let stream = [6386804, 5, 200, 17, 19, 100, 28003, 2, 1];
        attack.params[..stream.len()].copy_from_slice(&stream);
        assert_eq!(
            (attack.hit_count(), attack.attack_percent()),
            (1, Some(200))
        );
        assert_eq!(row().hit_count(), 1);
    }

    #[test]
    fn weapon_and_consume_columns() {
        let mut row = row();
        // cols 50/51 = required cast weapons; 53 = Consume_MP; 11 = prep
        row.req_cast_weapon1 = 2;
        row.req_cast_weapon2 = 3;
        row.consume_mp = 19;
        row.preparing_time = 166;
        assert_eq!(row.required_weapons(), Some((2, 3)));
        assert_eq!(row.mp_cost(), 19);
        assert_eq!(row.preparing_time_ms(), 166);
        // 255 = unrestricted → no requirement
        row.req_cast_weapon1 = 255;
        assert_eq!(row.required_weapons(), None);
        // passives and chain continuations are free
        row.consume_mp = 0;
        assert_eq!(row.mp_cost(), 0);
    }

    #[test]
    fn consume_and_flight_columns() {
        let mut row = row();
        // bow-style projectile: 400 u/s flight, weapon-range attack (col 21
        // = 0), resumes auto-attack; 165 MP / no HP cost (the ice nuke)
        row.action_flying_speed = 400;
        row.action_auto_attack_type = 1;
        row.consume_mp = 165;
        assert_eq!(row.flying_speed(), Some(400.0));
        assert_eq!(row.auto_attack_type(), 1);
        assert_eq!(row.action_range(), None);
        assert_eq!(row.hp_cost(), 0);
        assert_eq!(row.mp_cost(), 165);
        // monster nuke: authored range, no projectile
        row.action_flying_speed = 0;
        row.action_range = 150;
        row.consume_hp = 495;
        assert_eq!(row.flying_speed(), None);
        assert_eq!(row.action_range(), Some(150.0));
        assert_eq!(row.hp_cost(), 495);
    }

    #[test]
    fn target_group_columns() {
        // ally via col 27 alone, via col 28 alone, dead-body via col 33
        let mut row = row();
        assert!(!row.targets_ally() && !row.targets_dead());
        row.target_group_ally = 1;
        assert!(row.targets_ally());
        row.target_group_party = 1;
        assert!(!row.targets_party_only());
        row.target_group_ally = 0;
        assert!(row.targets_ally() && row.targets_party_only());
        row.target_select_dead_body = 1;
        assert!(row.targets_dead());
    }

    #[test]
    fn ui_grid_and_study_columns() {
        let mut row = row();
        // fixture leaves 57-60 empty = tab 0, first cell (player skill)
        assert_eq!(row.ui_grid(), Some((0, 0, 0, 0)));
        row.ui_tab = 1;
        row.ui_column = 3;
        assert_eq!(row.ui_grid(), Some((1, 0, 3, 0)));
        // 255 = hidden monster/NPC row
        row.ui_tab = 255;
        assert_eq!(row.ui_grid(), None);
        // study key filters the placeholder
        assert_eq!(row.study_key(), None);
        row.study_desc_id = String::from("SN_SKILL_CH_COLD_BINGBYEOK_B_STUDY");
        assert_eq!(row.study_key(), Some("SN_SKILL_CH_COLD_BINGBYEOK_B_STUDY"));
    }

    /// The tooltip lines of a row with the parameters `stream`, with the names in
    /// `textuisystem.txt` in place of their words.
    fn lines(stream: &[i64]) -> Vec<String> {
        let mut r = row();
        r.params[..stream.len()].copy_from_slice(stream);
        r.stat_lines(|_| None, |name, _| name)
    }

    #[test]
    fn stat_lines_walk_the_param_stream() {
        // real corpus streams: Anti Devil Bow - Missile lvl 1
        // ('att' 6 150 13 18 150, 'cnsm' 4 1 1, 'cr' 20 0, 'getv' 'MAAT')
        let stream = [
            6386804, 6, 150, 13, 18, 150, 1668182893, 4, 1, 1, 25458, 20, 0, 1734702198, 1296122196,
        ];
        assert_eq!(
            lines(&stream),
            ["PARAM_PA 13~18 (150%)", "PARAM_CRITICAL 20 PARAM_INCREASE"]
        );

        // Demon Soul Arrow lvl 1: 'dura' 390756, 'ru' 20, 'reqi' 6 6
        assert_eq!(
            lines(&[1685418593, 390756, 29301, 20, 1919250793, 6, 6]),
            [
                "PARAM_DURA 390 PARAM_SECOND",
                "PARAM_RU 2.0m PARAM_INCREASE"
            ]
        );

        // Sword Down Attack lvl 1 (skilldata_10000.txt:2222): 'da' 150 and
        // 'reqc' 1, then 'cr' 5
        let stream = [
            6386804, 5, 121, 636, 777, 121, 25697, 150, 1919250787, 1, 25458, 5, 0, 1734702198,
            1296122196,
        ];
        assert_eq!(
            lines(&stream),
            [
                "PARAM_PA 636~777 (121%)",
                "PARAM_DA 50% PARAM_INCREASE PARAM_SKILL_ABILITY_NST",
                "PARAM_CRITICAL 5 PARAM_INCREASE"
            ]
        );

        // Hawk Training: White Hawk Summon lvl 1 = 'dura' 345378, 'hr' 9 0
        assert_eq!(
            lines(&[1685418593, 345378, 26738, 9, 0]),
            ["PARAM_DURA 345 PARAM_SECOND", "PARAM_HR 9 PARAM_INCREASE"]
        );

        // Black Hawk Summon lvl 1 = 'dura' 456303, 'summ' 456303 10 3500 255 0
        assert_eq!(
            lines(&[1685418593, 456303, 1937075565, 456303, 10, 3500, 255, 0]),
            ["PARAM_DURA 456 PARAM_SECOND", "PARAM_PA 255"]
        );

        // SKILL_FORT_STRUCTURE_HEALING_FLAG: 'heal' 0 5 0 5
        assert_eq!(
            lines(&[1751474540, 0, 5, 0, 5]),
            ["PARAM_HP 5% PARAM_RECOVERY", "PARAM_MP 5% PARAM_RECOVERY"]
        );
    }

    /// SKILL_CH_BOW_CHAIN_D_01 (7845) and the two steps after it: a hit deals 42 %
    /// on average, and there are five.
    #[test]
    fn a_chain_has_the_mean_of_its_attacks_and_all_their_hits() {
        let step = |(id, next, percent, hits)| {
            let mut step = row();
            (step.id, step.chain_code) = (id, next);
            let stream = [6386804, 6, percent, 338, 458, percent, 28003, 2, hits];
            step.params[..stream.len()].copy_from_slice(&stream);
            step
        };
        let steps = [
            (7845, 20469, 54, 2),
            (20469, 29676, 27, 2),
            (29676, 0, 45, 1),
        ];
        let steps = steps.map(step);
        let skill = |id| steps.iter().find(|step| step.id as i32 == id);
        assert_eq!(
            steps[0].stat_lines(skill, |name, _| name),
            ["PARAM_PA 338~458 (42%)", "PARAM_MC_COUNT 5 UIIT_STT_COUNT"]
        );
    }

    /// SKILL_EU_WARRIOR_ONEHANDA_SHIELD_B_01 (8711) and its second step, which alone
    /// knocks back: 'sl' 20000 25 6 has both hits, 'kb' 80 80 one.
    #[test]
    fn a_chain_tells_how_many_hits_have_an_effect() {
        let attack = |percent| [6386804, 5, percent, 364, 445, 0, 28003, 2, 1];
        let slow = [29548, 20000, 25, 6];
        let (mut first, mut second) = (row(), row());
        (first.chain_code, second.id) = (8726, 8726);
        first.params[..13].copy_from_slice(&[&attack(97)[..], &slow].concat());
        second.params[..16].copy_from_slice(&[&attack(87)[..], &[27490, 80, 80], &slow].concat());
        assert_eq!(
            first.stat_lines(|id| (id == 8726).then_some(&second), |_, word| word),
            [
                "Physical attack power 364~445 (92%)",
                "Consecutive hits 2 times",
                "Slow 6 level (chance 25% 2 times, 20.0 seconds)",
                "Knock-back probability 80% 1 times"
            ]
        );
    }

    /// From the rows 96, 124, 33, 21230 and 10966 of the user's skilldata.
    #[test]
    fn an_effect_has_its_chance() {
        assert_eq!(
            lines(&[26210, 44, 100]),
            ["PARAM_FB UIIT_STT_PROBABILITY 100% (PARAM_POWER 44)"]
        );
        assert_eq!(
            lines(&[25205, 30, 25, 1]),
            ["PARAM_BU UIIT_STT_PROBABILITY 25% (PARAM_POWER 30, UIIT_STT_LEVEL_LV 1)"]
        );
        assert_eq!(
            lines(&[27503, 19, 50]),
            ["PARAM_KO 50% (UIIT_STT_LEVEL_LV 19)"]
        );
        assert_eq!(lines(&[27490, 50, 30]), ["PARAM_KB 50%"]);
        assert_eq!(
            lines(&[29794, 84545280, 80, 5, 2091]),
            ["PARAM_TIME_BOMB 5 UIIT_STT_GRADE (UIIT_STT_PROBABILITY 80%)"]
        );
    }

    /// SKILL_CH_FIRE_GIGONGTA_A_01 ('dura' 5000, 'att' 8 100 16 26 100), where the
    /// file has no names.
    #[test]
    fn a_name_the_file_lacks_has_its_word() {
        let mut r = row();
        let stream = [1685418593, 5000, 6386804, 8, 100, 16, 26, 100];
        r.params[..stream.len()].copy_from_slice(&stream);
        assert_eq!(
            r.stat_lines(|_| None, |_, word| word),
            ["Duration 5.0 seconds", "Magical attack power 16~26 (100%)"]
        );
    }

    #[test]
    fn multiple_prereqs() {
        let mut row = row();
        row.req_skill_groups[0] = 174;
        row.req_skill_levels[0] = 9;
        row.req_skill_groups[1] = 175;
        row.req_skill_levels[1] = 3;
        let prereqs: Vec<_> = row.skill_prereqs().collect();
        assert_eq!(prereqs, vec![(174, 9), (175, 3)]);
        // a prereq only in the second slot is still found by skill_prereq
        row.req_skill_groups[0] = 0;
        row.req_skill_levels[0] = 0;
        assert_eq!(row.skill_prereq(), Some((175, 3)));
    }

    #[test]
    fn stat_lines_read_behind_any_key() {
        // skilldata_15000.txt:1844 MSKILL_AM_IVY_ATTACK05:
        // 'dura' 60000, 'dru' 20 0, 'defp' 31 50
        assert_eq!(
            lines(&[1685418593, 60000, 6582901, 20, 0, 1684366960, 31, 50]),
            [
                "PARAM_DURA 60 PARAM_SECOND",
                "PARAM_PD 31 PARAM_INCREASE",
                "PARAM_MD 50 PARAM_INCREASE"
            ]
        );

        // SKILL_CH_FIRE_GANGGI_A_01: 'cbuf', 'dura' twice, 'defp' 0 6 0
        assert_eq!(
            lines(&[
                1667396966,
                1685418593,
                -1875767296,
                1685418593,
                1814400000,
                1684366960,
                0,
                6,
            ]),
            ["PARAM_DURA 21 PARAM_DAY", "PARAM_MD 6 PARAM_INCREASE"]
        );

        // skilldata_15000.txt:1760 SKILL_TC_COPPER_BUFF_01: 'nbuf' takes no
        // argument at all, so 'hr' 0 10 right behind it is a real tag
        assert_eq!(
            lines(&[1851946342, 26738, 0, 10]),
            ["PARAM_HR 10% PARAM_INCREASE"]
        );

        // skilldata_10000.txt:3151 SKILL_EU_WARRIOR_DUALA_TWIST_A_01:
        // 'bl' 30000 25 1 10 20 — five arguments, and 'st' follows it; its
        // 'mc' 2 1 is one hit, so no hit is counted
        assert_eq!(
            lines(&[
                6386804, 5, 131, 34, 42, 0, 28003, 2, 1, 25196, 30000, 25, 1, 10, 20, 29556, 5000,
                20, 1, 1734702198, 1160921409,
            ]),
            [
                "PARAM_PA 34~42 (131%)",
                "PARAM_BLOOD 1 UIIT_STT_GRADE (UIIT_STT_PROBABILITY 25%, 30.0 PARAM_SECOND)",
                "PARAM_STUN 1 UIIT_STT_GRADE (UIIT_STT_PROBABILITY 20%, 5.0 PARAM_SECOND)"
            ]
        );

        // skilldata_5000.txt:2 SKILL_CH_SWORD_BASE_01: 'mc' 2 2, two hits
        assert_eq!(
            lines(&[6386804, 5, 60, 0, 0, 60, 28003, 2, 2]),
            ["PARAM_MC_COUNT 2 UIIT_STT_COUNT"]
        );
    }

    /// `SKILL_CH_LIGHTNING_JIPJUNG_D_01` has `'dura'` twice, and the last one
    /// counts. `'ssou'` takes the rest of its row, so the `'mc'` behind it in
    /// `MSKILL_SD_CHIEF_HYENA_ATTACK04` is none.
    #[test]
    fn a_row_is_read_key_by_key() {
        let read = |stream: &[i64]| {
            let mut row = row();
            row.params = [0; 49];
            row.params[..stream.len()].copy_from_slice(stream);
            row
        };
        let buff = read(&[
            1667396966,
            1685418593,
            -1875767296,
            1685418593,
            1814400000,
            25970,
            32,
            0,
        ]);
        let params: Vec<_> = buff.params().collect();
        let read_out: [(&str, &[i64]); 4] = [
            ("cbuf", &[]),
            ("dura", &[-1875767296]),
            ("dura", &[1814400000]),
            ("er", &[32, 0]),
        ];
        assert_eq!(params, read_out);
        assert_eq!(buff.duration_ms(), Some(21 * 24 * 3_600_000));
        let four_weeks = read(&[1667396966, 1685418593, -1875767296]);
        assert_eq!(four_weeks.duration_ms(), Some(28 * 24 * 3_600_000));

        let summons = read(&[1936945013, 38165, 0, 1, 1, 0, 28003, 2, 1]);
        assert_eq!(summons.param("mc"), None);
    }

    #[test]
    fn fourcc_params() {
        let row = row();
        assert_eq!(fourcc("dura"), Some(1685418593));
        assert_eq!(fourcc("att"), Some(6386804));
        assert_eq!(row.param_after("dura"), Some(6000));
        assert_eq!(row.param_after("att"), Some(8));
        assert_eq!(row.param_after("onff"), None);
    }

    /// SKILL_CH_SWORD_BASE_01 (`skilldata_5000.txt:2`): Bicheon and no second
    /// mastery, and `'att'`, `'mc'` and then `'getv' 'MAAT'`. A second mastery
    /// is read from its own column, which no basic attack fills.
    #[test]
    fn a_skill_names_two_masteries_and_may_carry_maat() {
        let mut sword = row();
        (sword.req_mastery1, sword.req_mastery_level1) = (257, 0);
        let params = "6386804 5 60 0 0 60 28003 2 2 1734702198 1296122196";
        for (at, value) in (69..).zip(params.split(' ')) {
            sword.params[at - 69] = value.parse().unwrap();
        }
        assert_eq!(sword.masteries(), (257, 0));
        assert!(sword.carries("MAAT"));
        assert!(!row().carries("MAAT"));
        let mut two = row();
        two.req_mastery2 = 275;
        assert_eq!(two.masteries(), (273, 275));
    }

    /// Anchor test against the real archive locking the verified column map.
    /// One shard of the user's textdata folder, which the game ships as
    /// UTF-16 LE with a byte order mark.
    fn shard(name: &str) -> Vec<SkillDataRow> {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").expect("OPENROAD_TEXTDATA_DIR");
        let bytes =
            std::fs::read(std::path::Path::new(&dir).join(name)).expect("a skilldata shard");
        let units: Vec<u16> = (bytes.chunks_exact(2).skip(1))
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let content = String::from_utf16_lossy(&units);
        SkillData::parse_shard(&content)
            .unwrap()
            .0
            .into_values()
            .collect()
    }

    /// What [`KEYS`] says of the whole skilldata: outside the parameters every
    /// number is 0, and no argument is a key but behind `'ssou'`.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the textdata folder"]
    fn every_row_reads_to_its_end() {
        let shards = (5000..=35000).step_by(5000);
        let rows: Vec<_> = shards
            .flat_map(|first| shard(&format!("skilldata_{first}.txt")))
            .collect();
        assert_eq!(rows.len(), 30_661);
        for row in rows {
            let mut left: i64 = row.params.iter().sum();
            for (key, args) in row.params() {
                left -= fourcc(key).unwrap() + args.iter().sum::<i64>();
                let swallowed = args.iter().any(|arg| key_of(*arg).is_some());
                assert!(!swallowed || key == "ssou", "{}: {key}", row.code_name());
            }
            assert_eq!(left, 0, "{}", row.code_name());
        }
    }

    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the textdata folder"]
    fn skilldata_real_columns() {
        use std::collections::HashMap;

        let rows = shard("skilldata_5000.txt");
        assert!(rows.len() > 4000, "only {} rows", rows.len());

        // activity histogram: passives, instants, castables, over the 4,719
        // rows of the user's skilldata_5000.txt
        let mut activity: HashMap<u8, usize> = HashMap::new();
        for row in &rows {
            *activity.entry(row.activity()).or_default() += 1;
        }
        assert_eq!(activity[&0], 63);
        assert_eq!(activity[&1], 185);
        assert_eq!(activity[&2], 4471);

        // sword smash A lv2 (skilldata_5000.txt:289): Bicheon lv7 required,
        // 5 SP, 'att' param present
        let smash = rows
            .iter()
            .find(|r| r.code_name() == "SKILL_CH_SWORD_SMASH_A_02")
            .unwrap();
        assert_eq!(smash.group_id(), 174);
        assert_eq!(smash.basic_group(), Some("SKILL_CH_SWORD_SMASH_A"));
        assert_eq!(smash.basic_level(), 2);
        assert_eq!(smash.mastery_req(), Some((257, 7)));
        assert_eq!(smash.sp_cost(), 5);
        assert_eq!(smash.casting_time_ms(), 411);
        assert_eq!(smash.reuse_delay_ms(), 3000);
        assert!(smash.target_required() && smash.targets_enemy());
        assert!(smash.param_after("att").is_some());
        // consume / action / UI columns: 23 MP, melee (weapon range, no
        // projectile), resumes auto-attack, first board cell, study text
        assert_eq!(smash.mp_cost(), 23);
        assert_eq!(smash.hp_cost(), 0);
        assert_eq!(smash.flying_speed(), None);
        assert_eq!(smash.action_range(), None);
        assert_eq!(smash.auto_attack_type(), 1);
        assert_eq!(smash.ui_grid(), Some((0, 0, 0, 0)));
        assert_eq!(smash.study_key(), Some("SN_SKILL_CH_SWORD_SMASH_A_STUDY"));
        assert!(!smash.targets_ally() && !smash.targets_dead());

        // chain CONTINUATION step: free and hidden from the board
        let chain_2s = rows
            .iter()
            .find(|r| r.code_name() == "SKILL_CH_SWORD_CHAIN_A_2S_01")
            .unwrap();
        assert_eq!(chain_2s.mp_cost(), 0);
        assert_eq!(chain_2s.ui_grid(), None);

        // resurrection: ally-group + dead-body targeting
        let resurrection = rows
            .iter()
            .find(|r| r.code_name() == "SKILL_CH_WATER_RESURRECTION_A_01")
            .unwrap();
        assert!(resurrection.targets_ally() && resurrection.targets_dead());

        // smash B lv1 requires smash A (group 174) at level 9
        let smash_b = rows
            .iter()
            .find(|r| r.code_name() == "SKILL_CH_SWORD_SMASH_B_01")
            .unwrap();
        assert_eq!(smash_b.skill_prereq(), Some((174, 9)));
        assert!(smash_b.is_learnable_root());

        // imbue (skilldata_5000.txt:124): activity 1, self-target, 'dura' 5000
        let imbue = rows
            .iter()
            .find(|r| r.code_name() == "SKILL_CH_FIRE_GIGONGTA_A_01")
            .unwrap();
        assert_eq!(imbue.activity(), 1);
        assert_eq!(imbue.param_after("dura"), Some(5000));

        // the basic attacks of the sword, the spear and the bare fist
        // (skilldata_5000.txt:2, :40, :1): their weapons, their duration,
        // their hits and their share
        let basic = |code: &str| {
            let row = rows.iter().find(|r| r.code_name() == code).unwrap();
            (
                row.required_weapons(),
                row.action_duration_ms(),
                row.hit_count(),
                row.attack_percent(),
            )
        };
        assert_eq!(
            basic("SKILL_CH_SWORD_BASE_01"),
            (Some((2, 3)), 1200, 2, Some(60))
        );
        assert_eq!(
            basic("SKILL_CH_SPEAR_BASE_01"),
            (Some((4, 5)), 1166, 1, Some(117))
        );
        assert_eq!(
            basic("SKILL_PUNCH_01"),
            (Some((1, 255)), 1500, 1, Some(150))
        );
        // the two attacks of the Mangnyang (skilldata_5000.txt:160, :161),
        // captured with one and two hits
        let hits = |code: &str| {
            rows.iter()
                .find(|r| r.code_name() == code)
                .unwrap()
                .hit_count()
        };
        assert_eq!(
            (
                hits("MSKILL_CH_MANGNYANG_ATTACK01"),
                hits("MSKILL_CH_MANGNYANG_ATTACK02")
            ),
            (1, 2)
        );

        // the sword's basic attack (skilldata_5000.txt:2): Bicheon alone, and
        // 'MAAT'
        let base = rows
            .iter()
            .find(|r| r.code_name() == "SKILL_CH_SWORD_BASE_01")
            .unwrap();
        assert_eq!(base.masteries(), (257, 0));
        assert!(base.carries("MAAT"));

        // EU player skills live in the 10000+ shards; same column scheme
        let rows = shard("skilldata_10000.txt");
        let eu = rows
            .iter()
            .find(|r| r.code_name() == "SKILL_EU_WARRIOR_FRENZYA_TOUNT_A_01")
            .unwrap();
        assert_eq!(eu.group_id(), 536);
        assert_eq!(eu.basic_group(), Some("SKILL_EU_WARRIOR_FRENZYA_TOUNT_A"));
        assert_eq!(eu.mastery_req(), Some((513, 10)));
        // skilldata_10000.txt:2486
        assert_eq!(eu.sp_cost(), 9);
        assert!(eu.is_learnable_root());

        // bow projectile skill (id 7821): authored 400 u/s flight speed
        let bow = rows
            .iter()
            .find(|r| r.code_name() == "SKILL_CH_BOW_CRITICAL_D_01")
            .unwrap();
        assert_eq!(bow.flying_speed(), Some(400.0));
        assert_eq!(bow.mp_cost(), 1012);
        assert_eq!(bow.ui_grid(), Some((0, 2, 0, 3)));

        // the European sword's basic attack (skilldata_10000.txt:2483):
        // mastery 513 alone and no 'MAAT'
        let base = rows
            .iter()
            .find(|r| r.code_name() == "SKILL_EU_SWORD_BASE_01")
            .unwrap();
        assert_eq!(base.masteries(), (513, 0));
        assert!(!base.carries("MAAT"));
    }
}
