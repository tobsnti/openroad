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
    #[row(skip = 1)]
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
        let path = authored(&self.icon_path)?;
        Some(format!(
            "media://icon/{}",
            path.replace('\\', "/").to_lowercase()
        ))
    }

    /// Key of the skill's display name in the textdata name tables (`SN_*`).
    pub fn name_key(&self) -> Option<&str> {
        authored(&self.name_str_id)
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

    /// Whether the skill applies to hostile monsters or players (cols 29/30).
    pub fn targets_enemy(&self) -> bool {
        self.target_group_enemy_monster != 0 || self.target_group_enemy_player != 0
    }

    /// Whether the skill lands on friendly characters (cols 27/28,
    /// TargetGroup_Ally / TargetGroup_Party) — heals, resurrections and
    /// buffs castable on others.
    pub fn targets_ally(&self) -> bool {
        self.target_group_ally != 0 || self.target_group_party != 0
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
            let at = (rest.iter()).position(|value| ARGUMENTS.contains_key(value))?;
            let (key, count) = ARGUMENTS[&rest[at]];
            let behind = &rest[at + 1..];
            let (args, behind) = behind.split_at(count.min(behind.len()));
            rest = behind;
            Some((key, args))
        })
    }

    /// The arguments of the parameter `key`: the last one's where the row has
    /// it twice, as 136 rows have `'dura'` [F OpenVSRO, e404152d5].
    pub fn param(&self, key: &str) -> Option<&[i64]> {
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

    /// Human-readable stat lines from the parameter stream — the damage /
    /// buff numbers the vanilla tooltip lists (attack power, critical,
    /// attack distance, duration, …).
    ///
    /// The stream is a linear list of fourcc tags each followed by a fixed
    /// argument count, so it is walked left to right: `param_argc` supplies
    /// the stride, displayed tags emit a line, the rest are consumed
    /// silently, and the walk STOPS at a tag whose argument count the corpus
    /// does not pin down — a misaligned walk would read arguments as tags
    /// (`'getv'` carries the literal fourcc `'MAAT'` as its argument).
    /// Better to drop trailing stats than show wrong ones.
    pub fn stat_lines(&self) -> Vec<String> {
        let vals = &self.params;
        let mut lines = Vec::new();
        let mut i = 0;
        while i < vals.len() {
            let Some(tag) = decode_fourcc(vals[i]) else {
                // plain number outside any known tag: skip it
                i += 1;
                continue;
            };
            // unmeasured tag: stop rather than risk a misaligned read
            let Some(argc) = param_argc(&tag) else { break };
            let arg = |n: usize| vals.get(i + n).copied().unwrap_or(0);
            let line: Option<String> = match tag.as_str() {
                // 'att' <kind> <pct> <min> <max> <x>
                "att" => {
                    let (pct, min, max) = (arg(2), arg(3), arg(4));
                    Some(if min > 0 || max > 0 {
                        format!("Attack power {pct}% + {min} ~ {max}")
                    } else {
                        format!("Attack power {pct}%")
                    })
                }
                // 'mc' 2 <hits>, read where the server reads it (`hit_count`).
                // The first argument is 2 in all 25,623 rows with 'mc'; the
                // second is 1 in 21,581, 2 in 3,737, 3 in 231, 4 in 34, 5 in 4
                // and 0 in 36, and it counts the hits [V capture, peer vSRO].
                "mc" => {
                    let hits = self.hit_count();
                    (hits > 1).then(|| format!("{hits} consecutive hits"))
                }
                "dura" => Some(format!("Duration: {}s", arg(1) / 1000)),
                "cr" => Some(format!("Critical +{}", arg(1))),
                "ru" => Some(format!("Attack distance +{}", arg(1))),
                // 'heal' <hp> <hp%> <mp> <mp%> — arg 1 is the HP amount
                "heal" => Some(format!("HP recovery +{}", arg(1))),
                // 'defp' <phy> <mag> <x>
                "defp" => Some(format!("Defense power +{}", arg(1))),
                // 'hr'/'er' <flat> <pct> — hit/parry rate; exactly one of the
                // two args is non-zero across the corpus
                "hr" => Some(rate_line("Hit rate", arg(1), arg(2))),
                "er" => Some(rate_line("Parry rate", arg(1), arg(2))),
                // 'summ' <lifetime_ms> <10> <3500> <power> — the Hawk
                // Training attack bird (args 2/3 are corpus-wide constants)
                "summ" => Some(format!("Summons an attack hawk (attack power {})", arg(4))),
                // 'st' <duration_ms> <prob%> <level> (see skills/status.rs)
                "st" => Some(format!("Stun {}% for {}s", arg(2), arg(1) / 1000)),
                _ => None,
            };
            lines.extend(line);
            i += 1 + argc;
        }
        lines
    }
}

/// A text column trimmed, `None` when empty or the `xxx` / `0` placeholder.
fn authored(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty() && value != "xxx" && value != "0").then_some(value)
}

/// "<what> +N" / "+N%" for the two-arg rate tags (`hr`/`er`), whichever arg
/// is authored.
fn rate_line(what: &str, flat: i64, pct: i64) -> String {
    if pct != 0 {
        format!("{what} +{pct}%")
    } else {
        format!("{what} +{flat}")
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

/// [`KEYS`] by the number the row has for each: the key and its arguments.
static ARGUMENTS: LazyLock<HashMap<i64, (&str, usize)>> = LazyLock::new(|| {
    let keys = |(count, keys): (usize, &'static str)| {
        let numbered = move |key| Some((fourcc(key)?, (key, count)));
        keys.split(' ').filter_map(numbered)
    };
    KEYS.into_iter().flat_map(keys).collect()
});

/// Argument count per parameter tag — the stride the `stat_lines` walk needs.
///
/// Each count is the one the player's own skilldata corpus admits. Walking all
/// 30 661 rows of `skilldata_*.txt` with a wrong count derails the walk, so the
/// counts kept here are those that let the corpus parse to the end of its
/// authored parameter region; that is what raised the share of rows walking
/// clean from 46.6 % to 90.4 %. Tag names and the candidate counts come from
/// VSRO_188_SilkroadSkillParam (MIT, `data/parameters.py`); the corpus
/// contradicted eleven of them — `atca`, `bbuf`, `cr`, `cshp`, `fitp`, `mpi`,
/// `my`, `nbuf`, `pmhp`, `setv`, `tant` — and `mwmh`, `nmh` and `reqn` occur in
/// the data without appearing in that catalogue at all; the measured value wins
/// in both cases. Tags the corpus does not pin down are deliberately absent, so
/// the walk stops there rather than guessing. `er` and `MAAT` are carried over
/// from the earlier table: the corpus does not decide `er`, and never shows
/// `MAAT` at a tag position — it only ever appears as the argument of `getv`.
fn param_argc(tag: &str) -> Option<usize> {
    Some(match tag {
        "fitp" | "MAAT" | "nbuf" | "nmh" | "reqn" => 0,
        "cr" | "da" | "dgmp" | "dmgt" | "dura" | "getv" | "hst2" | "hste" | "mpi" | "mscc"
        | "mwdt" | "mwmh" | "pdm2" | "puls" | "rcur" | "reqc" | "ru" | "tant" => 1,
        "apau" | "bgra" | "br" | "dru" | "dtt" | "er" | "fb" | "hr" | "irgc" | "kb" | "ko"
        | "mc" | "mcap" | "msch" | "my" | "odar" | "pola" | "reqi" | "resu" | "setv" | "tele"
        | "tnt2" | "zb" => 2,
        "bu" | "cnsm" | "defp" | "es" | "fe" | "ps" | "real" | "rt" | "skc" | "sl" | "st" => 3,
        "csit" | "csmd" | "cspd" | "cssr" | "dn" | "ds" | "heal" | "lnks" | "pdmg" | "pmhp"
        | "pw" | "ssou" | "summ" => 4,
        "att" | "bl" | "cshp" => 5,
        "bbuf" | "csmp" | "efr" => 6,
        "atca" => 7,
        "efta" => 12,
        _ => return None,
    })
}

/// Decodes a parameter value back into its ASCII fourcc tag (2-4 chars, the
/// first a letter and the rest alphanumeric); `None` for plain numbers.
fn decode_fourcc(value: i64) -> Option<String> {
    if value <= 0 {
        return None;
    }
    let mut s = String::new();
    let mut x = value;
    while x > 0 {
        s.insert(0, (x & 0xff) as u8 as char);
        x >>= 8;
    }
    // A tag may carry digits after its first letter: `tnt2` stands at a real
    // tag position in 340 corpus rows (e.g. `skilldata_10000.txt`,
    // `SKILL_EU_WARRIOR_FRENZYA_TOUNT_A_01`: `… 'tnt2' 1016 0 'pwtt' 2000`),
    // and an alphabetic-only rule rejected it, which stopped the walk there.
    // The first character stays a letter so a plain number cannot pass as a
    // tag.
    let mut chars = s.chars();
    let first_is_alpha = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    let rest_is_alnum = chars.all(|c| c.is_ascii_alphanumeric());
    ((2..=4).contains(&s.len()) && first_is_alpha && rest_is_alnum).then_some(s)
}

/// Encodes an ASCII tag (`att`, `dura`) as the big-endian integer the
/// skilldata parameter stream uses.
fn fourcc(tag: &str) -> Option<i64> {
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
        row.target_group_ally = 0;
        row.target_group_party = 1;
        assert!(row.targets_ally());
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

    #[test]
    fn stat_lines_walk_the_param_stream() {
        // real corpus streams: Anti Devil Bow - Missile lvl 1
        // ('att' 6 150 13 18 150, 'cnsm' 4 1 1, 'cr' 20, 'getv' 'MAAT')
        let mut r = row();
        let stream = [
            6386804, 6, 150, 13, 18, 150, 1668182893, 4, 1, 1, 25458, 20, 1734702198, 1296122196,
        ];
        r.params[..stream.len()].copy_from_slice(&stream);
        assert_eq!(
            r.stat_lines(),
            vec!["Attack power 150% + 13 ~ 18", "Critical +20"]
        );

        // Demon Soul Arrow lvl 1: 'dura' 390756, 'ru' 20, 'reqi' 6 6
        let mut r = row();
        let stream = [1685418593, 390756, 29301, 20, 1919250793, 6, 6];
        r.params[..stream.len()].copy_from_slice(&stream);
        assert_eq!(
            r.stat_lines(),
            vec!["Duration: 390s", "Attack distance +20"]
        );

        // Sword Down Attack lvl 1 (skilldata_10000.txt:2222). `reqc` used to
        // be unmeasured and stopped the walk here, dropping the trailing
        // `'cr' 5`. It is measured now (one argument, ahead by 19 rows), so the
        // crit line comes through — this row is what the change buys, visible
        // in a single skill's tooltip.
        let mut r = row();
        let stream = [
            6386804, 5, 121, 636, 777, 121, 25697, 150, 1919250787, 1, 25458, 5, 0, 1734702198,
            1296122196,
        ];
        r.params[..stream.len()].copy_from_slice(&stream);
        assert_eq!(
            r.stat_lines(),
            vec!["Attack power 121% + 636 ~ 777", "Critical +5"]
        );

        // Hawk Training: White Hawk Summon lvl 1 = 'dura' 345378, 'hr' 9 0
        let mut r = row();
        let stream = [1685418593, 345378, 26738, 9, 0];
        r.params[..stream.len()].copy_from_slice(&stream);
        assert_eq!(r.stat_lines(), vec!["Duration: 345s", "Hit rate +9"]);

        // Black Hawk Summon lvl 1 = 'dura' 456303, 'summ' 456303 10 3500 255 0
        let mut r = row();
        let stream = [1685418593, 456303, 1937075565, 456303, 10, 3500, 255, 0];
        r.params[..stream.len()].copy_from_slice(&stream);
        assert_eq!(
            r.stat_lines(),
            vec![
                "Duration: 456s",
                "Summons an attack hawk (attack power 255)"
            ]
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
    fn param_argc_strides_follow_the_corpus() {
        // Rows that only parse once the stride of a previously unmeasured tag
        // is known — each line below sits *behind* such a tag.
        let case = |stream: &[i64]| {
            let mut r = row();
            r.params[..stream.len()].copy_from_slice(stream);
            r.stat_lines()
        };

        // skilldata_15000.txt:1844 MSKILL_AM_IVY_ATTACK05:
        // 'dura' 60000, 'dru' 20 0, 'defp' 31 50 — 'dru' used to stop the walk
        assert_eq!(
            case(&[1685418593, 60000, 6582901, 20, 0, 1684366960, 31, 50]),
            vec!["Duration: 60s", "Defense power +31"]
        );

        // skilldata_15000.txt:1760 SKILL_TC_COPPER_BUFF_01: 'nbuf' takes no
        // argument at all, so 'hr' 0 10 right behind it is a real tag
        assert_eq!(case(&[1851946342, 26738, 0, 10]), vec!["Hit rate +10%"]);

        // skilldata_10000.txt:3151 SKILL_EU_WARRIOR_DUALA_TWIST_A_01:
        // 'bl' 30000 25 1 10 20 — five arguments, and 'st' follows it; its
        // 'mc' 2 1 is one hit, so no hit line
        assert_eq!(
            case(&[
                6386804, 5, 131, 34, 42, 0, 28003, 2, 1, 25196, 30000, 25, 1, 10, 20, 29556, 5000,
                20, 1, 1734702198, 1160921409,
            ]),
            vec!["Attack power 131% + 34 ~ 42", "Stun 20% for 5s"]
        );

        // skilldata_5000.txt:2 SKILL_CH_SWORD_BASE_01: 'mc' 2 2, two hits
        assert_eq!(
            case(&[6386804, 5, 60, 0, 0, 60, 28003, 2, 2]),
            vec!["Attack power 60%", "2 consecutive hits"]
        );
    }

    #[test]
    fn param_argc_keeps_unmeasured_tags_out() {
        // Counts the corpus corrected against the MIT catalogue and against our
        // own earlier guesses; they change no visible line today, they keep the
        // walk aligned for whatever follows.
        assert_eq!(param_argc("heal"), Some(4));
        assert_eq!(param_argc("defp"), Some(3));
        assert_eq!(param_argc("summ"), Some(4));
        assert_eq!(param_argc("cr"), Some(1));

        // Tags the corpus does not pin down stay absent, so the walk stops
        // instead of guessing a stride. `fz` is the biggest of them: it stops
        // 1,184 rows, and its best stride beats the runner-up by 7 - under the
        // ten-row rule the rest of this table follows.
        assert_eq!(param_argc("fz"), None);
        assert_eq!(param_argc("cbuf"), None);
        assert_eq!(param_argc("nope"), None);
    }

    /// Strides measured 2026-11-02 with a walk that must hit the described
    /// range EXACTLY - overshooting counts as failure, because a stride that is
    /// too large swallows the zero padding and any unknown tag behind it for
    /// free. Scored over the same 30,661 corpus rows; each is adopted only
    /// where its best value beats every alternative in 0..=15 by ten rows or
    /// more.
    #[test]
    fn param_argc_strides_measured_with_an_exact_range_walk() {
        // `tnt2` is the clearest of them: 271 rows separate it from the next
        // candidate, and the stream reads by eye -
        // `skilldata_10000.txt`, `SKILL_EU_WARRIOR_FRENZYA_TOUNT_A_01`:
        // `… 'tnt2' 1016 0 'pwtt' 2000` - two values, then the next tag. It
        // also explains the name: `tant` (taunt) is already here with one.
        assert_eq!(param_argc("tnt2"), Some(2));
        assert_eq!(param_argc("pdm2"), Some(1));
        assert_eq!(param_argc("pdmg"), Some(4));
        assert_eq!(param_argc("reqc"), Some(1));
        assert_eq!(param_argc("skc"), Some(3));
        assert_eq!(param_argc("hst2"), Some(1));
        assert_eq!(param_argc("dmgt"), Some(1));
        // The widest one in the table. Not at the search bound (the scan runs
        // to 15) and ahead by 19 rows, so it is measured rather than clamped.
        assert_eq!(param_argc("efta"), Some(12));
    }

    /// A tag may carry digits after its first letter. Before 2026-11-02
    /// `decode_fourcc` required every character to be alphabetic, which
    /// rejected `tnt2` where it really stands at a tag position.
    #[test]
    fn decode_fourcc_accepts_a_digit_after_the_first_letter() {
        let tnt2 = fourcc("tnt2").expect("encodes");
        assert_eq!(decode_fourcc(tnt2).as_deref(), Some("tnt2"));
        assert_eq!(
            decode_fourcc(fourcc("dura").expect("encodes")).as_deref(),
            Some("dura")
        );
        // A leading digit is still not a tag - otherwise a plain number in the
        // stream could pass as one.
        assert_eq!(decode_fourcc(fourcc("2tnt").expect("encodes")), None);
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
                let swallowed = args.iter().any(|arg| ARGUMENTS.contains_key(arg));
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
