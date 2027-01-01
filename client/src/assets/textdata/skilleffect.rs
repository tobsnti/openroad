//! Parser for `server_dep/silkroad/textdata/skilleffect.txt` (Media.pk2).
//!
//! The file is split into `#section` blocks; the rows of the two that carry
//! the skill visuals come from `sro_textdata::skilleffect`:
//!
//! * `skillaniset2` — one row per skill: which animation group and which
//!   symbolic animation slots (`ANI_SKILL_1`, `ANI_READY01`, ...) the skill
//!   uses.
//! * `skilleffectset` — N rows per skill: the actual `.efp` emissions with
//!   their phase (SHOT/ACT_S/ACT_L/...), attach bone, offset and the hit
//!   event index that times them.
//!
//! The file is UTF-16LE with BOM and tab-separated like the other textdata
//! files; `none` marks empty fields and `//` starts a comment row.

use bevy::math::{Quat, Vec3};
use bevy::prelude::{default, Color, Component, Resource};
use std::collections::{HashMap, HashSet};

use sro_textdata::skilleffect::{CharacterInfoRow, SkillAniSetRow, SkillEffectSetRow};
use sro_textdata::{LoadError, Table};

use super::zonesound::music_path;

/// One `skillaniset2` row: the animation binding of a skill.
#[derive(Debug, Clone, Default)]
pub struct SkillAniSet {
    /// Skill codename, e.g. `SKILL_CH_SWORD_SMASH_A` (join key).
    pub codename: String,
    /// Which of the skills that run at an attacker a hit shows and sounds like: the
    /// one with the highest number (aniset col 3). A power on the weapon has 2.
    pub priority: u32,
    /// Animation group name (`SWORD`, `DEFAULT`, ...); matches the .bsr
    /// animation group case-insensitively.
    pub ani_group: String,
    /// Symbolic slots (`ANI_SKILL_1`, `none`, ...), see [`slot_to_anim_type`].
    pub ani_ready: String,
    pub ani_wait: String,
    /// The types of the clips of its shot. Each shot has one of them, any [F OpenVSRO,
    /// e404152d5].
    pub ani_shot: Vec<u32>,
    /// Its shot is a clip with which the body strikes (`ANI_ATTACK1` ...), with none before
    /// it. An ordinary blow is such a one, and so are the skills of a harp.
    pub strikes: bool,
    /// Damage/impact effect (aniset col 14, "DamageEfp") — the hit burst at
    /// the target. Melee also carries an effectset `AT_DMG_POS` impact; bow
    /// skills only have this one, so it is played at the target when the
    /// effectset provides no target impact. `particles://` path.
    pub damage_efp: Option<String>,
    /// Shown at who is hit while the skill runs at it, in place of any
    /// [`Self::damage_efp`] of the attacker.
    pub defense_efp: Option<String>,
    /// Arrow trail effect (aniset col 20, "화살 꼬리") — rides the flying
    /// arrow projectile; only bow skills populate it. `particles://` path.
    pub arrow_tail: Option<String>,
    /// Arrow force/aura effect (aniset col 21, "화살 포스") — rides the
    /// flying arrow projectile; bow skills only. `particles://` path.
    pub arrow_force: Option<String>,
    /// What the skill leaves on the ground (aniset col 23, "Skill Object"): the
    /// effect of a trap or a circle, a `particles://` path. The nine traps of
    /// quests and events have a model there instead, a `.bsr` in `data://`.
    pub on_ground: Option<String>,
    /// What the blade leaves in the air while the skill runs.
    pub afterimage: Option<Afterimage>,
    /// Whether the weapon goes out of sight until the skill is over (aniset col 5).
    pub hides_weapon: Option<HidesWeapon>,
    /// Whether a monster turns into its next shape with the skill (aniset col 10).
    pub turn: Option<Turn>,
    /// About which axis of the bone `Spine_Base` the caster bends up at a target above him
    /// (aniset col 24).
    pub bends: Option<Vec3>,
    /// Whether the skill counts as an attack (aniset col 25).
    pub attacks: bool,
}

/// From when on a skill has the weapon out of sight [F OpenVSRO, e404152d5: CIDecoSkill,
/// CIDecoStopObj::LoadEffect].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HidesWeapon {
    AtOnce,
    /// Once the weapon itself flies at the target.
    AsItFlies,
}

/// When a monster turns into its next shape [F OpenVSRO, e404152d5].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// As the skill begins, which it casts in its new shape.
    First,
    /// When the skill is over.
    Last,
}

/// The streak behind a blade (aniset cols 15, 16 and 18). Col 17 names how it is laid
/// over the picture: `ONE` in every row, added to what is behind it.
#[derive(Debug, Clone, PartialEq)]
pub struct Afterimage {
    /// Milliseconds a point of it lasts; with 0 there is nothing to see. The original
    /// keeps them in a byte: the one row of 800 lasts 32 `[F OpenVSRO, e404152d5]`.
    pub life_ms: u8,
    pub colour: Color,
    /// `particles://` path.
    pub texture: String,
}

/// AniType phase of a `skilleffectset` row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectPhase {
    /// Fires with the shot animation.
    Shot,
    /// One-shot burst when the skill activates.
    ActS,
    /// Loops while the skill/state is active.
    ActL,
    /// Fires with the ready animation.
    Ready,
    /// Fires with the wait animation.
    Wait,
    /// One-shot burst when the skill/state ends.
    Deact,
    /// One-shot burst when what the skill left behind goes off (S_RETURN).
    Return,
    /// [`Self::ActS`] on the caster of an aura, which has rows of its own
    /// `[F OpenVSRO, e404152d5]`.
    ActOs,
    /// [`Self::ActL`] on the caster of an aura.
    ActOl,
    /// None of these.
    Other,
}

impl EffectPhase {
    /// Whether its effects are there as long as the skill or state is.
    pub fn lasts(self) -> bool {
        matches!(self, Self::ActL | Self::ActOl)
    }
}

/// How an effect goes along with the body it starts on, by the first letter of its `StartBone`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// It moves and turns with its bone, or with the body.
    Along,
    /// `@`: it is where its bone is, but does not turn with it.
    Level,
    /// `#`: it is on one spot of its bone, but does not turn with it.
    Pinned,
    /// `*`: it is over the head.
    OverHead,
}

/// How large the effect of a row is [F OpenVSRO, e404152d5].
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub enum EffectSize {
    /// The same on every body.
    Own,
    /// It goes by how tall the body is, [`CharacterEffects::height`].
    Height,
    /// As much larger than its model as the body is, times this.
    Body(f32),
}

/// What a row does to the body of its character [F OpenVSRO, e404152d5].
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub enum BodyChange {
    Colors(Pulse),
    /// It grows to so many times its height, in so many seconds.
    Grows {
        times: f32,
        secs: f32,
    },
}

/// Two colours, red, green and blue, that something goes back and forth between.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pulse {
    pub colors: [[f32; 3]; 2],
    /// From one to the other.
    pub secs: f32,
}

/// One `skilleffectset` row: a single `.efp` emission.
#[derive(Debug, Clone)]
pub struct SkillEmission {
    pub phase: EffectPhase,
    /// 0 = at animation start, N = at the Nth typ-1 animation event keytime.
    pub start_event: u32,
    /// `AT_ONE_FOLLOW`, `AT_LOOP`, `AT_MOV_1TAR`, ...
    pub act_type: String,
    /// How many times a firework goes off, how many stand in one place or leave together
    /// (`CreateCnt`, col 11).
    pub times: u32,
    /// It flies on from one of those whom the skill strikes to the next (`AT_MOV_SPLASH`).
    pub goes_on: bool,
    /// It leaves away from where it is to go, and turns round on its way (`MOV_HWAN`).
    pub swings: bool,
    /// Path inside Particles.pk2, forward slashes, e.g. `system/system_hwan_keep.efp`.
    pub efp_path: String,
    /// Attach bone (`Bip01 Spine`); `None` = character root.
    pub start_bone: Option<String>,
    pub hold: Hold,
    /// Offset relative to the attach bone, in SRO resource units.
    pub start_offset: Vec3,
    /// The turn that something on its caster has there (`Rotate`, col 24).
    pub turn: Quat,
    pub size: EffectSize,
    /// Second effect object (`ObjName2`, col 23): what a flying object bursts
    /// into where it lands. `particles://` path.
    pub impact_efp: Option<String>,
    /// Where at the target a flying object lands and a standing one stands
    /// (`TargetOffset`, col 22), in SRO resource units.
    pub target_offset: Vec3,
    /// That is from its top, not from its feet: `*` as its `TargetBone`, col 21.
    pub over_target: bool,
    /// That is from this bone of it, such as `Bip01 Head`.
    pub target_bone: Option<String>,
    /// How a flying object leaves the straight line to its target.
    pub arc: Option<Arc>,
    /// It flies to no target, but this way from its caster (`SpecKind`, col 16).
    pub away: Option<Away>,
    /// How the cut of a blow is rolled about the look of its caster (`SCT_RUT` in column 25).
    pub cut: Option<Cut>,
    /// `MovTypeSpeed` arg 1: per-row emission stagger in ms (Snow Storm
    /// spreads 20 icicles over 0..900 ms).
    pub mov_delay_ms: u32,
    /// `MovTypeSpeed` args 2 and 3: the speed of a flying object in units/s, somewhere
    /// between the two. An object of `AT_TARGET` that has one falls from `StartOffset` to
    /// `TargetOffset`.
    pub speed: [f32; 2],
    /// Sound of the arrival of a projectile (col 27), a path inside Data.pk2.
    pub arrival_sound: Option<String>,
    /// How it shakes the view where what it sends flying lands (`SCT_SHAKECAM_MOV0` to
    /// `SCT_SHAKECAM_MOV3` in column 25).
    pub arrival_shake: Option<Shake>,
    /// Its object is a model that moves by itself (`SCT_MOVER` in column 25): the
    /// falcon of an archer, in 3 rows.
    pub mover: bool,
    /// Its object is an arrow, which has the trail and the power of the skill on it
    /// (`SCT_ARROW` in column 25).
    pub arrow: bool,
    /// What [`Self::sends`] calls this one (`ID`, col 7). 0 = nothing.
    pub id: u8,
    /// It has no object of its own, but sends off what the caster holds since that row
    /// (`Trade`, col 9). 0 = none.
    pub sends: u8,
    /// How long it takes to show and to go, in ms (`Fade`, col 12). Less than 0: it goes at
    /// once.
    pub fade: [i32; 2],
}

impl SkillEmission {
    /// Its object is a model, not an effect.
    pub fn is_model(&self) -> bool {
        self.efp_path.ends_with(".bsr") || self.is_weapon()
    }

    /// Its object is the weapon of who casts it, which leaves the hand.
    pub fn is_weapon(&self) -> bool {
        self.efp_path.ends_with("WEAPON")
    }

    /// The seconds in which it comes into sight, and goes out of it.
    pub fn fade_secs(&self) -> f32 {
        self.fade[0].max(0) as f32 / 1000.0
    }
}

/// The way of a flying object over the straight line to its target, which is half a sine
/// (`MOV_UPR` in col 14, `Param` in col 15) [F OpenVSRO, e404152d5].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arc {
    /// How high it gets, as a part of the distance.
    pub height: f32,
    /// How far it leans from upright towards -x of its caster, in radians: somewhere between
    /// the two.
    pub lean: [f32; 2],
}

/// Where the shards of a skill fly that has no target for them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Away {
    /// How far off the look of its caster, in radians.
    pub turned: f32,
    /// How far, in units.
    pub distance: f32,
    /// After every so many units one more of them is left standing.
    pub apart: f32,
}

/// How the cut of a blow lies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cut {
    Rolled(Quat),
    /// By the weapon and its swing, as the ordinary blows have it.
    ByWeapon,
}

/// A `skilleffectset` row that puts out what the caster holds (`Kill`, col 10). A row can do
/// so and show nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillEnd {
    pub phase: EffectPhase,
    /// As in [`SkillEmission::start_event`].
    pub start_event: u32,
    /// The [`SkillEmission::id`] of what it puts out.
    pub id: u8,
}

/// The sound that a `skilleffectset` row begins with (col 26). A row can have
/// one and show nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillSound {
    pub phase: EffectPhase,
    /// As in [`SkillEmission::start_event`].
    pub start_event: u32,
    /// `MovTypeSpeed` arg 1: how long the sound waits, in ms.
    pub delay_ms: u32,
    /// Path inside Data.pk2, forward slashes.
    pub path: String,
}

/// How hard the view shakes, from `SCT_SHAKECAM0` to `SCT_SHAKECAM3`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shake {
    Light,
    Strong,
    Stronger,
    Strongest,
}

/// The shake that a `skilleffectset` row begins with (col 25). A row can have one and show
/// nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillShake {
    pub phase: EffectPhase,
    /// As in [`SkillEmission::start_event`].
    pub start_event: u32,
    pub shake: Shake,
}

/// A skill with its animation binding and all its emissions.
#[derive(Debug, Clone)]
pub struct SkillEntry {
    pub aniset: SkillAniSet,
    pub emissions: Vec<SkillEmission>,
    /// No two of them are alike: a skill whose rows all name one sound makes it once.
    pub sounds: Vec<SkillSound>,
    /// As long as it runs.
    pub changes: Vec<BodyChange>,
    pub shakes: Vec<SkillShake>,
    pub ends: Vec<SkillEnd>,
    /// Whether a row of its own shows its hits. The turns of such an aura show its shot
    /// `[F OpenVSRO, e404152d5]`.
    pub keyed: bool,
}

impl SkillEntry {
    /// The entry of a skill without the rows of its effects.
    fn of(aniset: SkillAniSet) -> Self {
        Self {
            aniset,
            emissions: Vec::new(),
            sounds: Vec::new(),
            changes: Vec::new(),
            shakes: Vec::new(),
            ends: Vec::new(),
            keyed: false,
        }
    }
}

/// Parsed skilleffect.txt. `skills` preserves file order for UI listings.
#[derive(Resource, Debug, Default, Clone)]
pub struct SkillEffectTable {
    pub skills: Vec<SkillEntry>,
    pub by_codename: HashMap<String, usize>,
    /// By the codename of the character.
    pub characters: HashMap<String, CharacterEffects>,
}

/// A character's row of `characterInfo`.
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterEffects {
    /// The object of its rows in `effectsound.txt`.
    pub sound_class: String,
    /// How many times as tall as a man it is.
    pub height: f32,
    pub ride: Option<Ride>,
    /// The model it dies into, an asset path.
    pub death_model: Option<String>,
    /// What it gives off when it is hit, such as blood. A path inside Particles.pk2.
    pub hit_efp: Option<String>,
    /// How far above its feet a hit on it shows, in units.
    pub hit_height: f32,
    /// How far from its middle towards who strikes, in units.
    pub hit_reach: f32,
    /// Its rows of what it gives off all the time, as if they were a skill.
    pub keep: String,
    /// Whether a storm comes with it.
    pub storm: bool,
    /// The music of its fight, an asset path.
    pub music: Option<String>,
}

impl CharacterEffects {
    /// How far off its feet a hit out of the direction `from` shows.
    pub fn hit_from(&self, from: Vec3) -> Vec3 {
        from.normalize_or_zero() * self.hit_reach + Vec3::Y * self.hit_height
    }
}

/// What a character comes riding on.
#[derive(Debug, Clone, PartialEq)]
pub struct Ride {
    /// An asset path.
    pub model: String,
    pub typ: RideType,
}

/// How a rider and its ride go together. Both are at the place of the character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RideType {
    /// `none`: the rider sits on the bone `saddle` of its ride.
    Saddle,
    /// `RT_FIXED`: the ride does not turn with its rider.
    Fixed,
    /// `RT_DUMMY`: the ride turns with its rider.
    Dummy,
}

/// Maps a symbolic animation slot to the .bsr animation type id.
///
/// Verified against chinaman_adventurer.bsr / tahomet.bsr group tables
/// cross-referenced with skill codenames ↔ .ban stems; the type-id blocks
/// are non-contiguous, so the ATTACK series is a table rather than a formula
/// (see the `ANI_ATTACK` arm).
pub fn slot_to_anim_type(slot: &str) -> Option<u32> {
    let slot = slot.trim();
    if slot.is_empty() || slot.eq_ignore_ascii_case("none") {
        return None;
    }
    let digits = |prefix: &str| -> Option<u32> {
        slot.strip_prefix(prefix)
            .and_then(|rest| rest.parse::<u32>().ok())
    };
    if slot == "ANI_SHOT" {
        return Some(191);
    }
    if let Some(n) = digits("ANI_ATTACK") {
        // The ATTACK ids are not a run: 187-189 are HAMMER/HANDLOOF/TROW and
        // 191 is SHOT, so the series jumps twice. Extrapolating `178 + n` past
        // ATTACK8 therefore landed ATTACK9 on HAMMER and shifted ATTACK10+ by
        // two. `ResourceAnimationType` (JMX-File-Editor `PrimAnimationType.cs`
        // :29-43; ATTACK16 only in SilkroadDoc-wiki `ResourceAnimationType.md`
        // :42) — every id below is also corpus-verified against the .bsr group
        // tables, where ATTACK8..16 match their `*_attackNN` clip at 100%.
        return match n {
            1 => Some(2),
            2 => Some(5),
            3 => Some(16),
            4 => Some(17),
            5 => Some(183),
            6 => Some(184),
            7 => Some(185),
            8 => Some(186),
            9 => Some(190),
            10 => Some(192),
            11 => Some(193),
            12 => Some(194),
            13 => Some(195),
            14 => Some(196),
            15 => Some(197),
            16 => Some(198),
            // ATTACK17+ has no id in either enum.
            _ => None,
        };
    }
    if let Some(n) = digits("ANI_SKILL_") {
        return match n {
            1..=10 => Some(25 + n),
            11..=20 => Some(57 + n),
            21..=40 => Some(80 + n),
            n @ 41.. => Some(82 + n),
            _ => None,
        };
    }
    if let Some(x) = digits("ANI_READY") {
        return Some(39 + x);
    }
    if let Some(x) = digits("ANI_WAIT") {
        return Some(90 + x);
    }
    None
}

fn field<'a>(row: &'a [&'a str], idx: usize) -> &'a str {
    row.get(idx).map(|s| s.trim()).unwrap_or("")
}

fn is_none(value: &str) -> bool {
    value.is_empty() || value.eq_ignore_ascii_case("none")
}

/// The [`Afterimage`] of a `skillaniset2` row, whose colour is `a,r,g,b`.
fn parse_afterimage(row: &[&str]) -> Option<Afterimage> {
    let texture = field(row, 18);
    if is_none(texture) {
        return None;
    }
    let mut colour = field(row, 16)
        .split(',')
        .map(|part| part.trim().parse::<u8>());
    let mut channel = || colour.next()?.ok();
    let (alpha, red, green, blue) = (channel()?, channel()?, channel()?, channel()?);
    Some(Afterimage {
        life_ms: field(row, 15).parse::<u32>().ok()? as u8,
        colour: Color::srgba_u8(red, green, blue, alpha),
        texture: format!("textures/{}", texture.to_lowercase()),
    })
}

/// The path inside Data.pk2 of a sound column's file. All sounds lie in one folder.
fn sound_path(value: &str) -> Option<String> {
    let file = value.replace('\\', "/").to_lowercase();
    (!is_none(value)).then(|| format!("prim/snd/{file}"))
}

/// How a row shakes the view, if its script column has one of the four commands that begin
/// with `command`.
fn parse_shake(script: &str, command: &str) -> Option<Shake> {
    Some(match script.strip_prefix(command)? {
        "0" => Shake::Light,
        "1" => Shake::Strong,
        "2" => Shake::Stronger,
        "3" => Shake::Strongest,
        _ => return None,
    })
}

/// `SCT_MAT,<red>,<green>,<blue>,<red>,<green>,<blue>,<ms>` or `SCT_CHAR_SCALE,<times>,<ms>`.
fn parse_change(script: &str) -> Option<BodyChange> {
    let (command, values) = script.split_once(',')?;
    let values = values.split(',').map(|value| value.trim().parse());
    let values: Vec<f32> = values.collect::<Result<_, _>>().ok()?;
    Some(match (command, values.as_slice()) {
        ("SCT_MAT", &[r, g, b, to_r, to_g, to_b, ms]) => BodyChange::Colors(Pulse {
            colors: [[r, g, b], [to_r, to_g, to_b]],
            secs: ms / 1000.0,
        }),
        ("SCT_CHAR_SCALE", &[times, ms]) => BodyChange::Grows {
            times,
            secs: ms / 1000.0,
        },
        _ => return None,
    })
}

/// The asset path of a model column's file.
fn model_path(value: &str) -> Option<String> {
    let file = value.trim().replace('\\', "/").to_lowercase();
    (!is_none(&file)).then(|| format!("data://{file}"))
}

fn parse_vec3(value: &str) -> Vec3 {
    let mut parts = value.split(',').map(|p| p.trim().parse::<f32>());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(x)), Some(Ok(y)), Some(Ok(z))) => Vec3::new(x, y, z),
        _ => Vec3::ZERO,
    }
}

/// Up to 360 the degrees of `value` turn x towards z, the next 360 turn y towards z, and all
/// after them x towards y.
fn parse_turn(value: &str) -> Quat {
    let degrees: i32 = value.trim().parse().unwrap_or(0);
    let past = |whole: i32| ((degrees - whole) as f32).to_radians();
    match degrees {
        ..=360 => Quat::from_rotation_y(-past(0)),
        361..=720 => Quat::from_rotation_x(past(360)),
        _ => Quat::from_rotation_z(past(720)),
    }
}

/// `true,<degrees>,<distance>,<units apart>,...`, or `false`.
fn parse_away(value: &str) -> Option<Away> {
    let way = value.strip_prefix("true,")?;
    let mut numbers = way.split(',').map(|part| part.trim().parse::<f32>());
    let mut number = || numbers.next()?.ok();
    Some(Away {
        turned: number()?.to_radians(),
        distance: number()?,
        apart: number().filter(|&apart| apart > 0.0)?,
    })
}

impl Cut {
    /// Up to a full turn it rolls from x to y, the degrees after that tip it from y to z.
    pub fn at(degrees: f32) -> Self {
        Self::Rolled(match degrees {
            ..360.0 => Quat::from_rotation_z(degrees.to_radians()),
            _ => Quat::from_rotation_x((degrees - 360.0).to_radians()),
        })
    }
}

fn parse_cut(script: &str) -> Option<Cut> {
    let degrees: f32 = script.strip_prefix("SCT_RUT,")?.trim().parse().ok()?;
    Some(match degrees {
        ..0.0 => Cut::ByWeapon,
        _ => Cut::at(degrees),
    })
}

fn parse_phase(value: &str) -> EffectPhase {
    match value {
        "SHOT" => EffectPhase::Shot,
        "ACT_S" => EffectPhase::ActS,
        "ACT_L" => EffectPhase::ActL,
        "READY" => EffectPhase::Ready,
        "WAIT" => EffectPhase::Wait,
        "DEACT" => EffectPhase::Deact,
        "S_RETURN" => EffectPhase::Return,
        "ACT_OS" => EffectPhase::ActOs,
        "ACT_OL" => EffectPhase::ActOl,
        _ => EffectPhase::Other,
    }
}

/// `Scale` (col 6) is for what a state shows, and for two of the kinds that are at the target of
/// a cast. The rest of a cast goes by its caster. `SCT_EFFECT_SCALE` (col 25) comes on top.
fn parse_size(phase: EffectPhase, act_type: &str, scale: &str, script: &str) -> EffectSize {
    let times = script.strip_prefix("SCT_EFFECT_SCALE,");
    let times = times.and_then(|times| times.trim().parse().ok());
    let body = EffectSize::Body(times.unwrap_or(1.0));
    let by_scale = match scale {
        "CHAR_BASE" => EffectSize::Height,
        "MOB_BASE" => body,
        _ => EffectSize::Own,
    };
    match (phase, act_type) {
        (_, "AT_TARGET_F" | "AT_DMG_POS") => by_scale,
        (EffectPhase::Shot, "AT_TARGET") => EffectSize::Own,
        (EffectPhase::Ready | EffectPhase::Wait | EffectPhase::Shot, _) => body,
        _ => by_scale,
    }
}

/// Parses the decoded file content into a [`SkillEffectTable`].
pub fn parse_skilleffect(content: &str) -> Result<SkillEffectTable, LoadError> {
    let mut table = SkillEffectTable::default();
    for row in Table::<CharacterInfoRow>::parse(content)?.rows() {
        let hit = parse_vec3(&row.hit_position);
        let efp = row.hit_effect.trim().to_lowercase();
        let typ = match row.ride_type.trim() {
            "RT_FIXED" => RideType::Fixed,
            "RT_DUMMY" => RideType::Dummy,
            _ => RideType::Saddle,
        };
        let (brings, music) = row.presence.split_once(',').unwrap_or((&row.presence, ""));
        let brings: u8 = brings.trim().parse().unwrap_or(0);
        let effects = CharacterEffects {
            sound_class: row.sound_class.clone(),
            height: row.size.map_or(1.0, |size| size / 2.0),
            ride: model_path(&row.ride).map(|model| Ride { model, typ }),
            death_model: model_path(&row.death_model),
            hit_efp: (!is_none(&efp)).then(|| format!("hiteffect/{efp}.efp")),
            hit_height: hit.y,
            hit_reach: -hit.z,
            keep: format!("EFFECT_AM_{}", row.codename),
            storm: brings & 1 != 0,
            music: (brings & 2 != 0).then(|| music_path(music.trim())),
        };
        let names = row.codenames().into_iter();
        let characters = names.map(|name| (name, effects.clone()));
        table.characters.extend(characters);
    }
    let mut disabled = HashSet::new();
    for aniset in Table::<SkillAniSetRow>::parse(content)?.rows() {
        let row = aniset.cells();
        let codename = field(&row, 2);
        if field(&row, 0) != "1" {
            disabled.insert(codename.to_string());
            continue;
        }
        if codename.is_empty() {
            continue;
        }
        if table.by_codename.contains_key(codename) {
            bevy::log::debug!("skilleffect: duplicate aniset row for {codename}");
            continue;
        }
        table
            .by_codename
            .insert(codename.to_string(), table.skills.len());
        let efp_field = |idx: usize| -> Option<String> {
            let value = field(&row, idx);
            (!is_none(value)).then(|| value.replace('\\', "/"))
        };
        let shots = field(&row, 9).split(',').map(str::trim);
        table.skills.push(SkillEntry::of(SkillAniSet {
            codename: codename.to_string(),
            priority: field(&row, 3).parse().unwrap_or(0),
            ani_group: field(&row, 6).to_string(),
            ani_ready: field(&row, 7).to_string(),
            ani_wait: field(&row, 8).to_string(),
            ani_shot: shots.clone().filter_map(slot_to_anim_type).collect(),
            strikes: [7, 8].into_iter().all(|col| is_none(field(&row, col)))
                && shots.clone().all(|slot| slot.starts_with("ANI_ATTACK")),
            damage_efp: efp_field(14),
            defense_efp: efp_field(13),
            arrow_tail: efp_field(20),
            arrow_force: efp_field(21),
            on_ground: efp_field(23),
            afterimage: parse_afterimage(&row),
            hides_weapon: match field(&row, 5) {
                "1" => Some(HidesWeapon::AtOnce),
                "2" => Some(HidesWeapon::AsItFlies),
                _ => None,
            },
            turn: match field(&row, 10) {
                "after" => Some(Turn::First),
                "before" => Some(Turn::Last),
                _ => None,
            },
            bends: match field(&row, 24) {
                "Roll" => Some(Vec3::NEG_Z),
                "RollR" => Some(Vec3::Z),
                "Yaw" => Some(Vec3::Y),
                _ => None,
            },
            attacks: !matches!(field(&row, 25), "" | "0"),
        }));
    }
    let mut orphaned = 0usize;
    for effectset in Table::<SkillEffectSetRow>::parse(content)?.rows() {
        let row = effectset.cells();
        let codename = field(&row, 1);
        // The ordinary blows have their row under the first level of the skill. A row of which
        // no other sheet knows is all there is of its skill [F OpenVSRO, e404152d5].
        let line = codename.strip_suffix("_01").unwrap_or(codename);
        let known = [codename, line]
            .into_iter()
            .find_map(|name| table.by_codename.get(name));
        let idx = match known {
            Some(&idx) => idx,
            None if codename.is_empty() || disabled.contains(codename) => {
                orphaned += 1;
                continue;
            }
            None => {
                let idx = table.skills.len();
                table.by_codename.insert(codename.to_string(), idx);
                table.skills.push(SkillEntry::of(SkillAniSet {
                    codename: codename.to_string(),
                    ..default()
                }));
                idx
            }
        };
        let mov_parts: Vec<&str> = field(&row, 14).split(',').collect();
        let mov_type = mov_parts.first().map(|ty| ty.trim()).unwrap_or("");
        let mov_num = |idx: usize| {
            mov_parts
                .get(idx)
                .and_then(|v| v.trim().parse::<f32>().ok())
                .unwrap_or(0.0)
        };
        let phase = parse_phase(field(&row, 2));
        let start_event = field(&row, 3).parse().unwrap_or(0);
        let mov_delay_ms = mov_num(1) as u32;
        let skill = &mut table.skills[idx];
        skill.keyed |= field(&row, 4) == "TRUE";
        if let Some(path) = sound_path(field(&row, 26)) {
            let sound = SkillSound {
                phase,
                start_event,
                delay_ms: mov_delay_ms,
                path,
            };
            if !skill.sounds.contains(&sound) {
                skill.sounds.push(sound);
            }
        }
        let script = field(&row, 25);
        if phase == EffectPhase::ActL {
            skill.changes.extend(parse_change(script));
        }
        if let Some(shake) = parse_shake(script, "SCT_SHAKECAM") {
            skill.shakes.push(SkillShake {
                phase,
                start_event,
                shake,
            });
        }
        let id = |col: usize| field(&row, col).parse::<u8>().unwrap_or(0);
        if id(10) != 0 {
            skill.ends.push(SkillEnd {
                phase,
                start_event,
                id: id(10),
            });
        }
        let obj_name = field(&row, 18);
        if is_none(obj_name) {
            continue;
        }
        let obj_path = field(&row, 17);
        let separator = if obj_path.is_empty() || obj_path.ends_with('\\') {
            ""
        } else {
            "\\"
        };
        let start_bone = field(&row, 19);
        let hold = match start_bone.chars().next() {
            Some('*') => Hold::OverHead,
            Some('@') => Hold::Level,
            Some('#') => Hold::Pinned,
            _ => Hold::Along,
        };
        let start_bone = start_bone.trim_start_matches(['*', '@', '#']);
        let obj_name2 = field(&row, 23);
        let act_type = field(&row, 13);
        // Such a one flies straight, and is neither heard nor felt where it lands.
        let goes_on = act_type == "AT_MOV_SPLASH";
        // Nor does such a one burst, and it is gone once it is there.
        let swings = mov_type == "MOV_HWAN";
        // The other types fly straight, also the one row with a `MOV_MOV_UPR`.
        let arc = (mov_type == "MOV_UPR" && !goes_on).then(|| {
            let [height, from, to] = parse_vec3(field(&row, 15)).to_array();
            Arc {
                height: height / 1000.0,
                lean: [from.to_radians(), to.to_radians()],
            }
        });
        let target_bone = field(&row, 21);
        let mut fade = field(&row, 12).split(',').map(|ms| ms.trim().parse());
        let mut fade = || fade.next().and_then(Result::ok).unwrap_or(0);
        skill.emissions.push(SkillEmission {
            phase,
            start_event,
            act_type: act_type.to_string(),
            times: field(&row, 11).parse().unwrap_or(0),
            goes_on,
            swings,
            efp_path: format!("{obj_path}{separator}{obj_name}").replace('\\', "/"),
            start_bone: (!is_none(start_bone)).then(|| start_bone.to_string()),
            hold,
            start_offset: parse_vec3(field(&row, 20)),
            turn: parse_turn(field(&row, 24)),
            size: parse_size(phase, act_type, field(&row, 6), script),
            impact_efp: (!swings && !is_none(obj_name2) && obj_name2.ends_with(".efp"))
                .then(|| obj_name2.replace('\\', "/")),
            target_offset: parse_vec3(field(&row, 22)),
            over_target: target_bone.starts_with('*'),
            target_bone: (!is_none(target_bone) && !target_bone.starts_with('*'))
                .then(|| target_bone.to_string()),
            arc,
            away: parse_away(field(&row, 16)),
            cut: parse_cut(script),
            mov_delay_ms,
            speed: [mov_num(2), mov_num(3)],
            arrival_sound: sound_path(field(&row, 27)).filter(|_| !goes_on),
            arrival_shake: parse_shake(script, "SCT_SHAKECAM_MOV").filter(|_| !goes_on),
            mover: script == "SCT_MOVER",
            arrow: script == "SCT_ARROW",
            id: id(7),
            sends: id(9),
            fade: [fade(), if swings { -1 } else { fade() }],
        });
    }
    if orphaned > 0 {
        bevy::log::debug!("skilleffect: {orphaned} effectset rows of disabled skills skipped");
    }
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_mapping() {
        assert_eq!(slot_to_anim_type("ANI_ATTACK1"), Some(2));
        assert_eq!(slot_to_anim_type("ANI_ATTACK2"), Some(5));
        assert_eq!(slot_to_anim_type("ANI_ATTACK3"), Some(16));
        assert_eq!(slot_to_anim_type("ANI_ATTACK4"), Some(17));
        assert_eq!(slot_to_anim_type("ANI_ATTACK5"), Some(183));
        assert_eq!(slot_to_anim_type("ANI_ATTACK6"), Some(184));
        assert_eq!(slot_to_anim_type("ANI_ATTACK7"), Some(185));
        assert_eq!(slot_to_anim_type("ANI_ATTACK8"), Some(186));
        // The series jumps over HAMMER/HANDLOOF/TROW (187-189) here, then over
        // SHOT (191) — the `178 + n` extrapolation put ATTACK9 on HAMMER and
        // shifted ATTACK10+ by two.
        assert_eq!(slot_to_anim_type("ANI_ATTACK9"), Some(190));
        assert_eq!(slot_to_anim_type("ANI_ATTACK10"), Some(192));
        assert_eq!(slot_to_anim_type("ANI_ATTACK11"), Some(193));
        assert_eq!(slot_to_anim_type("ANI_ATTACK12"), Some(194));
        assert_eq!(slot_to_anim_type("ANI_ATTACK13"), Some(195));
        assert_eq!(slot_to_anim_type("ANI_ATTACK14"), Some(196));
        assert_eq!(slot_to_anim_type("ANI_ATTACK15"), Some(197));
        assert_eq!(slot_to_anim_type("ANI_ATTACK16"), Some(198));
        // ATTACK17+ has no id in either enum — it must not extrapolate into
        // the READY/WAIT block that follows at 199+.
        assert_eq!(slot_to_anim_type("ANI_ATTACK17"), None);
        assert_eq!(slot_to_anim_type("ANI_SKILL_1"), Some(26));
        assert_eq!(slot_to_anim_type("ANI_SKILL_10"), Some(35));
        assert_eq!(slot_to_anim_type("ANI_SKILL_11"), Some(68));
        assert_eq!(slot_to_anim_type("ANI_SKILL_20"), Some(77));
        assert_eq!(slot_to_anim_type("ANI_SKILL_21"), Some(101));
        assert_eq!(slot_to_anim_type("ANI_SKILL_40"), Some(120));
        assert_eq!(slot_to_anim_type("ANI_SKILL_41"), Some(123));
        assert_eq!(slot_to_anim_type("ANI_READY01"), Some(40));
        assert_eq!(slot_to_anim_type("ANI_READY04"), Some(43));
        assert_eq!(slot_to_anim_type("ANI_WAIT02"), Some(92));
        assert_eq!(slot_to_anim_type("ANI_SHOT"), Some(191));
        assert_eq!(slot_to_anim_type("none"), None);
        assert_eq!(slot_to_anim_type(""), None);
        assert_eq!(slot_to_anim_type("ANI_BOGUS"), None);
    }

    fn row(fields: &[(usize, &str)], len: usize) -> String {
        let mut cols = vec![""; len];
        for &(idx, value) in fields {
            cols[idx] = value;
        }
        cols.join("\t")
    }

    #[test]
    fn parse_sample() {
        let aniset = row(
            &[
                (0, "1"),
                (1, "test skill"),
                (2, "SKILL_TEST_A"),
                (6, "SWORD"),
                (7, "none"),
                (8, "none"),
                (9, "ANI_SKILL_1"),
                (14, "hiteffect\\hit_3_bow.efp"),
                (20, "skill\\china\\mirage_bow_critical.efp"),
                (21, "none"),
                (23, "skill\\china\\water_harmony_keep_a.efp"),
                (25, "1"),
            ],
            27,
        );
        let cure = row(&[(0, "1"), (2, "SKILL_TEST_B"), (25, "0")], 27);
        let shot = row(
            &[
                (0, "test skill"),
                (1, "SKILL_TEST_A"),
                (2, "SHOT"),
                (3, "1"),
                (13, "AT_ONE_FOLLOW"),
                (17, "hiteffect\\"),
                (18, "hit_1_cut_smash.efp"),
                (19, "Bip01 Spine"),
                (20, "0,10,-13"),
                (22, "0,10,0"),
                (23, "skill\\china\\bow_area_bomb_a.efp"),
            ],
            28,
        );
        let loop_row = row(
            &[
                (0, "-"),
                (1, "SKILL_TEST_A"),
                (2, "ACT_L"),
                (3, "0"),
                (13, "AT_LOOP"),
                (17, "system\\"),
                (18, "system_hwan_keep.efp"),
                (19, "none"),
                (20, "none"),
            ],
            28,
        );
        let orphan = row(&[(1, "SKILL_UNKNOWN"), (18, "x.efp")], 28);
        let first_level = row(&[(1, "SKILL_TEST_A_01"), (18, "y.efp")], 28);
        let disabled = row(&[(0, "0"), (2, "SKILL_DISABLED")], 27);
        let of_disabled = row(&[(1, "SKILL_DISABLED"), (18, "z.efp")], 28);
        let content = format!(
            "#section\tskillaniset2\n//\tSkillName\tSkillID\n{aniset}\n{cure}\n{disabled}\n\
             #section\tskilleffectset\n{shot}\n{loop_row}\n{orphan}\n{first_level}\n\
             {of_disabled}\n"
        );

        let table = parse_skilleffect(&content).unwrap();
        assert_eq!(table.skills.len(), 3);
        let entry = |code: &str| &table.skills[table.by_codename[code]];
        let alone = entry("SKILL_UNKNOWN");
        assert!(alone.aniset.ani_shot.is_empty() && !alone.aniset.strikes);
        assert_eq!(alone.emissions[0].efp_path, "x.efp");
        assert!(!entry("SKILL_TEST_B").aniset.attacks);
        let entry = entry("SKILL_TEST_A");
        assert!(entry.aniset.attacks);
        assert_eq!(entry.aniset.ani_group, "SWORD");
        assert_eq!(entry.aniset.ani_shot, [26]);
        assert!(!entry.aniset.strikes);
        assert_eq!(
            entry.aniset.damage_efp.as_deref(),
            Some("hiteffect/hit_3_bow.efp")
        );
        assert_eq!(
            entry.aniset.arrow_tail.as_deref(),
            Some("skill/china/mirage_bow_critical.efp")
        );
        assert_eq!(entry.aniset.arrow_force, None);
        assert_eq!(
            entry.aniset.on_ground.as_deref(),
            Some("skill/china/water_harmony_keep_a.efp")
        );
        assert_eq!(entry.emissions.len(), 3);
        assert_eq!(entry.emissions[2].efp_path, "y.efp");

        let shot = &entry.emissions[0];
        assert_eq!(shot.phase, EffectPhase::Shot);
        assert_eq!(shot.start_event, 1);
        assert_eq!(shot.efp_path, "hiteffect/hit_1_cut_smash.efp");
        assert_eq!(shot.start_bone.as_deref(), Some("Bip01 Spine"));
        assert_eq!(shot.start_offset, Vec3::new(0.0, 10.0, -13.0));
        assert_eq!(
            shot.impact_efp.as_deref(),
            Some("skill/china/bow_area_bomb_a.efp")
        );
        assert_eq!(shot.target_offset, Vec3::new(0.0, 10.0, 0.0));

        let keep = &entry.emissions[1];
        assert_eq!(keep.phase, EffectPhase::ActL);
        assert_eq!(keep.act_type, "AT_LOOP");
        assert_eq!(keep.efp_path, "system/system_hwan_keep.efp");
        assert_eq!(keep.start_bone, None);
        assert_eq!(keep.start_offset, Vec3::ZERO);
        assert_eq!(keep.impact_efp, None);
    }

    #[test]
    fn a_skill_names_the_streak_of_its_blade() {
        let streak = |length: &str, colour: &str, texture: &str| {
            let cells = [
                (0, "1"),
                (2, "SKILL_TEST_A"),
                (15, length),
                (16, colour),
                (18, texture),
            ];
            let content = format!("#section\tskillaniset2\n{}\n", row(&cells, 27));
            let table = parse_skilleffect(&content).unwrap();
            table.skills[0].aniset.afterimage.clone()
        };
        let fire = Afterimage {
            life_ms: 120,
            colour: Color::srgba_u8(255, 128, 0, 200),
            texture: "textures/mirage_texture_fire.ddj".to_string(),
        };
        let named = streak("120", "200,255,128,0", "mirage_texture_fire.ddj");
        assert_eq!(named, Some(fire));
        assert_eq!(streak("120", "200,255,128,0", "none"), None);

        let too_long = streak("800", "200,255,128,0", "mirage_texture_fire.ddj");
        assert_eq!(too_long.unwrap().life_ms, 32);
    }

    #[test]
    fn a_row_shakes_the_view_when_it_begins_or_when_its_object_lands() {
        let aniset = row(&[(0, "1"), (2, "SKILL_TEST_A")], 27);
        let of = |phase, file, script| {
            let cells = [(1, "SKILL_TEST_A"), (2, phase), (18, file), (25, script)];
            row(&cells, 28)
        };
        let content = [
            "#section\tskillaniset2",
            &aniset,
            "#section\tskilleffectset",
            &of("READY", "none", "SCT_SHAKECAM0"),
            &of("SHOT", "rock.bsr", "SCT_SHAKECAM_MOV3"),
            &of("SHOT", "bow.bsr", "SCT_ARROW"),
        ];
        let table = parse_skilleffect(&content.join("\n")).unwrap();
        let skill = &table.skills[0];
        let begins = SkillShake {
            phase: EffectPhase::Ready,
            start_event: 0,
            shake: Shake::Light,
        };
        assert_eq!(skill.shakes, [begins]);
        let [rock, bow] = [0, 1].map(|at| skill.emissions[at].arrival_shake);
        assert_eq!((rock, bow), (Some(Shake::Strongest), None));
    }

    /// A row can have a sound and show nothing, and what several rows name is one sound.
    #[test]
    fn a_skill_has_the_sounds_of_its_rows() {
        let hit = [(8, "0,14,-3.6"), (9, "hit_2_RedBlood")];
        let fall = [(5, "res\\mob\\Wolf_die.bsr")];
        let wolves = row(
            &[
                &[
                    (0, "WOLF_09~10"),
                    (1, "DOG"),
                    (2, "1.5"),
                    (11, "3,Wolf.ogg"),
                ][..],
                &fall,
                &hit,
            ]
            .concat(),
            16,
        );
        let aniset = row(&[(0, "1"), (2, "SKILL_TEST_A"), (3, "2")], 27);
        let shot = |effect| {
            let cells = [
                (1, "SKILL_TEST_A"),
                (2, "SHOT"),
                (3, "1"),
                (14, "MOV_NONE,300"),
                (18, effect),
                (26, "Skill\\Fire.wav"),
                (27, "hit.wav"),
            ];
            row(&cells, 28)
        };
        let content = [
            "#section\tcharacterInfo",
            &wolves,
            "#section\tskillaniset2",
            &aniset,
            "#section\tskilleffectset",
            &shot("fire.efp"),
            &shot("none"),
        ];

        let table = parse_skilleffect(&content.join("\n")).unwrap();
        let wolf = CharacterEffects {
            sound_class: "DOG".to_string(),
            height: 0.75,
            ride: None,
            death_model: Some("data://res/mob/wolf_die.bsr".to_string()),
            hit_efp: Some("hiteffect/hit_2_redblood.efp".to_string()),
            hit_height: 14.0,
            hit_reach: 3.6,
            keep: "EFFECT_AM_WOLF_09~10".to_string(),
            storm: true,
            music: Some("music://wolf.ogg".to_string()),
        };
        assert_eq!(table.characters["WOLF_10"], wolf);
        let skill = &table.skills[0];
        assert_eq!(skill.aniset.priority, 2);
        let fire = SkillSound {
            phase: EffectPhase::Shot,
            start_event: 1,
            delay_ms: 300,
            path: "prim/snd/skill/fire.wav".to_string(),
        };
        assert_eq!(skill.sounds, [fire]);
        let [emission] = &skill.emissions[..] else {
            panic!("one of the rows shows something");
        };
        let hit = emission.arrival_sound.as_deref();
        assert_eq!(hit, Some("prim/snd/hit.wav"));
    }

    /// A curse, a frozen body, a blessing, the blow of a boss, and what is at its target.
    #[test]
    fn a_row_says_what_the_size_of_its_effect_goes_by() {
        use EffectPhase::{ActL, Shot};
        let size = |phase, act, scale| parse_size(phase, act, scale, "SCT_EFFECT_SCALE,3.0");
        let body = EffectSize::Body(3.0);
        assert_eq!(size(ActL, "AT_LOOP", "CHAR_BASE"), EffectSize::Height);
        assert_eq!(size(ActL, "AT_LOOP", "MOB_BASE"), body);
        assert_eq!(size(ActL, "AT_LOOP", "none"), EffectSize::Own);
        assert_eq!(size(Shot, "AT_ONE_FOLLOW", "none"), body);
        assert_eq!(size(Shot, "AT_TARGET", "MOB_BASE"), EffectSize::Own);
        assert_eq!(size(Shot, "AT_TARGET_F", "CHAR_BASE"), EffectSize::Height);
    }

    #[test]
    fn a_state_can_colour_the_body_or_make_it_larger() {
        let glow = BodyChange::Colors(Pulse {
            colors: [[64.0, 16.0, 0.0], [140.0, 32.0, 0.0]],
            secs: 1.0,
        });
        assert_eq!(parse_change("SCT_MAT,64,16,0,140,32,0,1000"), Some(glow));
        let larger = BodyChange::Grows {
            times: 1.1,
            secs: 1.0,
        };
        assert_eq!(parse_change("SCT_CHAR_SCALE,1.1,1000"), Some(larger));
        assert_eq!(parse_change("SCT_EFFECT_SCALE,3.0"), None);
    }

    #[test]
    fn a_character_can_come_riding() {
        let rows = [
            ("TIGERWOMAN", "none", "res\\mob\\BlueTiger.bsr"),
            ("ISHADE", "RT_FIXED", "res\\mob\\ice.bsr"),
            ("TAHOMET", "RT_DUMMY", "res\\mob\\devil.bsr"),
            ("WOLF", "none", "none"),
        ]
        .map(|(name, typ, ride)| row(&[(0, name), (3, typ), (4, ride)], 16));
        let content = format!("#section\tcharacterInfo\n{}\n", rows.join("\n"));

        let table = parse_skilleffect(&content).unwrap();
        let ride = |name: &str| table.characters[name].ride.clone();
        let on = |model: &str, typ| {
            let model = format!("data://res/mob/{model}.bsr");
            Some(Ride { model, typ })
        };
        assert_eq!(ride("TIGERWOMAN"), on("bluetiger", RideType::Saddle));
        assert_eq!(ride("ISHADE"), on("ice", RideType::Fixed));
        assert_eq!(ride("TAHOMET"), on("devil", RideType::Dummy));
        assert_eq!(ride("WOLF"), None);
    }

    /// The falcon of an archer, whose model moves by itself.
    #[test]
    fn a_falcon_is_a_mover() {
        let skill = "SKILL_CH_BOW_CALL_B";
        let aniset = row(&[(0, "1"), (2, skill)], 27);
        let falcon = [
            (1, skill),
            (2, "ACT_L"),
            (17, "res\\npc\\animal\\"),
            (18, "blackhawk.bsr"),
            (25, "SCT_MOVER"),
        ];
        let falcon = row(&falcon, 28);
        let content =
            format!("#section\tskillaniset2\n{aniset}\n#section\tskilleffectset\n{falcon}\n");
        let table = parse_skilleffect(&content).unwrap();
        let falcon = &table.skills[0].emissions[0];
        assert!(falcon.mover);
        assert_eq!(falcon.efp_path, "res/npc/animal/blackhawk.bsr");
    }

    #[test]
    fn the_degrees_of_a_row_say_which_way_its_effect_is_turned() {
        let skill = "SKILL_CH_SWORD_CHAIN_A";
        let aniset = row(&[(0, "1"), (2, skill)], 27);
        let turns = [
            ("0", [1.0, 2.0, 3.0]),
            ("90", [-3.0, 2.0, 1.0]),
            ("360", [1.0, 2.0, 3.0]),
            ("450", [1.0, -3.0, 2.0]),
            ("810", [-2.0, 1.0, 3.0]),
            ("990", [2.0, -1.0, 3.0]),
        ];
        for (degrees, expected) in turns {
            let cut = [(1, skill), (2, "SHOT"), (18, "cut.efp"), (24, degrees)];
            let cut = row(&cut, 28);
            let content =
                format!("#section\tskillaniset2\n{aniset}\n#section\tskilleffectset\n{cut}\n");
            let table = parse_skilleffect(&content).unwrap();
            let turned = table.skills[0].emissions[0].turn * Vec3::new(1.0, 2.0, 3.0);
            let expected = Vec3::from(expected);
            assert!(turned.abs_diff_eq(expected, 1e-5), "{degrees}: {turned}");
        }
    }

    #[test]
    fn the_sign_of_a_bone_is_not_a_part_of_its_name() {
        let skill = "SKILL_EU_BARD_DANCEA_A";
        let aniset = row(&[(0, "1"), (2, skill)], 27);
        let bones = [
            ("*", "none"),
            ("@Bip01", "*"),
            ("#Bip01 Head", "Bip01"),
            ("Bip01", "none"),
            ("none", "none"),
        ];
        let effects = bones.map(|(start, target)| {
            let effect = [
                (1, skill),
                (2, "ACT_L"),
                (18, "a.efp"),
                (19, start),
                (21, target),
            ];
            row(&effect, 28)
        });
        let effects = effects.join("\n");
        let content =
            format!("#section\tskillaniset2\n{aniset}\n#section\tskilleffectset\n{effects}\n");
        let table = parse_skilleffect(&content).unwrap();
        let read = table.skills[0].emissions.iter();
        let read = read.map(|effect| {
            (
                effect.hold,
                effect.start_bone.as_deref(),
                effect.over_target,
            )
        });
        let expected = [
            (Hold::OverHead, None, false),
            (Hold::Level, Some("Bip01"), true),
            (Hold::Pinned, Some("Bip01 Head"), false),
            (Hold::Along, Some("Bip01"), false),
            (Hold::Along, None, false),
        ];
        assert_eq!(read.collect::<Vec<_>>(), expected);
    }

    /// An arrow is in the hand until the second row sends it off in a bow. The third shows
    /// nothing, and puts out what has the number 4.
    #[test]
    fn a_row_says_how_what_is_held_goes_on() {
        let skill = "SKILL_CH_BOW_CHAIN_A";
        let aniset = row(&[(0, "1"), (2, skill)], 27);
        let rows: [&[(usize, &str)]; 3] = [
            &[
                (2, "READY"),
                (7, "3"),
                (12, "200"),
                (13, "AT_LOOP"),
                (18, "arrow.bsr"),
            ],
            &[
                (2, "SHOT"),
                (3, "1"),
                (9, "3"),
                (12, "300,-1"),
                (13, "AT_MOV_1TAR"),
                (14, "MOV_UPR,0,300,400"),
                (15, "500,-30,30"),
                (18, "arrow.bsr"),
            ],
            &[(2, "SHOT"), (3, "2"), (10, "4"), (18, "none")],
        ];
        let rows = rows.map(|cells| row(&[&[(1, skill)][..], cells].concat(), 28));
        let rows = rows.join("\n");
        let content =
            format!("#section\tskillaniset2\n{aniset}\n#section\tskilleffectset\n{rows}\n");
        let table = parse_skilleffect(&content).unwrap();
        let skill = &table.skills[0];
        let read = skill.emissions.iter();
        let read = read.map(|row| (row.id, row.sends, row.fade, row.speed, row.arc));
        let bow = Arc {
            height: 0.5,
            lean: [-30.0_f32, 30.0].map(f32::to_radians),
        };
        let expected = [
            (3, 0, [200, 0], [0.0, 0.0], None),
            (0, 3, [300, -1], [300.0, 400.0], Some(bow)),
        ];
        assert_eq!(read.collect::<Vec<_>>(), expected);
        let end = SkillEnd {
            phase: EffectPhase::Shot,
            start_event: 2,
            id: 4,
        };
        assert_eq!(skill.ends, [end]);
    }

    #[test]
    fn a_cut_is_rolled_a_full_turn_and_tipped_after_that() {
        let rolled = |degrees| match parse_cut(&format!("SCT_RUT,{degrees}")) {
            Some(Cut::Rolled(turn)) => (turn * Vec3::new(1.0, 2.0, 3.0)).round(),
            other => panic!("{degrees}: {other:?}"),
        };
        let expected = [[1.0, 2.0, 3.0], [-2.0, 1.0, 3.0], [1.0, -3.0, 2.0]];
        assert_eq!([0, 90, 450].map(rolled), expected.map(Vec3::from));
        assert_eq!(parse_cut("SCT_RUT,-1"), Some(Cut::ByWeapon));
    }

    /// End-to-end check of the skill table load path against the real
    /// archive: read from Media.pk2, decode, parse, and verify anchor facts.
    #[test]
    #[ignore = "needs Media.pk2; run with: cargo test -p client parses_real_skilleffect -- --ignored"]
    fn parses_real_skilleffect_table() {
        use bevy_pk2::prelude::Archive;
        use std::path::{Path, PathBuf};

        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("assets");
        let archive = Archive::configured(assets.join("Media.pk2"));
        let bytes = archive
            .read_file_bytes(Path::new("server_dep/silkroad/textdata/skilleffect.txt"))
            .expect("skilleffect.txt in Media.pk2");
        let table = parse_skilleffect(&sro_textdata::decode_textdata(&bytes)).unwrap();
        assert!(
            table.skills.len() > 1000,
            "only {} skills",
            table.skills.len()
        );

        let tiger_girl = &table.characters["MOB_CH_TIGERWOMAN"];
        let tiger = Ride {
            model: "data://res/mob/china/bluetiger.bsr".to_string(),
            typ: RideType::Saddle,
        };
        assert_eq!(tiger_girl.ride, Some(tiger));

        // sword smash A: SWORD group, shot = ANI_SKILL_1 = type 26,
        // hit effect fired at hit event 1
        let smash = &table.skills[table.by_codename["SKILL_CH_SWORD_SMASH_A"]];
        assert_eq!(smash.aniset.ani_group, "SWORD");
        assert_eq!(smash.aniset.ani_shot, [26]);
        let cut = smash
            .emissions
            .iter()
            .find(|em| em.efp_path == "hiteffect/hit_1_cut_smash.efp")
            .expect("smash cut emission");
        assert_eq!(cut.phase, EffectPhase::Shot);
        assert_eq!(cut.start_event, 1);
        let streak = smash.aniset.afterimage.as_ref().expect("smash streak");
        assert_eq!(streak.texture, "textures/mirage_texture_smash.ddj");

        // bow critical: the arrow trail + force glow live in the aniset row
        // (cols 20/21), not the effectset — they ride the flying arrow.
        let bow = &table.skills[table.by_codename["SKILL_CH_BOW_CRITICAL_C"]];
        assert_eq!(bow.aniset.ani_group, "BOW");
        assert_eq!(
            bow.aniset.damage_efp.as_deref(),
            Some("hiteffect/hit_3_critical.efp")
        );
        assert_eq!(
            bow.aniset.arrow_tail.as_deref(),
            Some("skill/china/mirage_bow_critical.efp")
        );
        assert_eq!(
            bow.aniset.arrow_force.as_deref(),
            Some("skill/china/force_bow_critical_b.efp")
        );

        // bow Area: the flying arrow (ObjName) carries an ObjName2 impact bomb
        // that explodes at the target — the effectset's second object.
        let area = &table.skills[table.by_codename["SKILL_CH_BOW_AREA_A"]];
        let bomb = area
            .emissions
            .iter()
            .find(|em| em.act_type.starts_with("AT_MOV"))
            .expect("bow area projectile");
        assert_eq!(
            bomb.impact_efp.as_deref(),
            Some("skill/china/bow_area_bomb_a.efp")
        );

        // hwan mode: ACT_S burst on Bip01 plus ACT_L keep loops on the spine
        let hwan = &table.skills[table.by_codename["SYSTEM_CH_HWANMODE"]];
        assert!(hwan.emissions.iter().any(|em| {
            em.phase == EffectPhase::ActS && em.start_bone.as_deref() == Some("Bip01")
        }));
        assert!(hwan.emissions.iter().any(|em| {
            em.phase == EffectPhase::ActL
                && em.act_type == "AT_LOOP"
                && em.start_bone.as_deref() == Some("Bip01 Spine")
                && em.efp_path == "system/system_hwan_keep.efp"
        }));
    }
}
