//! Reference data from the game's own tables, so that values like a
//! character's speeds come from the user's data rather than from code. The
//! tables are `sro_textdata`'s, the types the client reads them with, so each
//! column is named in one place and a spawn record's layout is decided by the
//! same mapping as in the client ([`SpawnTables`]); this module only finds
//! the files. Only what the server uses so far is read.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;
use std::path::Path;

use packets::agent::barena::ArenaGame;
use packets::agent::character_data::{ItemClass, ItemClassResolver};
use packets::agent::job::Job;
use packets::agent::pet::CosKind;
use sro_textdata::characterdata::{
    hp_factor, parse_usable_ids, CharacterData, CharacterDataRow, GuardKind, StructureCosts,
    StructureKind,
};
use sro_textdata::climate::RefClimate;
use sro_textdata::collectionbook::{CollectionBookTable, CollectionTheme};
use sro_textdata::gameworld::{
    fortress_areas, fortress_of_world, EventZone, RefGameWorld, RefGameWorldNpc, RefStartPos,
    RefWorldGroup, Region, StructureUpgrade, WorldGroupSetting,
};
use sro_textdata::itemdata::{ItemData, ItemDataRow};
use sro_textdata::leveldata::LevelData;
use sro_textdata::magicoption::MagicOptionData;
use sro_textdata::magicoptionassign::MagicOptionAssign;
use sro_textdata::mall::MallTable;
use sro_textdata::nest::{RefObjChar, RefObjCharExtraSkill, RefObjCommon, RefTactics};
use sro_textdata::npcpos::NpcPos;
use sro_textdata::optlevel::{Gifts, OptLevelTable};
use sro_textdata::quotation::ItemQuotation;
use sro_textdata::setitem::{SetItem, SetItems};
use sro_textdata::shops::{ShopCurrency, ShopLayout, ShopTab, ShopTable};
use sro_textdata::siegefortress::{
    BattleRankTable, ForgeWare, Fortress, FortressBlessing, FortressCave, FortressGuard,
};
use sro_textdata::siegereward::{RefSiegeFortressReward, RefSiegeQuest, RefSiegeQuestReward};
use sro_textdata::skilldata::{Masks, SkillData, SkillDataRow, Veil};
use sro_textdata::spawn::SpawnTables;
use sro_textdata::teleport::TeleportTable;
use sro_textdata::{decode_textdata, LoadError, Row, Table};

use crate::arena::{self, Arena};
use crate::boosts::{Boosts, Value};
use crate::drops::Drops;
use crate::gameworld::{self, GameWorld};
use crate::ground::Ground;
use crate::layer::Layer;
use crate::nest::{self, Nest, OwnCast, Tactics, NEST_FILES};
use crate::original::Switches;
use crate::quests::{self, Goal, Quest, Task, QUEST_FILES};
use crate::store::{Item, Position};
use crate::trigger::{self, Trigger};

/// The tables of the stores, as the client's store window reads them: NPC to
/// shop group, group to store, store to tab groups, tabs, goods, packages and
/// prices (`sro_textdata::shops`).
pub const SHOP_FILES: [&str; 7] = [
    "refshopgroup.txt",
    "refmappingshopgroup.txt",
    "refmappingshopwithtab.txt",
    "refshoptab.txt",
    "refshopgoods.txt",
    "refscrapofpackageitem.txt",
    "refpricepolicyofitem.txt",
];

/// What the item mall has besides the tables of the stores: its packages, and when
/// it sells those that it does not always sell (`sro_textdata::mall`).
const MALL_FILES: [&str; 2] = ["refpackageitem.txt", "refshopitemstockperiod.txt"];

/// The tables of the teleporters, as the client reads them:
/// the teleporters with their owners and places, the links between them, and
/// the gate buildings (`sro_textdata::teleport`).
pub const TELEPORT_FILES: [&str; 3] = [
    "teleportdata.txt",
    "teleportlink.txt",
    "teleportbuilding.txt",
];

/// The tables of the collection book: its themes, and the talismans of each
/// (`sro_textdata::collectionbook`).
const COLLECTION_FILES: [&str; 2] = ["collectionbook_theme.txt", "collectionbook_item.txt"];

/// The tables of what stands in the fortresses: its places, the worlds of those, and the
/// settings of the worlds (`sro_textdata::gameworld`).
const SIEGE_FILES: [&str; 4] = [
    "eventzonedata.txt",
    "gameworlddata.txt",
    "gameworldconfigdata.txt",
    "siegestructupgradedata.txt",
];

/// A place in a fortress at which a structure stands or can be built.
#[derive(Clone, Debug, PartialEq)]
pub struct SiegePlace {
    /// The number by which the clients are told of it.
    pub id: u32,
    pub fortress_id: u32,
    /// The object of the map that is where it is ([`Ground::named`]).
    pub name: String,
    /// What stands there at first, a model of characterdata.
    pub structure: u32,
}

/// A good a store sells for gold: its item, its price in gold and what it costs
/// besides (`sro_textdata::shops::ShopGood::besides`), and whether a buy of it
/// lands piece by piece (`sro_textdata::shops::ShopGood::per_piece`).
#[derive(Clone, Debug, PartialEq)]
pub struct Good {
    pub item: u32,
    pub price: u64,
    pub besides: Vec<(ShopCurrency, u64)>,
    pub per_piece: bool,
}

/// What the server takes from a characterdata row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterRef {
    /// Walk and run speed in world units per second.
    pub walk_speed: f32,
    pub run_speed: f32,
}

/// What a monster's record, selection and hits take from its characterdata row
/// and its rarity ([`MonsterRef::of_rarity`]), or a mount's from its row.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MonsterRef {
    pub max_hp: u32,
    /// Its class in the low four bits, 0 for an ordinary monster, and
    /// [`PARTY`] with a party monster.
    pub rarity: u8,
    /// Its level, 0 for a row without.
    pub level: u8,
    /// What killing it gives (ExpToGive), 0 for a row without.
    pub exp: u32,
    /// What it regains every 4 s (MaxContain), 0 for a row without.
    pub regeneration: u32,
    /// Walk and run speed in world units per second, 0 for a monster that
    /// does not move.
    pub walk_speed: f32,
    pub run_speed: f32,
    /// How far its body reaches from its centre, in world units.
    pub radius: f32,
    /// Its PD, PAR (percent) and ER, columns 71, 73 and 75, which its rarity
    /// leaves as they are (re-team reading, 2026-12-16).
    pub defense: f32,
    pub absorption: f32,
    pub parry: f32,
    /// Its MD and MAR, columns 72 and 74: what a magical hit meets instead of
    /// PD and PAR.
    pub mag_defense: f32,
    pub mag_absorption: f32,
    /// Its BR, column 76: the chance in percent that it blocks a hit.
    pub block: i32,
    /// Its HR and CHR, columns 77 and 78: what its own hits reckon with.
    pub hit: f32,
    pub critical: i32,
    /// What it keeps off of the states that hits bring: nothing without the
    /// exported tables.
    pub resists: RefObjChar,
    /// The side that a robber is on, a thief's or a hunter's (TypeID4 2 and 3). No other
    /// monster has one.
    pub side: Option<Job>,
}

/// What a party monster's rarity has besides its class.
pub const PARTY: u8 = 0x10;

impl MonsterRef {
    /// Whether it is one of those that come up where parties hunt.
    pub(crate) fn is_party_monster(&self) -> bool {
        self.rarity & 0xf0 == PARTY
    }

    /// Whether it is a unique monster, which the bosses of rarity 8 are not.
    pub(crate) fn is_unique(&self) -> bool {
        self.rarity & 0xf == 3
    }

    /// This ordinary monster with `rarity`. That gives it more HP
    /// ([`hp_factor`]) and makes a champion (1) 1.5 times, a giant (4) 3 times
    /// and an elite (6) 1.7 times as large and as fast [F OpenVSRO, e404152d5].
    /// 1126 of 1126 captured champions had 1.5 times both speeds of their row
    /// [V capture, peer vSRO].
    pub(crate) fn of_rarity(self, rarity: u8) -> MonsterRef {
        let size = match rarity & 0xf {
            1 => 1.5,
            4 => 3.0,
            6 => 1.7,
            _ => 1.0,
        };
        MonsterRef {
            max_hp: self.max_hp.saturating_mul(hp_factor(rarity)),
            rarity,
            walk_speed: self.walk_speed * size,
            run_speed: self.run_speed * size,
            radius: (self.radius * size).trunc(),
            ..self
        }
    }
}

/// What casting a skill takes, whatever the skill does ([`crate::casting`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cast {
    pub skill: u32,
    /// How long until it does what it does, in ms: Action_PreparingTime and
    /// Action_CastingTime together [F OpenVSRO, e404152d5].
    pub casting_ms: u32,
    /// Action_ActionDuration and Action_ReuseDelay, in ms.
    pub duration_ms: u32,
    pub reuse_ms: u32,
    /// The group it cools down with, 0 for none.
    pub group: u8,
    /// Consume_MP.
    pub mp: u32,
    /// The weapon types it is cast with (ReqCast_Weapon1 and 2), `None` for
    /// any.
    pub weapons: Option<(u8, u8)>,
    /// The gear it is cast with one piece of (`'reqi'`), as TypeID3 and TypeID4:
    /// (4, 1) is a shield, (6, 6) a bow. No cast skill of the user's
    /// skilldata names more than three; 64 passive ones want all they name.
    pub gear: [Option<(u8, u8)>; 3],
    pub ammo: Option<Ammo>,
    pub passives: Passives,
}

/// What a cast shoots (`'cnsm'`): 320 rows of the user's skilldata do, all of them attacks with
/// a bow or a crossbow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ammo {
    /// Its TypeID4: 1 for arrows, 2 for bolts.
    pub kind: u8,
    pub count: u16,
}

/// The values of passive skills that change what a skill does, by the names in its `'getv'`
/// ([`RefData::passive`]). The attacks of the Europeans grow with them as those of the
/// Chinese do with their masteries [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Passives {
    /// How many percent more its attack is.
    pub power: Option<&'static str>,
    /// How much nearer to the most of its attack a hit is, in percent of the way.
    pub aim: Option<&'static str>,
    /// How much further it reaches.
    pub reach: Option<&'static str>,
    /// How many percent longer it lasts.
    pub lasts: Option<&'static str>,
    /// How many percent less MP it costs.
    pub mp: Option<&'static str>,
    /// What each hit adds to its attack if it comes out of stealth.
    pub ambush: Option<&'static str>,
    /// How much more it deals for sure ([`AttackSkill::sure`]).
    pub sure: Option<&'static str>,
}

/// What a passive skill adds to the values of who learned it, as long as they wear what it
/// asks for (`'reqi'`, as in [`Cast::gear`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PassiveBoosts {
    pub boosts: Boosts,
    pub gear: [Option<(u8, u8)>; 3],
    /// Whether it asks for all of that gear (`'reqn'`).
    pub all_gear: bool,
}

impl Cast {
    /// How long its caster is busy with it, in ms.
    pub fn lasts_ms(&self) -> u32 {
        self.casting_ms + self.duration_ms
    }
}

/// An attack as skilldata holds it: a weapon's basic attack, or a skill cast
/// at a monster.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AttackSkill {
    pub cast: Cast,
    /// The skill a chain casts next (Basic_ChainCode).
    pub chain: Option<u32>,
    pub hits: u8,
    /// Whether it has no `'att'`: all that its hits deal is sure then, and none of them is
    /// critical or blocked [F OpenVSRO, e404152d5].
    pub bare: bool,
    /// Whether its hits deal nothing at all. What an aura deals comes later
    /// ([`RefData::pulse`]).
    pub harmless: bool,
    /// What each hit deals besides, whatever the defenses of whom it is on: this much, less
    /// for who is of a higher level (`'pdmg'`), or this percent of their most HP (`'pdm2'`)
    /// [F OpenVSRO, e404152d5].
    pub sure: u32,
    pub of_most_hp: u32,
    /// Whether each hit deals from five to ten times the level of who strikes instead, whatever
    /// the two are like ([`RefData::blow_of`]).
    pub by_level: bool,
    /// What percent of what its hits take who strikes gets as HP and as MP, but no more than
    /// whom they are on had of it (`'dmgt'`) [F OpenVSRO, e404152d5].
    pub drains: [u32; 2],
    /// Whether it calls helpers to the monster that casts it ([`SkillDataRow::helpers`]).
    pub calls: bool,
    /// Whether it is a [`Buff`] for the monster that casts it, or for its [`Buff::squad`]. It
    /// casts it as near to its target as an attack [F OpenVSRO, e404152d5].
    pub helps: bool,
    /// Which shape a monster has to have to cast it: 0 the first, else one it turns into.
    pub shape: u8,
    /// The shape that it gives the monster that casts it: its `'msch'` of 5 and 6
    /// [F OpenVSRO, e404152d5].
    pub turns: Option<u8>,
    /// Whether they can leave a state ([`SkillDataRow::leaves_states`]).
    pub states: bool,
    pub taunt: Taunt,
    /// The share of the attack one hit deals, in percent (`'att'`, second).
    pub percent: u16,
    /// What it adds to the least and the most attack (`'att'`, third and
    /// fourth).
    pub adds: (f32, f32),
    /// What it adds to both as it comes out of stealth ([`Passives::ambush`]), after all that
    /// grows them [F OpenVSRO, e404152d5].
    pub ambush: f32,
    /// Whether its hits can be critical: its `'att'` kind has 4 [V original
    /// server].
    pub critical: bool,
    /// Whether it hits against the magical defence: its `'att'` kind has 8
    /// [F OpenVSRO, e404152d5].
    pub magical: bool,
    /// Whether a 'dru' grows its damage: its `'att'` kind has 1 for near or 2
    /// for far [F OpenVSRO, e404152d5].
    pub dru: bool,
    /// The share of an imbue's damage that each of its hits carries, in percent
    /// (`'att'`, fifth); 0 for a skill that carries none.
    pub imbued: u16,
    /// The masteries whose higher level grows its attack, if it carries
    /// 'MAAT' ([`crate::values::growth`]).
    pub masteries: Option<(u32, u32)>,
    /// How far it reaches past the bodies, in world units.
    pub reach: f32,
    /// The weight a monster chooses it with among its attacks.
    pub weight: u32,
    /// Whether it is cast at a target. One that is not hits around its caster.
    pub targeted: bool,
    /// How it brings its caster to another place, if it does.
    pub leaps: Option<Leap>,
    /// Whether it goes the way its caster turned as the cast began, to where its target stood
    /// then, and hits whoever stands there as it lands (`'fitp'`) [F OpenVSRO, e404152d5].
    pub ahead: bool,
    /// Where it hits others than its target.
    pub area: Option<Area>,
    /// How its hits come again and again, if they do.
    pub curse: Option<Curse>,
}

impl AttackSkill {
    /// Whether it does something for its caster alone, so that no target has to be near.
    pub fn is_for_itself(&self) -> bool {
        self.calls || self.turns.is_some()
    }

    /// Whom it is after once it is cast at `target`: nobody, if it goes `ahead`.
    pub fn follows(&self, target: u32) -> Option<u32> {
        (!self.ahead).then_some(target)
    }
}

/// How a skill brings its caster to another place at once, `far` units off at the most
/// [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leap {
    pub far: f32,
    pub kind: LeapKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeapKind {
    /// Along the ground to a place on it, as everyone sees (`'tele'`).
    Run,
    /// To a place on the ground, where it is seen at once (`'tel2'`).
    Teleport,
    /// Along the ground up to its target, which it hits (`'tel3'`).
    Charge,
}

/// How much more an attack threatens a monster than its hits deal, by its `'tant'` or
/// `'tnt2'`: `percent` more and `adds`, to which `'pwtt'` adds `weapon` percent of the weapon
/// ([`crate::values::weapon_threat`]) [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Taunt {
    pub percent: u32,
    pub adds: u32,
    pub weapon: u32,
}

impl Taunt {
    /// What hits that `dealt` so much each threaten a monster with. Each raises again what
    /// those before threatened with, and one that deals nothing counts as 1
    /// [F OpenVSRO, e404152d5].
    pub fn threat(self, dealt: impl IntoIterator<Item = u32>) -> u32 {
        let more = 1.0 + f64::from(self.percent) / 100.0;
        dealt.into_iter().fold(0, |before, dealt| {
            (f64::from((before + dealt).max(1)) * more) as u32 + self.adds
        })
    }
}

/// How an attack goes on that hits nobody itself, but is on each of its targets from its cast
/// on, for `'dura'`: with [`Turns`], turning it to [`Stone`], or taking from what it has
/// ([`crate::boosts::Boosts::of`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curse {
    pub lasts_ms: u32,
    pub turns: Option<Turns>,
    pub stone: Option<Stone>,
    /// Whom it is on can aim at nobody but its caster (`'hitm'`) [F OpenVSRO, e404152d5].
    pub baits: bool,
    /// Its caster hears where whom it is on goes (`'hntp'`), for as long as this ties the two
    /// [F OpenVSRO, e404152d5].
    pub traces: Option<Link>,
}

/// How often a curse is a whole hit of its caster, whom it ties to its target (`'lnks'` with
/// `'lks2'`, `'puls'`) [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turns {
    pub every_ms: u32,
    /// How many different ones a caster may have on one target.
    pub most: usize,
}

/// What a curse takes off whom it turns to stone (`'stns'`): `percent` of its most HP, once
/// `first_ms` have passed and then every `every_ms` [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stone {
    pub first_ms: u32,
    pub percent: u32,
    pub every_ms: u32,
}

/// In [`Area::whom`]: the guild of the flag or the structure that has the skill, without its
/// union [F OpenVSRO, e404152d5].
pub(crate) const OF_GUILD: i64 = 32;

/// The monsters an attack hits besides its target, or the characters a heal is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub shape: Shape,
    /// How far the circle of an attack reaches past the bodies, or the line to each
    /// side, in world units.
    pub radius: f32,
    /// How many the attack hits at most, its target among them.
    pub most: usize,
    /// What each of them takes of what the one before does, in percent.
    pub share: u32,
    /// Whom it takes in, by its bits: 1 the caster, 2 who is on its side, 4 its
    /// party, 8 and 16 its enemies, [`OF_GUILD`] [F OpenVSRO, e404152d5].
    pub whom: i64,
}

/// What a heal gives, each time as HP and as MP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heal {
    pub fixed: [u32; 2],
    /// The percent of the maxima of whom it heals that it gives besides.
    pub of_max: [u32; 2],
    /// The percent of its caster's weapon it gives besides
    /// ([`crate::values::weapon_magic`], `'mwhh'` and `'mwmh'`).
    pub of_weapon: [u32; 2],
    /// How long until it gives them again, while it runs (`'puls'`).
    pub every_ms: Option<u32>,
    /// Whether the monsters that hunt whom it heals mind (AI_SkillType `H`, but not
    /// over a time [F OpenVSRO, e404152d5];
    /// [`Registrar::on_heal`](crate::registrar::Registrar::on_heal)).
    pub minded: bool,
}

/// What a skill or a pill does against the states of whom it is for
/// [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cure {
    /// The points of its strength that a state loses, in the order of the `Param1..6` of a
    /// pill: a skill has the same against each (`'curt'`).
    pub points: [u32; 6],
    /// The bits of the states with a level that it ends (`'curl'`), by this chance in
    /// percent, which is divided by how many levels they are above its own.
    pub ends: u32,
    pub percent: u32,
    pub level: u32,
    /// How many states it is for (`'rcur'`).
    pub most: usize,
}

/// How much less a skill lets the monsters in its area feel threatened by whom it is on
/// ([`Registrar::on_calm`](crate::registrar::Registrar::on_calm)) [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calm {
    /// So much (`'dtnt'`). Its percents are 0 in all 26 rows of the user's skilldata.
    pub fixed: u32,
    /// The percent of its caster's weapon besides ([`crate::values::weapon_magic`], `'mwdt'`).
    pub of_weapon: u32,
}

/// Where the others stand that an attack hits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// In a circle around the target.
    Circle,
    /// In a circle around the caster.
    CircleAroundCaster,
    /// On the line through the caster and the target, as far as the skill
    /// reaches.
    Line,
    /// On that line, as far as the target.
    LineToTarget,
    /// Near the target, the nearest first.
    Chain,
}

/// What a skill does to a character's good ([`RefData::buff`]): a buff that sits on
/// it for its `'dura'`, or a heal.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Buff {
    pub cast: Cast,
    /// Whether it runs at once, whatever its caster does (Basic_Activity 1);
    /// any other waits its turn and is cast over its casting time.
    pub at_once: bool,
    /// Whether it is on a character it is asked for with (Target_Required), who
    /// may be the caster if `on_caster` (TargetGroup_Self); any other is on its
    /// caster.
    pub targeted: bool,
    pub on_caster: bool,
    /// Whether that character has to be of its caster's party (TargetGroup_Party
    /// without TargetGroup_Ally).
    pub party_only: bool,
    /// How far it reaches past both bodies.
    pub reach: f32,
    /// Where those stand that it is on besides its target, or instead of one.
    pub area: Option<Area>,
    /// Whether it is on all monsters that fight whom its caster, one of them, fights, however
    /// far away they are (an `'efr'` of shape 7) [F OpenVSRO, e404152d5].
    pub squad: bool,
    /// Whether it goes on to the party as far as its area reaches while it runs on its
    /// caster, and ends for who leaves it (`'efta'` and an `'efr'` of kind 2).
    pub aura: bool,
    /// Whether it lies on the ground where its caster stood, for its `dura_ms`, and is on
    /// who stands in its area (an `'efr'` of kind 3).
    pub lies: bool,
    /// The percent of the defenses its receiver has that it adds to them at most, if
    /// that is limited (the third value of `'defp'`) [F OpenVSRO, e404152d5].
    pub most_defense: Option<u32>,
    /// The same for the STR or the INT it adds (the second value of `'stri'` or `'inti'`).
    pub most_stat: Option<u32>,
    /// How many percent of what the shield of its receiver gives them of physical defense
    /// it takes from this, and how many it adds to their physical attack (`'spda'`)
    /// [F OpenVSRO, e404152d5].
    pub of_shield: Option<[u32; 2]>,
    /// `None` for what works once, and for what has an [`Upkeep`] or only ends when who gave it
    /// takes it back.
    pub dura_ms: Option<u32>,
    /// Whether it goes on through a death, and its wearer cannot end it (`'nbuf'`)
    /// [F OpenVSRO, e404152d5].
    pub stays: bool,
    /// It runs until its caster ends it or has too few MP for this (`'onff'`).
    pub upkeep: Option<Upkeep>,
    pub music: Option<Music>,
    /// The percent of the hits on its caster that end it (`'skc'`, which has the rest of
    /// them) [F OpenVSRO, e404152d5].
    pub breaks: u32,
    /// Whether it ends when who has it strikes or casts (a bit of `'skc'`)
    /// [F OpenVSRO, e404152d5].
    pub ends_by_acts: bool,
    /// How it hides whom it is on (`'hide'`), what those see through who have it (`'dtt'`),
    /// and what all see through on whom it is (`'dttp'`) [F OpenVSRO, e404152d5].
    pub hides: Option<Veil>,
    pub sees: Option<Veil>,
    pub reveals: Option<Veil>,
    /// As whom who has it goes about.
    pub masks: Option<Masks>,
    /// Whether who has it is in the form of a beast, which changes no looks (`'msch'` 4).
    pub beast: bool,
    /// The percent of its maxima that who has it keeps of its HP and of its MP at most when it
    /// ends (`'chcr'`, `'cmcr'`) [F OpenVSRO, e404152d5].
    pub leaves: Option<[u32; 2]>,
    /// What it makes of the dead monster it is cast on, instead of a buff (`'mcap'`).
    pub captures: Option<Capture>,
    /// How many ms a passive skill lets it run longer, if one may ([`RefData::learned_buff`]).
    pub longer_ms: Option<u32>,
    /// What ties its caster to whom it is on (`'lnks'`).
    pub link: Option<Link>,
    /// The percent of each hit that the party of whom it is on takes for them
    /// (`'lkdd'`) [F OpenVSRO, e404152d5].
    pub divides: Option<u32>,
    /// The percent of each physical and of each magical hit on whom it is on that its
    /// caster takes for them (`'lkdr'`) [F OpenVSRO, e404152d5].
    pub takes: [u32; 2],
    /// The percent of the threat of whom it is on that counts for its caster instead
    /// (`'lkag'`) [F OpenVSRO, e404152d5].
    pub draws: Option<u32>,
    /// What its caster gets of each hit of whom it is on.
    pub feeds: Option<Feed>,
    /// Who hits whom it is on from less far away than this may come into its stun (`'abnb'`)
    /// [F OpenVSRO, e404152d5].
    pub stuns_within: Option<f32>,
    pub heal: Option<Heal>,
    pub revives: Option<Revival>,
    pub cures: Option<Cure>,
    pub calms: Option<Calm>,
    /// Whether no other of its group takes its place (`'cbuf'`).
    pub kept: bool,
    /// Basic_GroupID and Basic_Level (columns 2 and 7).
    pub group_id: i32,
    pub level: u8,
    /// The places it holds, 0 for none: the numbers in the three lower bytes of
    /// Action_Overlap, whose fourth is the cooldown group, and that of `'ovl2'`. What is
    /// [`Buff::music`] has only that one [F OpenVSRO, e404152d5].
    pub places: [u8; 4],
    pub wall: Option<Wall>,
    pub falcon: Option<Falcon>,
    /// Every how many ms it strikes the enemies around who has it, or around where it
    /// [lies](Self::lies) ([`RefData::pulse`]).
    pub pulse_ms: Option<u32>,
    /// Whether it [lies](Self::lies) in wait for an enemy of its caster ([`RefData::trap`]).
    pub traps: bool,
    /// The hits of its caster on whom it is on, again and again.
    pub curse: Option<Curse>,
    /// What it adds to the values of whom it is on while it runs.
    pub boosts: Boosts,
}

impl Buff {
    /// Whether it runs on whom it is on, or works once.
    pub fn runs(&self) -> bool {
        self.dura_ms.is_some() || self.upkeep.is_some() || self.stays
    }

    /// Whether it strikes who comes near instead of being on them.
    pub fn strikes(&self) -> bool {
        self.traps || self.pulse_ms.is_some()
    }

    /// The word of its 0xB070 (37 of 37 casts of imbues) [V capture, peer vSRO], and that of a
    /// heal's, which is an attack's [F OpenVSRO, e404152d5].
    pub fn word(&self) -> u16 {
        if self.runs() {
            0x3000
        } else {
            0x3002
        }
    }
}

/// What a skill makes of a dead monster (`'mcap'`) [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capture {
    /// The highest level that monster may have.
    pub most_level: u8,
    /// The item it leaves, which keeps what monster it was.
    pub item: u32,
}

/// A wall that takes the physical or the magical hits, or both, on who holds it (`'pw'`)
/// [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    pub physical: bool,
    pub magical: bool,
    /// How much it takes until it breaks.
    pub holds: u32,
    /// What it sets against a hit, the absorption in percent.
    pub defense: f32,
    pub absorption: f32,
}

/// A falcon that strikes whom its caster fights (`'summ'`): how often, and with what physical
/// power. All 17 rows of the user's skilldata have no magical one [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Falcon {
    pub every_ms: u32,
    pub power: u32,
}

/// The MP a buff takes of its caster each time so long has passed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Upkeep {
    pub every_ms: u32,
    pub mp: u32,
}

/// What a bard plays for their party.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Music {
    /// `'scls'` 1.
    Song,
    /// `'reqc'` 0x20: it needs a song on its dancer, their own or another's.
    Dance,
}

/// What a skill offers a dead character for standing up where it lies (`'resu'`)
/// [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Revival {
    /// The highest level of whom it raises.
    pub most_level: u8,
    /// The percent of the EXP its death took that it gets back.
    pub exp: u32,
    /// The HP and MP it stands up with, and those in percent of its maxima (`'heal'`).
    pub fixed: [u32; 2],
    pub of_max: [u32; 2],
    /// The buff that it takes on once it stands (`'rmut'`).
    pub then: Option<u32>,
}

/// A buff that its caster holds together with whom it is on, or with what it laid: it ends for
/// both once one of them lost it, or once they are further than `range` apart, if that is not
/// 0. A caster holds `most` of one row, or any number if that is 0, and none of another row
/// of the same `kind`, unless that is 0 [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub kind: i64,
    pub range: f32,
    pub most: u32,
}

/// The HP and MP that who holds a link gets of each hit of whom it is on, in percent of what
/// that took, but no more than `most` of either (`'lkdh'`) [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feed {
    pub percent: [u32; 2],
    pub most: u32,
}

/// The country of the European player models ([`RefData::country`]).
pub(crate) const EUROPE: u8 = 1;

/// The masteries of a character of China and of Europe, by country: the ids of
/// the weapon and magic schools in `skillmasterydata.txt` (257 to 276, 513 to 518)
/// [V PK2].
const MASTERIES: [&[u32]; 2] = [
    &[257, 258, 259, 273, 274, 275, 276],
    &[513, 514, 515, 516, 517, 518],
];

/// What the war for the fortresses brings those who fight in it.
#[derive(Default)]
pub(crate) struct WarRewards {
    /// The guild that holds a fortress after it.
    pub(crate) holding: Table<RefSiegeFortressReward>,
    pub(crate) deeds: Table<RefSiegeQuest>,
    pub(crate) of_deeds: Table<RefSiegeQuestReward>,
}

pub struct RefData {
    characters: CharacterData,
    /// What the server takes of the monster rows, read once: every step asks.
    monsters: HashMap<u32, MonsterRef>,
    /// The same of the mounts.
    mounts: BTreeMap<u32, MonsterRef>,
    /// The same of the companions.
    companions: BTreeMap<u32, MonsterRef>,
    items: ItemData,
    /// The blue values that equipment can have.
    magic_options: MagicOptionData,
    /// Which of them each kind of equipment falls with.
    options_of_loot: MagicOptionAssign,
    /// The gold a monster of a level drops, from `levelgold.txt`.
    level_gold: HashMap<u8, RangeInclusive<u32>>,
    drops: Drops,
    levels: LevelData,
    /// Where the data puts NPCs and monsters in the world that all share, in the order of
    /// `npcpos.txt`.
    pub nests: Vec<Nest>,
    /// By the number of the tactics.
    own_casts: HashMap<u32, Vec<OwnCast>>,
    /// The skills a monster has besides those of its row, by its model.
    more_skills: HashMap<u32, Vec<u32>>,
    /// Where the helpers of Haroeris and Seth come up, by its name.
    pub(crate) helper_places: HashMap<String, RefGameWorldNpc>,
    /// The worlds of which there are copies, by their ids.
    pub(crate) worlds: HashMap<u16, GameWorld>,
    /// What happens in each world when something else does, by the world's id.
    pub(crate) triggers: HashMap<u16, Vec<Trigger>>,
    /// Those of [`trigger::FILES`] that the user's data lacks. Without one of them nothing would
    /// ever open a door, so then all stand open.
    pub missing_triggers: Vec<&'static str>,
    /// The regions of `refregion.txt`: nobody gets into another one [F OpenVSRO,
    /// e404152d5].
    pub regions: Vec<u16>,
    /// The kinds of goods that a client searches by, by the type ids of the items.
    kinds: HashMap<(u32, u32, u32, u32), u32>,
    /// The regions in which characters may fight each other.
    battlefields: HashSet<u16>,
    /// The name of the land that a region is of.
    lands: HashMap<u16, String>,
    /// The regions whose robbers are Europe's.
    european: HashSet<u16>,
    /// The climates of the regions, by the regions' ids.
    region_climates: HashMap<u16, u32>,
    climates: Table<RefClimate>,
    /// What the special traders pay for the goods of other towns, by the trader and
    /// the good.
    quotations: BTreeMap<(u32, u32), ItemQuotation>,
    war_rewards: WarRewards,
    fortresses: Table<Fortress>,
    battle_ranks: BattleRankTable,
    forge_wares: Table<ForgeWare>,
    fortress_guards: Table<FortressGuard>,
    fortress_caves: Table<FortressCave>,
    fortress_blessings: Table<FortressBlessing>,
    /// How what a guild puts into a fortress behaves, by the name of its kind ([`kind_name`]).
    guard_tactics: HashMap<String, Tactics>,
    /// The places for structures in them, in the order of `eventzonedata.txt`.
    pub siege_places: Vec<SiegePlace>,
    /// The doors that worlds open and shut: of each the number of its zone in
    /// `eventzonedata.txt`, and its name, which the object of the map has that is where it is.
    pub(crate) doors: Vec<(u32, String)>,
    /// The arenas, by the game and by how many characters a team may have in them.
    pub(crate) arenas: HashMap<(ArenaGame, u8), Arena>,
    /// What each structure there is built up to, by its model.
    siege_steps: BTreeMap<u32, [Option<u32>; 4]>,
    /// Which fortress a region is of, if it is of one.
    fortress_regions: HashMap<u16, u32>,
    skills: SkillData,
    /// Their ids by their code names.
    skill_names: HashMap<String, u32>,
    /// Weapon type (TypeID4) → its basic attack's skill id.
    basic_skills: HashMap<u8, i32>,
    /// The passive skills that add to a value, read once: every hit asks.
    passive_boosts: HashMap<u32, PassiveBoosts>,
    /// The other skills as attacks, with no reach of their weapon yet, and those that are buffs,
    /// read once too: whoever walks up to a target asks in every step.
    attacks: HashMap<u32, AttackSkill>,
    buffs: HashMap<u32, Buff>,
    shops: ShopTable,
    mall: MallTable,
    teleports: TeleportTable,
    collection_book: CollectionBookTable,
    opt_levels: OptLevelTable,
    sets: SetItems,
    /// What the monsters stand on; the program reads it ([`Ground::read`]).
    pub ground: Ground,
    quests: Vec<Quest>,
    /// Where this server takes the original's way ([`crate::original`]).
    pub switches: Switches,
}

impl Default for RefData {
    fn default() -> Self {
        RefData {
            characters: CharacterData(HashMap::new()),
            monsters: HashMap::new(),
            mounts: BTreeMap::new(),
            companions: BTreeMap::new(),
            items: ItemData(HashMap::new()),
            magic_options: MagicOptionData::default(),
            options_of_loot: MagicOptionAssign::default(),
            level_gold: HashMap::new(),
            drops: Drops::default(),
            levels: LevelData::default(),
            nests: Vec::new(),
            worlds: HashMap::new(),
            triggers: HashMap::new(),
            missing_triggers: Vec::new(),
            regions: Vec::new(),
            kinds: HashMap::new(),
            battlefields: HashSet::new(),
            lands: HashMap::new(),
            european: HashSet::new(),
            region_climates: HashMap::new(),
            climates: Table::default(),
            quotations: BTreeMap::new(),
            war_rewards: WarRewards::default(),
            fortresses: Table::default(),
            battle_ranks: BattleRankTable::default(),
            forge_wares: Table::default(),
            fortress_guards: Table::default(),
            fortress_caves: Table::default(),
            fortress_blessings: Table::default(),
            guard_tactics: HashMap::new(),
            siege_places: Vec::new(),
            doors: Vec::new(),
            arenas: HashMap::new(),
            siege_steps: BTreeMap::new(),
            fortress_regions: HashMap::new(),
            skills: SkillData(HashMap::new()),
            skill_names: HashMap::new(),
            own_casts: HashMap::new(),
            more_skills: HashMap::new(),
            helper_places: HashMap::new(),
            basic_skills: HashMap::new(),
            passive_boosts: HashMap::new(),
            attacks: HashMap::new(),
            buffs: HashMap::new(),
            shops: ShopTable::default(),
            mall: MallTable::default(),
            teleports: TeleportTable::default(),
            collection_book: CollectionBookTable::default(),
            opt_levels: OptLevelTable::default(),
            sets: SetItems::default(),
            ground: Ground::default(),
            quests: Vec::new(),
            switches: Switches::default(),
        }
    }
}

impl RefData {
    /// Every `characterdata*.txt`, `itemdata*.txt` and plain `skilldata_*.txt`
    /// under `textdata`, `npcpos.txt`, `siegefortress.txt`,
    /// `siegefortressbattlerank.txt`, `siegefortressitemforge.txt`,
    /// `siegefortressguard.txt`, `refsiegedungeon.txt`, `refsiegeblessbuff.txt`, `levelgold.txt`,
    /// `leveldata.txt`, `refregion.txt`, `fmntidgroupmapdata.txt`,
    /// `magicoption.txt`, the seven
    /// files of the stores ([`SHOP_FILES`]), the two of the item mall
    /// ([`MALL_FILES`]), the three of the teleporters
    /// ([`TELEPORT_FILES`]), the two of the collection book
    /// ([`COLLECTION_FILES`]), the three of what items give for their plus
    /// ([`OptLevelTable`]), the two of the sets of items ([`SetItems`]), the eight of the quests
    /// ([`QUEST_FILES`]), the three
    /// of the fortresses' places ([`SIEGE_FILES`]) and, if the user exported them, those of the
    /// nests ([`NEST_FILES`]), of the worlds with copies ([`gameworld::read`]), of what
    /// happens in them ([`trigger::read`]), of what
    /// monsters drop ([`Drops`]), of what they resist ([`RefObjChar`]), of the
    /// weather ([`RefClimate`]), of what the special traders pay ([`ItemQuotation`]) and of what
    /// a war for the fortresses brings ([`WarRewards`]).
    pub fn load(textdata: &Path) -> std::io::Result<RefData> {
        let mut data = RefData::default();
        let mut shops: [String; 7] = Default::default();
        let mut mall: [String; 2] = Default::default();
        let mut teleports: [String; 3] = Default::default();
        let mut collection_book: [String; 2] = Default::default();
        let mut opt_levels: [String; 3] = Default::default();
        let mut sets: [String; 2] = Default::default();
        let mut quests: [String; 8] = Default::default();
        let mut siege: [String; 4] = Default::default();
        let mut exported = HashMap::new();
        let mut creatable = String::new();
        let mut guards = String::new();
        for entry in std::fs::read_dir(textdata)? {
            let path = entry?.path();
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let name = name.to_ascii_lowercase();
            if name.starts_with("characterdata_") && name.ends_with(".txt") {
                data.add_characters(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name.starts_with("itemdata_") && name.ends_with(".txt") {
                data.add_items(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name == "usableresobjiddata.txt" {
                creatable = decode_textdata(&std::fs::read(&path)?);
            } else if name == "npcpos.txt" {
                data.add_npcs(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name == "siegefortress.txt" {
                data.add_fortresses(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name == "siegefortressbattlerank.txt" {
                data.add_battle_ranks(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name == "siegefortressguard.txt" {
                guards = decode_textdata(&std::fs::read(&path)?);
            } else if name == "refsiegedungeon.txt" {
                data.add_fortress_caves(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name == "refsiegeblessbuff.txt" {
                data.add_fortress_blessings(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name == "siegefortressitemforge.txt" {
                data.add_forge_wares(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name == "levelgold.txt" {
                data.add_level_gold(&decode_textdata(&std::fs::read(&path)?));
            } else if name == "refregion.txt" {
                data.add_regions(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name == "fmntidgroupmapdata.txt" {
                data.add_kinds(&decode_textdata(&std::fs::read(&path)?));
            } else if name == "leveldata.txt" {
                data.add_levels(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name == "magicoption.txt" {
                data.add_magic_options(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name == "magicoptionassign.txt" {
                data.add_options_of_loot(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if name.starts_with("skilldata_") && !name.ends_with("enc.txt") {
                data.add_skills(&decode_textdata(&std::fs::read(&path)?))
                    .map_err(std::io::Error::other)?;
            } else if let Some(at) = SHOP_FILES.iter().position(|file| *file == name) {
                shops[at] = decode_textdata(&std::fs::read(&path)?);
            } else if let Some(at) = MALL_FILES.iter().position(|file| *file == name) {
                mall[at] = decode_textdata(&std::fs::read(&path)?);
            } else if let Some(at) = TELEPORT_FILES.iter().position(|file| *file == name) {
                teleports[at] = decode_textdata(&std::fs::read(&path)?);
            } else if let Some(at) = COLLECTION_FILES.iter().position(|file| *file == name) {
                collection_book[at] = decode_textdata(&std::fs::read(&path)?);
            } else if let Some(at) = OptLevelTable::FILES.iter().position(|file| *file == name) {
                opt_levels[at] = decode_textdata(&std::fs::read(&path)?);
            } else if let Some(at) = SetItems::FILES.iter().position(|file| *file == name) {
                sets[at] = decode_textdata(&std::fs::read(&path)?);
            } else if let Some(at) = QUEST_FILES.iter().position(|file| *file == name) {
                quests[at] = decode_textdata(&std::fs::read(&path)?);
            } else if let Some(at) = SIEGE_FILES.iter().position(|file| *file == name) {
                siege[at] = decode_textdata(&std::fs::read(&path)?);
            } else if name.ends_with(".tsv") || name == WorldGroupSetting::FILES[0] {
                exported.insert(name, decode_textdata(&std::fs::read(&path)?));
            }
        }
        // The European models that the creation list names but the shards lack.
        data.characters
            .fill_european_players(&parse_usable_ids(&creatable));
        data.add_shops(shops.each_ref().map(String::as_str))
            .map_err(std::io::Error::other)?;
        data.add_mall([&shops[0], &shops[1], &mall[0], &mall[1]])
            .map_err(std::io::Error::other)?;
        data.add_teleports(teleports.each_ref().map(String::as_str))
            .map_err(std::io::Error::other)?;
        data.add_collection_book(collection_book.each_ref().map(String::as_str))
            .map_err(std::io::Error::other)?;
        data.add_opt_levels(opt_levels.each_ref().map(String::as_str))
            .map_err(std::io::Error::other)?;
        data.add_sets(sets.each_ref().map(String::as_str))
            .map_err(std::io::Error::other)?;
        data.add_quests(quests::LISTS, quests.each_ref().map(String::as_str))
            .map_err(std::io::Error::other)?;
        data.add_siege_places(siege.each_ref().map(String::as_str))
            .map_err(std::io::Error::other)?;
        data.add_doors(&siege[0]).map_err(std::io::Error::other)?;
        let exported = |file: &str| exported.get(file).map_or("", String::as_str);
        data.add_worlds([
            exported(RefGameWorld::FILES[0]),
            exported(RefStartPos::FILES[0]),
            &siege[2],
            exported(RefWorldGroup::FILES[0]),
            exported(WorldGroupSetting::FILES[0]),
        ])
        .map_err(std::io::Error::other)?;
        data.add_arenas([
            exported(RefGameWorld::FILES[0]),
            &siege[2],
            exported(RefGameWorldNpc::FILES[0]),
            exported(RefTactics::FILES[0]),
        ])
        .map_err(std::io::Error::other)?;
        data.add_fortress_guards([&guards, exported(RefTactics::FILES[0])])
            .map_err(std::io::Error::other)?;
        data.add_nests(NEST_FILES.map(exported))
            .map_err(std::io::Error::other)?;
        data.add_triggers(exported).map_err(std::io::Error::other)?;
        data.add_shapes(exported).map_err(std::io::Error::other)?;
        data.add_drops(exported).map_err(std::io::Error::other)?;
        data.add_resists(exported).map_err(std::io::Error::other)?;
        data.add_climates(exported(RefClimate::FILES[0]))
            .map_err(std::io::Error::other)?;
        data.add_quotations(exported(ItemQuotation::FILES[0]))
            .map_err(std::io::Error::other)?;
        data.add_war_rewards([
            exported(RefSiegeFortressReward::FILES[0]),
            exported(RefSiegeQuest::FILES[0]),
            exported(RefSiegeQuestReward::FILES[0]),
        ])
        .map_err(std::io::Error::other)?;
        Ok(data)
    }

    /// The teleporters, from the three tables of [`TELEPORT_FILES`] in that
    /// order.
    pub fn add_teleports(&mut self, tables: [&str; 3]) -> Result<(), LoadError> {
        let [teleporters, links, buildings] = tables;
        self.teleports = TeleportTable::parse(teleporters, links, buildings)?;
        Ok(())
    }

    /// The teleporters, their links, fees and level floors.
    pub fn teleports(&self) -> &TeleportTable {
        &self.teleports
    }

    /// The collection book, from the two tables of [`COLLECTION_FILES`] in that
    /// order.
    pub fn add_collection_book(&mut self, tables: [&str; 2]) -> Result<(), LoadError> {
        let [themes, items] = tables;
        self.collection_book = CollectionBookTable::parse(themes, items)?;
        Ok(())
    }

    /// What items give for their plus, from the three tables of [`OptLevelTable::FILES`] in that
    /// order.
    pub fn add_opt_levels(&mut self, tables: [&str; 3]) -> Result<(), LoadError> {
        self.opt_levels = OptLevelTable::parse(tables)?;
        Ok(())
    }

    /// What `item` gives for its plus.
    pub(crate) fn gifts(&self, item: &Item) -> Option<&Gifts> {
        self.opt_levels.of(item.ref_id, item.plus)
    }

    /// The sets of items, from the two tables of [`SetItems::FILES`] in that order.
    pub fn add_sets(&mut self, tables: [&str; 2]) -> Result<(), LoadError> {
        self.sets = SetItems::parse(tables)?;
        Ok(())
    }

    pub(crate) fn set(&self, id: u32) -> Option<&SetItem> {
        self.sets.get(id)
    }

    /// Where the talisman `ref_id` goes in the collection book: the number of its
    /// theme, and its slot there.
    pub(crate) fn talisman(&self, ref_id: u32) -> Option<(u32, u32)> {
        let code = self.item(ref_id)?.code_name();
        self.collection_book.place_of(code)
    }

    /// The theme of the collection book with the number `number`.
    pub(crate) fn theme(&self, number: u32) -> Option<&CollectionTheme> {
        let mut themes = self.collection_book.themes.iter();
        themes.find(|theme| theme.index == number)
    }

    /// The quests of `lists`, [`quests::LISTS`] or others, from the eight tables of
    /// [`QUEST_FILES`] in that order. The rows of the monsters, the NPCs and the items
    /// come before ([`RefData::add_characters`], [`RefData::add_items`]), and so does where
    /// they stand ([`RefData::add_npcs`]), and the collection book
    /// ([`RefData::add_collection_book`]) and the blue values ([`RefData::add_magic_options`]).
    pub fn add_quests(&mut self, lists: quests::Lists, tables: [&str; 8]) -> Result<(), String> {
        let nests = &self.nests;
        let themes = &self.collection_book.themes;
        let (characters, items, options) = (&self.characters, &self.items, &self.magic_options);
        self.quests = quests::read(lists, tables, characters, items, nests, themes, options)?;
        Ok(())
    }

    /// The quests the server gives, by their numbers.
    pub fn quests(&self) -> &[Quest] {
        &self.quests
    }

    /// The stores, from the seven tables of [`SHOP_FILES`] in that order.
    pub fn add_shops(&mut self, tables: [&str; 7]) -> Result<(), LoadError> {
        let [group, mapping_group, mapping_tab, tab, goods, scrap, prices] = tables;
        self.shops =
            ShopTable::assemble(group, mapping_group, mapping_tab, tab, goods, scrap, prices)?;
        Ok(())
    }

    /// The item mall, from the first two tables of [`SHOP_FILES`] and those of
    /// [`MALL_FILES`]. What its shops sell comes with [`RefData::add_shops`].
    pub fn add_mall(&mut self, tables: [&str; 4]) -> Result<(), LoadError> {
        self.mall = MallTable::parse(tables)?;
        Ok(())
    }

    /// The packages of the item mall.
    pub fn mall(&self) -> &MallTable {
        &self.mall
    }

    /// What the shop at `place` of the item mall sells. `group` is the id of the
    /// mall's shop group.
    pub fn mall_shop(&self, group: u16, place: u8) -> Option<&ShopLayout> {
        self.shops.store(self.mall.shop(group, place)?)
    }

    /// Whether NPC `npc` has a store.
    pub fn has_store(&self, npc: u32) -> bool {
        let row = self.row(npc);
        row.is_some_and(|row| self.shops.get(row.code_name()).is_some())
    }

    /// Tab `tab` of NPC `npc`'s store, counted across its pages, as the buy
    /// request counts.
    pub fn shop_tab(&self, npc: u32, tab: u8) -> Option<&ShopTab> {
        self.shops.get(self.row(npc)?.code_name())?.tab(tab)
    }

    /// What slot `slot` of `tab` sells for gold. Goods sold at a plus or for no
    /// gold, or whose item the user's itemdata lacks, are not sold here.
    pub fn shop_good(&self, tab: &ShopTab, slot: u8) -> Option<Good> {
        let good = tab.goods.iter().find(|good| good.slot == slot)?;
        if good.currency != ShopCurrency::Gold || good.opt_level != 0 {
            return None;
        }
        let item = self.item_named(&good.item_codename)?;
        Some(Good {
            item,
            price: good.price,
            besides: good.besides.clone(),
            per_piece: good.per_piece(self.items.item_class(item)),
        })
    }

    /// How many of item `ref_id` one stack holds (MaxStack), 0 for an item
    /// the user's itemdata lacks.
    pub fn max_stack(&self, ref_id: u32) -> u32 {
        let row = self.item(ref_id);
        row.and_then(|row| row.max_stack()).unwrap_or(0)
    }

    /// Whether players may trade item `ref_id` with each other; not one the
    /// user's itemdata lacks.
    pub fn can_trade(&self, ref_id: u32) -> bool {
        self.item(ref_id).is_some_and(ItemDataRow::can_trade)
    }

    /// Whether item `ref_id` is of the goods that go from town to town, which only a
    /// transport carries.
    pub fn is_trade_good(&self, ref_id: u32) -> bool {
        let class = self.items.item_class(ref_id);
        matches!(class, ItemClass::Expendable { tid3: 8, .. })
    }

    /// Whether item `ref_id` is of the special goods (3-3-8-2), the trade goods of the sale.
    pub fn is_special_good(&self, ref_id: u32) -> bool {
        let class = self.items.item_class(ref_id);
        matches!(class, ItemClass::Expendable { tid3: 8, tid4: 2 })
    }

    pub(crate) fn item(&self, ref_id: u32) -> Option<&ItemDataRow> {
        self.items.0.get(&i32::try_from(ref_id).ok()?)
    }

    /// The rows of one characterdata table.
    pub fn add_characters(&mut self, table: &str) -> Result<(), LoadError> {
        let rows = CharacterData::parse_shard(table)?.0;
        let read = |wanted: fn(&CharacterDataRow) -> bool| {
            let rows = rows.iter().filter(move |(_, row)| wanted(row));
            rows.filter_map(|(id, row)| Some((u32::try_from(*id).ok()?, figure(row)?)))
        };
        self.monsters.extend(read(CharacterDataRow::is_monster));
        self.mounts
            .extend(read(|row| row.cos_kind().is_some_and(CosKind::is_rideable)));
        self.companions.extend(read(|row| {
            let of_its_own = [CosKind::GrowthPet, CosKind::GrabPet, CosKind::Transport];
            let kind = row.cos_kind();
            kind.is_some_and(|kind| of_its_own.contains(&kind) || kind.is_of_a_quest())
        }));
        self.characters.0.extend(rows);
        Ok(())
    }

    /// Row `ref_id` of characterdata.
    pub(crate) fn row(&self, ref_id: u32) -> Option<&CharacterDataRow> {
        self.characters.0.get(&i32::try_from(ref_id).ok()?)
    }

    /// The code name of characterdata row `ref_id`.
    pub fn code_name(&self, ref_id: u32) -> Option<&str> {
        Some(self.row(ref_id)?.code_name().as_str())
    }

    /// Whether the monster `ref_id` belongs to a quest, by its name. Of the
    /// user's monsters with a nest these are the ones of TypeID4 4.
    pub fn is_quest_monster(&self, ref_id: u32) -> bool {
        let name = self.code_name(ref_id);
        name.is_some_and(|name| name.contains("_QT_"))
    }

    /// The country of characterdata row `ref_id`: 0 China or [`EUROPE`].
    pub fn country(&self, ref_id: u32) -> Option<u8> {
        self.row(ref_id)?.country()?.try_into().ok()
    }

    /// The masteries of a character of the model `ref_id`: those of its country,
    /// China's for a model without one.
    pub fn masteries_of(&self, ref_id: u32) -> &'static [u32] {
        MASTERIES[usize::from(self.country(ref_id).unwrap_or(0).min(EUROPE))]
    }

    /// The rows of one itemdata table.
    pub fn add_items(&mut self, table: &str) -> Result<(), LoadError> {
        self.items.0.extend(ItemData::parse_shard(table)?.0);
        Ok(())
    }

    /// Rows of `magicoption.txt`.
    pub fn add_magic_options(&mut self, table: &str) -> Result<(), LoadError> {
        self.magic_options
            .0
            .extend(MagicOptionData::parse(table)?.0);
        Ok(())
    }

    /// The blue values there are, by the ids of their rows.
    pub fn magic_options(&self) -> &MagicOptionData {
        &self.magic_options
    }

    /// The rows of `magicoptionassign.txt`.
    pub fn add_options_of_loot(&mut self, table: &str) -> Result<(), LoadError> {
        self.options_of_loot = MagicOptionAssign::parse(table)?;
        Ok(())
    }

    /// The names of the blue values that equipment like `item` can fall with.
    pub fn options_of_loot(&self, item: &ItemDataRow) -> Option<&[String]> {
        match item.type_ids()? {
            (3, 1, tid3, tid4) => self.options_of_loot.allowed(tid3, tid4),
            _ => None,
        }
    }

    /// The rows of `levelgold.txt`: a level, then the least and the most gold
    /// a monster of that level drops. The client does not read the file, so
    /// its columns are named here (decision 0017).
    pub fn add_level_gold(&mut self, table: &str) {
        for line in table.lines() {
            let mut cells = line.split('\t').map(|cell| cell.trim().parse::<u32>().ok());
            let (Some(Some(level)), Some(Some(least)), Some(Some(most))) =
                (cells.next(), cells.next(), cells.next())
            else {
                continue;
            };
            if let Ok(level) = u8::try_from(level) {
                self.level_gold.insert(level, least..=most);
            }
        }
    }

    /// The rows of `refregion.txt`.
    pub(crate) fn add_regions(&mut self, table: &str) -> Result<(), LoadError> {
        for region in Table::<Region>::parse(table)?.rows() {
            let id = region.id;
            self.regions.push(id);
            if EUROPEAN_LANDS.contains(&region.land.as_str()) {
                self.european.insert(id);
            }
            if region.battlefield {
                self.battlefields.insert(id);
            }
            self.lands.insert(id, region.land.clone());
            self.region_climates.insert(id, region.climate);
        }
        Ok(())
    }

    /// The rows of `fmntidgroupmapdata.txt`: 1, a kind of goods from the tree of
    /// kinds (`fmncategorytreedata.txt`), and the four type ids of the items that
    /// are of it. The client does not read the file, so its columns are named here
    /// (decision 0017).
    pub(crate) fn add_kinds(&mut self, table: &str) {
        for row in table.lines() {
            let cells = row.split('\t').map(|cell| cell.trim().parse().ok());
            let cells: Option<Vec<u32>> = cells.collect();
            if let Some([1, kind, tid1, tid2, tid3, tid4]) = cells.as_deref() {
                self.kinds.insert((*tid1, *tid2, *tid3, *tid4), *kind);
            }
        }
    }

    /// The kind of goods that item `ref_id` is of.
    pub(crate) fn kind(&self, ref_id: u32) -> Option<u32> {
        let type_ids = self.item(ref_id)?.type_ids()?;
        self.kinds.get(&type_ids).copied()
    }

    /// Whether characters that are enemies may fight in `region`. Both have to be in
    /// such a one [F OpenVSRO, e404152d5].
    pub fn is_battlefield(&self, region: u16) -> bool {
        self.battlefields.contains(&region)
    }

    /// Whether `layer` is a copy of an arena of the Battle Arena.
    pub(crate) fn is_arena(&self, layer: Layer) -> bool {
        let mut arenas = self.arenas.values();
        arenas.any(|arena| layer.world() == Some(arena.world))
    }

    /// The climates, from the exported table.
    pub(crate) fn add_climates(&mut self, table: &str) -> Result<(), LoadError> {
        self.climates = Table::parse(table)?;
        Ok(())
    }

    /// What the special traders pay, from the exported table: only the rows in use
    /// [F OpenVSRO, e404152d5].
    pub(crate) fn add_quotations(&mut self, table: &str) -> Result<(), LoadError> {
        let rows = Table::<ItemQuotation>::parse(table)?;
        let in_use = rows.rows().iter().filter(|row| row.service != 0);
        self.quotations = in_use.map(|row| ((row.npc, row.item), *row)).collect();
        Ok(())
    }

    /// By the trader and the good.
    pub(crate) fn quotations(&self) -> &BTreeMap<(u32, u32), ItemQuotation> {
        &self.quotations
    }

    /// What `trader` pays for each good it has a rate for.
    pub(crate) fn quotations_of(&self, trader: u32) -> impl Iterator<Item = &ItemQuotation> {
        let its = self.quotations.range((trader, 0)..=(trader, u32::MAX));
        its.map(|(_, quotation)| quotation)
    }

    /// What the war for the fortresses brings, from the exported tables: what a fortress does,
    /// the deeds, and what they do.
    pub(crate) fn add_war_rewards(&mut self, tables: [&str; 3]) -> Result<(), LoadError> {
        let [holding, deeds, of_deeds] = tables;
        self.war_rewards = WarRewards {
            holding: Table::parse(holding)?,
            deeds: Table::parse(deeds)?,
            of_deeds: Table::parse(of_deeds)?,
        };
        Ok(())
    }

    pub(crate) fn war_rewards(&self) -> &WarRewards {
        &self.war_rewards
    }

    pub(crate) fn climates(&self) -> &[RefClimate] {
        self.climates.rows()
    }

    /// The id of the climate that `region` has.
    pub(crate) fn climate_of(&self, region: u16) -> Option<u32> {
        self.region_climates.get(&region).copied()
    }

    /// The gold a monster of `level` drops, at least and at most. The vSRO
    /// server's 154 piles of the Mangnyang (level 1), the Yeoha (10) and the
    /// Chakji (20) all held an amount in the range of their level (29 to 53, 60
    /// to 124 and 95 to 197) [V capture, peer vSRO].
    pub fn gold_at(&self, level: u8) -> Option<RangeInclusive<u32>> {
        self.level_gold.get(&level).cloned()
    }

    /// What `level` is worth to the jobs, which goes by the least gold its monsters drop
    /// [F OpenVSRO, e404152d5]: 0 without the user's data.
    pub fn worth_of(&self, level: u8) -> u32 {
        self.gold_at(level).map_or(0, |gold| gold.start() * 10 / 8)
    }

    /// The gold pile that holds `amount`: of the gold items, the one with the
    /// largest Param1 not above the amount. Param1 is 1, 1000 and 10000 for
    /// ITEM_ETC_GOLD_01 to _03 (itemdata_5000.txt:1-3), and the vSRO server
    /// dropped _01 for 29 to 197 gold and _02 for 2850 to 5910 (168 and 276
    /// piles) [V capture, peer vSRO].
    pub fn gold_pile(&self, amount: u32) -> Option<u32> {
        let piles = self.items.0.iter().filter(|(_, row)| row.is_gold());
        let fitting = piles.filter_map(|(id, row)| {
            let least = row.param(1).filter(|least| *least <= i64::from(amount))?;
            Some((least, u32::try_from(*id).ok()?))
        });
        let (_, ref_id) = fitting.max_by_key(|(least, _)| *least)?;
        Some(ref_id)
    }

    /// How long item `ref_id` lies on the ground (DecayTime, ms), 0 for one the
    /// user's itemdata lacks.
    pub fn decay_ms(&self, ref_id: u32) -> u32 {
        let row = self.item(ref_id);
        row.and_then(|row| row.decay_time_ms()).unwrap_or(0)
    }

    /// The skilldata row of skill `id`.
    pub fn skill(&self, id: u32) -> Option<&SkillDataRow> {
        self.skills.get(&i32::try_from(id).ok()?)
    }

    /// The skills of the group `group`, by their levels. Of the steps of a chain, which share
    /// both, that is the first one, whose id is the lowest [F OpenVSRO, e404152d5].
    pub fn skill_levels(&self, group: i32) -> BTreeMap<u8, &SkillDataRow> {
        let mut levels = BTreeMap::new();
        for row in self.skills.values().filter(|row| row.group_id() == group) {
            let level = levels.entry(row.basic_level()).or_insert(row);
            if row.id() < level.id() {
                *level = row;
            }
        }
        levels
    }

    /// The skill with the code name `name`: a scroll names the one it casts.
    pub fn skill_named(&self, name: &str) -> Option<u32> {
        self.skill_names.get(name).copied()
    }

    /// The skill that the scroll or the snare `item` casts: it is named beside its `Param1`.
    pub(crate) fn skill_of_item(&self, item: u32) -> Option<u32> {
        self.skill_named(self.item(item)?.param_desc(1)?)
    }

    /// The snare that the `skill` lays, if it does. The user's data have seven, all for quests.
    pub(crate) fn snare(&self, skill: u32) -> Option<Snare> {
        let row = self.skill(skill)?;
        let (_, monsters) = row.param("qest")?.split_first()?;
        let monsters = monsters
            .iter()
            .filter_map(|model| u32::try_from(*model).ok());
        Some(Snare {
            monsters: monsters.filter(|model| *model != 0).collect(),
            radius: area(row, 3)?.radius,
            leash: row.param_arg("lnks", 1)? as f32,
            lasts_ms: row.duration_ms()?,
        })
    }

    pub fn add_levels(&mut self, table: &str) -> Result<(), LoadError> {
        self.levels = LevelData::parse(table)?;
        Ok(())
    }

    /// The EXP each level needs and what raising a mastery costs.
    pub fn levels(&self) -> &LevelData {
        &self.levels
    }

    /// The ref id of the item whose code name is `code`.
    pub fn item_named(&self, code: &str) -> Option<u32> {
        let mut rows = self.items.0.iter();
        let (id, _) = rows.find(|(_, row)| row.code_name() == code)?;
        u32::try_from(*id).ok()
    }

    /// The item table, for the item records' classes (0x3013).
    pub fn items(&self) -> &ItemData {
        &self.items
    }

    /// The rows of one skilldata table.
    pub fn add_skills(&mut self, table: &str) -> Result<(), LoadError> {
        let rows = SkillData::parse_shard(table)?.0;
        let name = |(id, row): (&i32, &SkillDataRow)| {
            Some((row.code_name().to_owned(), u32::try_from(*id).ok()?))
        };
        self.skill_names.extend(rows.iter().filter_map(name));
        let passive = rows.values().filter(|row| row.activity() == 0);
        self.passive_boosts
            .extend(passive.filter_map(passive_boosts));
        for row in rows.values().filter(|row| row.activity() != 0) {
            let id = row.id();
            self.attacks
                .extend(attack(row, 0.0).map(|skill| (id, skill)));
            self.buffs
                .extend(Self::read_buff(row).map(|buff| (id, buff)));
        }
        self.skills.0.extend(rows);
        self.basic_skills = self.skills.basic_attacks();
        Ok(())
    }

    /// The basic attack of a character with `boosts` holding `weapon` (an
    /// itemdata ref), or bare-handed ([`RefData::basic_skill`]).
    pub fn basic_attack(&self, weapon: Option<u32>, boosts: &Boosts) -> Option<AttackSkill> {
        let (_, row) = self.basic_skill(self.weapon_kind(weapon)?)?;
        let reach = self.reach(weapon, boosts);
        let skill = *self.attacks.get(&row.id())?;
        Some(AttackSkill { reach, ..skill })
    }

    /// The blow of a character that goes about as the monster `ref_id`: the first skill of that
    /// one's row, if it strikes with it. Its hits deal by the level of the character, and none
    /// is critical [F OpenVSRO, e404152d5].
    pub(crate) fn blow_of(&self, ref_id: u32) -> Option<AttackSkill> {
        let first = self.row(ref_id)?.default_skills().next()?;
        let blow = self.attack_skill(first, None, &Boosts::default())?;
        (!blow.harmless).then_some(AttackSkill {
            by_level: true,
            critical: false,
            imbued: 0,
            ..blow
        })
    }

    /// The attack skill `id` (a cast skill) of a character with
    /// `boosts` holding `weapon`. It reaches as far as its Action_Range says,
    /// and where that is 0, as the sword's skills have it, as far as the weapon
    /// does [V original server]. The original adds the attack's own 'ru', and
    /// through 'CBRA' a passive's bonus, to either [V original server]; only
    /// bow skills name them in the user's skilldata [S], so neither is added
    /// yet. A trap lies in wait instead of hitting ([`Self::trap`]). What else a row
    /// without `'att'` does, combat has to know.
    pub fn attack_skill(
        &self,
        id: u32,
        weapon: Option<u32>,
        boosts: &Boosts,
    ) -> Option<AttackSkill> {
        let hits = |row: &&SkillDataRow| row.activity() == 2 && row.param("trap").is_none();
        let row = self.skill(id).filter(hits)?;
        let reach = row.action_range().unwrap_or(self.reach(weapon, boosts));
        let skill = *self.attacks.get(&id)?;
        Some(AttackSkill { reach, ..skill })
    }

    /// What the aura `id` strikes the enemies around who has it with, or what lies on the
    /// ground those who come near, if it does, and every how many ms while it runs
    /// ([`Buff::pulse_ms`]).
    pub fn pulse(&self, id: u32) -> Option<(u32, AttackSkill)> {
        let (every_ms, area) = pulse(self.skill(id)?)?;
        let skill = self.attack_skill(id, None, &Boosts::default())?;
        let skill = AttackSkill {
            harmless: skill.sure + skill.of_most_hp == 0,
            area: Some(area),
            ..skill
        };
        Some((every_ms, skill))
    }

    /// How near an enemy has to come to spring the trap `id`, and what that strikes with then
    /// ([`Buff::traps`]).
    pub fn trap(&self, id: u32) -> Option<(f32, AttackSkill)> {
        let row = self.skill(id)?;
        let radius = trap(row)?;
        Some((radius, attack(row, 0.0)?))
    }

    /// What a monster of model `ref_id` and of `class`, the low four bits of its
    /// rarity, casts in a fight: its own skills that are attacks, that are for itself
    /// ([`AttackSkill::is_for_itself`]) or that help it, in the order of its row, but for
    /// those it casts when it appears or dies and those for other classes. `'mscc'` has a
    /// bit for each class that may use the skill [F OpenVSRO, e404152d5].
    pub fn monster_attacks(&self, ref_id: u32, class: u8) -> Vec<AttackSkill> {
        let own = self.row(ref_id).into_iter();
        let own = own.flat_map(|row| row.default_skills());
        let more = self.more_skills.get(&ref_id).into_iter().flatten().copied();
        let own = own.chain(more);
        let chosen = |id: &u32| {
            let row = self.skill(*id);
            row.is_some_and(|row| {
                let classes = row.param_after("mscc");
                !matches!(row.ai_type(), b'S' | b'D')
                    && classes.is_none_or(|classes| (classes >> class) & 1 == 1)
            })
        };
        let own = own.filter(chosen);
        let own = own.filter_map(|id| self.attack_skill(id, None, &Boosts::default()));
        let helps = |id| {
            let buff = self.buff(id);
            buff.is_some_and(|buff| buff.squad || !buff.targeted)
        };
        let own = own.map(|skill| AttackSkill {
            helps: skill.harmless && helps(skill.cast.skill),
            ..skill
        });
        own.filter(|skill| !skill.harmless || skill.is_for_itself() || skill.helps)
            .collect()
    }

    /// The skills of which a monster of model `ref_id` casts one as it dies, with their weights.
    pub(crate) fn last_skills(&self, ref_id: u32) -> Vec<(u32, u32)> {
        let own = self.row(ref_id).into_iter();
        let own = own.flat_map(|row| row.default_skills());
        let last = own.filter_map(|id| {
            let row = self.skill(id).filter(|row| row.ai_type() == b'D')?;
            Some((id, row.ai_attack_chance()))
        });
        last.collect()
    }

    /// The skills that the monsters of `tactics` do not draw, but cast when it is time.
    pub(crate) fn own_casts(&self, tactics: u32) -> &[OwnCast] {
        self.own_casts.get(&tactics).map_or(&[], Vec::as_slice)
    }

    /// What the skill `id` does to a character's good: a cast skill that asks for
    /// no target, or for one on its caster's side. It is an imbue (Activity 1 with
    /// `'att'`; the user's skilldata has 553 rows), or one whose parameters are all
    /// read here, so that nobody pays for a skill that does less than its row says.
    /// Column 68 is 3 for a buff [V original server]: one of what [`Boosts`] reads
    /// or links, [`Music`] (61 auras), a [`Wall`] (44), a [`Falcon`] (17), or one
    /// that heals over its time (41: 31 and 10, and 12 auras). It is 0 for what works once, a
    /// heal (181: 84 and 49), a cure (59: 44 and 15) or a [`Calm`] (26)
    /// [F OpenVSRO, e404152d5]. Of those of monsters, 38 are for a [`Buff::squad`], and 12 for
    /// who killed it, an enemy ([`Self::last_skills`]).
    pub fn buff(&self, id: u32) -> Option<Buff> {
        self.buffs.get(&id).copied()
    }

    /// The [`RefData::buff`] that `row` says.
    fn read_buff(row: &SkillDataRow) -> Option<Buff> {
        let at_once = row.activity() == 1;
        let imbue = at_once && row.param("att").is_some();
        let heals = row.param("heal").is_some();
        let pulse = pulse(row);
        let traps = trap(row).is_some();
        let masks = row.masks();
        let beast = row.param_after("msch") == Some(4);
        let captures = capture(row);
        let read = |key| match key {
            "dura" | "cbuf" | "nbuf" | "reqi" | "getv" | "efr" | "efta" | "eshp" => true,
            "mscc" => true,
            // The client shows those among the curses, which are for a target.
            "bbuf" => !row.target_required(),
            "heal" | "mwhh" | "mwmh" | "puls" | "resu" => true,
            "curt" | "curl" | "rcur" => true,
            "dtnt" | "mwdt" => true,
            "lnks" | "lks2" | "lkdd" | "lkdr" | "lkag" | "lkdh" | "abnb" => true,
            "st" => row.param("abnb").is_some(),
            "onff" | "scls" | "reqc" | "skc" | "ovl2" | "pw" | "spda" | "summ" => true,
            "dtt" | "dttp" => true,
            "msch" => masks.is_some() || beast,
            // What the illusions add to the threat of who has them is 0 percent in every row.
            "tant" => masks.is_some(),
            "rmut" => row.param("resu").is_some(),
            "chcr" | "cmcr" => true,
            "mcap" => captures.is_some(),
            // Only of an attack does the original ask what it says.
            "tnt2" => row.column_68() == 3,
            "pdmg" | "ps" => pulse.is_some(),
            "trap" | "att" | "bu" => traps,
            _ => Boosts::reads(key),
        };
        let aura = row.param("efta").is_some();
        // A trap has a second area, that of its strike.
        let lies = !aura && area(row, 3).is_some();
        let kind = if lies { 3 } else { 1 + i64::from(aura) };
        let area = area(row, kind).map(|area| match aura {
            true => Area {
                most: usize::MAX,
                ..area
            },
            false => area,
        });
        let whole = |n: i64| u32::try_from(n).ok();
        let reveals = row.veil("dttp");
        let of_weapon = |key| whole(row.param_after(key).unwrap_or(0));
        let calms = match row.param("dtnt") {
            Some(&[fixed, 0, ..]) => Some(Calm {
                fixed: whole(fixed)?,
                of_weapon: of_weapon("mwdt")?,
            }),
            Some(_) => return None,
            None => None,
        };
        let near = |a: Area| match a.shape {
            Shape::CircleAroundCaster | Shape::Circle if calms.is_some() => a.whom == 16,
            Shape::CircleAroundCaster if lies => matches!(a.whom, 7 | OF_GUILD),
            Shape::CircleAroundCaster if reveals.is_some() => matches!(a.whom, 10 | 26),
            Shape::CircleAroundCaster => matches!(a.whom, 4 | 5),
            Shape::Chain => matches!(a.whom, 4 | 5 | 7),
            _ => false,
        };
        let all_read = row.params().all(|(key, _)| read(key));
        let squad = matches!(row.param("efr"), Some(&[1, 7, _, _, _, 1]));
        // The area of what sees is how far its client shows the hidden.
        let sees = row.veil("dtt");
        let none = row.param("efr").is_none() || sees.is_some();
        let near = none || squad || traps || pulse.is_some() || area.is_some_and(near);
        if !imbue && !(all_read && near) {
            return None;
        }
        let upkeep = match row.param("onff") {
            Some(&[every_ms, mp, ..]) => Some(Upkeep {
                every_ms: whole(every_ms)?,
                mp: whole(mp)?,
            }),
            _ => None,
        };
        let cures = match (row.param("curt"), row.param("curl")) {
            (Some(&[63, points, ..]), Some(&[ends, percent, level, ..])) => Some(Cure {
                points: [whole(points)?; 6],
                ends: whole(ends)?,
                percent: whole(percent)?,
                level: whole(level)?,
                most: usize::try_from(row.param_after("rcur")?).ok()?,
            }),
            (None, None) => None,
            _ => return None,
        };
        // A falcon is gone long before the 21 days of its row are over.
        let falcon_ms = row.param_after("summ").and_then(whole);
        let stays = row.param("nbuf").is_some();
        let dura_ms = match row.column_68() {
            3 if upkeep.is_some() => None,
            3 if stays => row.duration_ms(),
            3 => Some(falcon_ms.or(row.duration_ms())?),
            0 if heals || cures.is_some() || calms.is_some() || captures.is_some() => None,
            _ => return None,
        };
        let music = match (row.param_after("scls"), row.param_after("reqc")) {
            (None, None) => None,
            (Some(1), None) => Some(Music::Song),
            (None, Some(0x20)) => Some(Music::Dance),
            _ => return None,
        };
        // Nothing the original server does ends one by the bit 8 of its acts.
        let (breaks, ends_by_acts) = match row.param("skc") {
            Some(&[12 | 15, acts @ (0 | 2 | 10), kept, ..]) => {
                (100u32.checked_sub(whole(kept)?)?, acts != 0)
            }
            Some(&[0, acts, ..]) if masks.is_some() => (0, acts & 2 != 0),
            Some(_) => return None,
            None => (0, false),
        };
        let revives = match (row.param("resu"), row.param("heal")) {
            (Some(&[level, exp, ..]), Some(&[hp, of_hp, mp, of_mp])) => Some(Revival {
                most_level: u8::try_from(level).ok()?,
                exp: whole(exp)?,
                fixed: [whole(hp)?, whole(mp)?],
                of_max: [whole(of_hp)?, whole(of_mp)?],
                then: row.param_after("rmut").and_then(whole),
            }),
            _ => None,
        };
        let leaves = match row.param_after("chcr").zip(row.param_after("cmcr")) {
            Some((hp, mp)) => Some([whole(hp)?, whole(mp)?]),
            None => None,
        };
        let heal = match row.param("heal").filter(|_| revives.is_none()) {
            Some(&[hp, of_hp, mp, of_mp]) => Some(Heal {
                fixed: [whole(hp)?, whole(mp)?],
                of_max: [whole(of_hp)?, whole(of_mp)?],
                of_weapon: [of_weapon("mwhh")?, of_weapon("mwmh")?],
                every_ms: row.param_after("puls").and_then(whole),
                minded: (aura || dura_ms.is_none()) && row.ai_type() == b'H',
            }),
            Some(_) => return None,
            None => None,
        };
        // One that keeps to itself: no other has to give way to it, nor it to them.
        let alone = row.carries("lks2");
        let link = link(row);
        let takes = match row.param("lkdr") {
            Some(&[kind, percent, 0, ..]) => {
                let percent = whole(percent)?;
                [4, 8].map(|of| if kind & of != 0 { percent } else { 0 })
            }
            Some(_) => return None,
            None => [0; 2],
        };
        let feeds = match row.param("lkdh") {
            Some(&[hp, mp, most, ..]) => Some(Feed {
                percent: [whole(hp)?, whole(mp)?],
                most: whole(most)?,
            }),
            _ => None,
        };
        let wall = match row.param("pw") {
            Some(&[kinds, holds, defense, absorption, ..]) => Some(Wall {
                physical: kinds & 4 != 0,
                magical: kinds & 8 != 0,
                holds: whole(holds)?,
                defense: defense as f32,
                absorption: absorption as f32,
            }),
            _ => None,
        };
        let falcon = match row.param("summ") {
            Some(&[_, _, every_ms, power, 0]) => Some(Falcon {
                every_ms: whole(every_ms)?,
                power: whole(power)?,
            }),
            Some(_) => return None,
            None => None,
        };
        let of_shield = match row.param("spda") {
            Some(&[defense, attack, ..]) => Some([whole(defense)?, whole(attack)?]),
            _ => None,
        };
        let whose = row.targets_dead() == revives.is_some();
        let others = (row.targets_ally() || row.ai_type() == b'D') && whose;
        let others = others || captures.is_some() && row.targets_dead();
        if !row.is_castable() || row.target_required() && !others {
            return None;
        }
        let [a, b, c, _] = row.action_overlap().to_le_bytes();
        let own = if music.is_some() { [0; 3] } else { [a, b, c] };
        let second = row.param_after("ovl2").unwrap_or(0);
        let places = [own[0], own[1], own[2], u8::try_from(second).ok()?];
        let most = |key, at| row.param_arg(key, at).and_then(whole).filter(|n| *n > 0);
        Some(Buff {
            cast: cast(row.id(), row),
            at_once,
            targeted: row.target_required(),
            on_caster: row.targets_self(),
            party_only: row.targets_party_only(),
            reach: row.action_range().unwrap_or(0.0),
            area: area.filter(|_| !imbue),
            squad,
            aura,
            lies,
            most_defense: most("defp", 2),
            most_stat: most("stri", 1).or_else(|| most("inti", 1)),
            of_shield,
            dura_ms,
            stays,
            upkeep,
            music,
            breaks,
            ends_by_acts,
            // A trap hides itself: whose client shows it knows that.
            hides: row.veil("hide").filter(|_| !traps),
            sees,
            reveals,
            masks,
            beast,
            leaves,
            captures,
            longer_ms: (row.carries("STDU") || row.carries("RPBU")).then_some(0),
            link,
            divides: row.param_after("lkdd").and_then(whole),
            takes,
            draws: row.param_after("lkag").and_then(whole),
            feeds,
            stuns_within: row.param_after("abnb").map(|range| range as f32),
            heal,
            revives,
            cures,
            calms,
            kept: row.param("cbuf").is_some(),
            group_id: if alone { 0 } else { row.group_id() },
            level: row.basic_level(),
            places,
            wall,
            falcon,
            pulse_ms: pulse.map(|(every_ms, _)| every_ms),
            traps,
            curse: None,
            boosts: Boosts::of(row),
        })
    }

    /// The buff `id` as who has `learned` it casts it: their passive skills add percents to
    /// what it heals and points to what it adds, make it reach further, and let fewer hits end
    /// it. Each adds what the row names it for, where the original server takes the STR and the
    /// INT of a blessing and how a dance ends from others' names [F OpenVSRO, e404152d5].
    pub fn learned_buff(&self, learned: &[u32], id: u32) -> Option<Buff> {
        let row = self.skill(id).filter(|_| learned.contains(&id))?;
        let mut buff = self.buff(id)?;
        let named = |name: &&str| row.carries(name);
        let adds = |name: &str| self.passive(learned, Some(name).filter(named));
        if let Some(heal) = &mut buff.heal {
            let percent = adds("HLRU") as u32;
            heal.fixed = heal.fixed.map(|n| n + n * percent / 100);
        }
        if let Some(area) = &mut buff.area {
            area.radius += adds("MUER") + adds("DSER");
        }
        if let Some(longer) = &mut buff.longer_ms {
            *longer = (adds("STDU") + adds("RPBU")) as u32;
            buff.dura_ms = buff.dura_ms.map(|ms| ms + *longer);
        }
        buff.boosts.speed_up(adds("STSP"));
        let seldom = adds("MUCR") + adds("DSCR");
        buff.breaks = buff.breaks.saturating_sub(seldom as u32);
        for (value, name) in [
            (Value::Strength, "HLFS"),
            (Value::Intellect, "HLMI"),
            (Value::PhyDefense, "HLBP"),
            (Value::MagDefense, "HLSM"),
        ] {
            buff.boosts.more(value, adds(name));
        }
        Some(buff)
    }

    /// The TypeID3 and TypeID4 of a piece of equipment.
    pub fn gear(&self, ref_id: u32) -> Option<(u8, u8)> {
        match self.item(ref_id)?.type_ids()? {
            (3, 1, kind, of) => Some((u8::try_from(kind).ok()?, u8::try_from(of).ok()?)),
            _ => None,
        }
    }

    /// The TypeID4 of arrows (1) and bolts (2).
    pub fn ammo(&self, ref_id: u32) -> Option<u8> {
        match self.item(ref_id)?.type_ids()? {
            (3, 3, 4, kind) => u8::try_from(kind).ok(),
            _ => None,
        }
    }

    /// The type (TypeID4) of `weapon`, 1 for bare hands; `None` for an item
    /// that is no weapon.
    pub fn weapon_kind(&self, weapon: Option<u32>) -> Option<u8> {
        match self.weapon(weapon).map(|w| w.type_ids()) {
            None => Some(1),
            Some(Some((3, 1, 6, kind))) => u8::try_from(kind).ok(),
            Some(_) => None,
        }
    }

    fn weapon(&self, weapon: Option<u32>) -> Option<&ItemDataRow> {
        weapon.and_then(|id| self.items.0.get(&i32::try_from(id).ok()?))
    }

    /// How far `weapon` reaches past the bodies, with what `boosts` adds; 0 for
    /// bare hands, where the original's value is open [U].
    pub(crate) fn reach(&self, weapon: Option<u32>, boosts: &Boosts) -> f32 {
        let reach = self.weapon(weapon).and_then(|w| w.attack_reach());
        boosts.on(Value::Reach, reach.unwrap_or(0.0))
    }

    /// The basic attack of weapons of type `kind`, from the index
    /// [`SkillData::basic_attacks`] builds when the table loads: one lookup
    /// per swing instead of a search through all skills (M9).
    fn basic_skill(&self, kind: u8) -> Option<(i32, &SkillDataRow)> {
        let id = *self.basic_skills.get(&kind)?;
        Some((id, self.skills.get(&id)?))
    }

    /// The two masteries whose higher level grows the physical attack of a
    /// weapon of type `kind`: ReqCommon_Mastery1 and 2 of its basic attack,
    /// if that skill carries 'MAAT', and none if it does not [V original
    /// server]. In the user's data the Chinese weapons and the European staff
    /// and rods carry it (257, 258, 259; 514, 516, 518), and no basic attack
    /// names a second mastery.
    pub fn weapon_masteries(&self, kind: u8) -> Option<(u32, u32)> {
        let (_, row) = self.basic_skill(kind)?;
        row.carries("MAAT").then(|| row.masteries())
    }

    /// The tables a spawn record's layout depends on, for the spawn writer.
    pub fn spawn_tables(&self) -> SpawnTables<'_> {
        SpawnTables {
            characters: Some(&self.characters),
            items: Some(&self.items),
            gates: Some(&self.teleports.buildings),
            skills: Some(&self.skills),
        }
    }

    /// The rows of `npcpos.txt`: where the data puts its NPCs and monsters.
    pub fn add_npcs(&mut self, table: &str) -> Result<(), LoadError> {
        let rows = Table::<NpcPos>::parse(table)?.into_rows();
        self.nests.extend(rows.iter().filter_map(Nest::plain));
        Ok(())
    }

    /// The worlds of which there are copies, from the tables of [`gameworld::read`].
    pub fn add_worlds(&mut self, tables: [&str; 5]) -> Result<(), LoadError> {
        self.worlds = gameworld::read(tables)?;
        Ok(())
    }

    /// The arenas, from the tables of [`arena::read`]. The teleporters come before
    /// ([`RefData::add_teleports`]), and the monsters ([`RefData::add_characters`]).
    pub(crate) fn add_arenas(&mut self, tables: [&str; 4]) -> Result<(), LoadError> {
        let gates = self.teleports.info.iter();
        let gates = gates.map(|(id, gate)| (gate.codename.as_str(), *id));
        let gates: HashMap<&str, u32> = gates.collect();
        let monsters = self.monsters.keys();
        let monsters = monsters.filter_map(|id| Some((self.code_name(*id)?, *id)));
        let monsters: HashMap<&str, u32> = monsters.collect();
        let gate = |name: &str| gates.get(name).copied();
        let monster = |name: &str| monsters.get(name).copied();
        self.arenas = arena::read(tables, gate, monster)?;
        Ok(())
    }

    /// The world that `layer` is a copy of.
    pub(crate) fn world_of(&self, layer: Layer) -> Option<&GameWorld> {
        self.worlds.get(&layer.world()?)
    }

    /// Where the data puts NPCs and monsters in `layer`.
    pub(crate) fn nests_in(&self, layer: Layer) -> &[Nest] {
        if layer == Layer::SHARED {
            return &self.nests;
        }
        self.world_of(layer).map_or(&[], |world| &world.nests)
    }

    /// What the tables of [`NEST_FILES`], in that order, say of those rows, and the
    /// nests of the worlds with copies ([`RefData::add_worlds`]). The
    /// rows of the monsters come before ([`RefData::add_characters`]), and the
    /// quests ([`RefData::add_quests`]): without champions in the world none is
    /// given that asks for them.
    pub fn add_nests(&mut self, tables: [&str; 4]) -> Result<(), LoadError> {
        let tables = nest::Tables::parse(tables)?;
        self.own_casts = tables.own_casts(|name| self.skill_named(name));
        let monsters = &self.monsters;
        let unique = |id| monsters.get(&id).is_some_and(MonsterRef::is_unique);
        tables.describe(&mut self.nests, unique);
        for (world, nests) in tables.of_worlds() {
            if let Some(world) = self.worlds.get_mut(&world) {
                world.nests = nests;
            }
        }
        // `npcpos.txt` has them too, but a party has its copy of such a world for itself.
        for world in self.worlds.values().filter(|world| world.entry.in_party) {
            for nest in &mut self.nests {
                nest.asleep |= world.nests.iter().any(|its| its.id == nest.id);
            }
        }
        if self.nests.iter().all(|nest| nest.champions.is_none()) {
            let of_any = |goal: &Goal| {
                !matches!(
                    goal.task,
                    Task::Hunt {
                        rarity: Some(_),
                        ..
                    }
                )
            };
            self.quests.retain(|quest| quest.goals.iter().all(of_any));
        }
        Ok(())
    }

    /// What happens in the worlds, from the exported tables; `text` as for
    /// [`RefData::add_drops`]. The rows of the monsters come before
    /// ([`RefData::add_characters`]).
    pub fn add_triggers<'a>(&mut self, text: impl Fn(&str) -> &'a str) -> Result<(), LoadError> {
        let missing = trigger::FILES
            .into_iter()
            .filter(|file| text(file).is_empty());
        self.missing_triggers = missing.collect();
        let model = |name: &str| {
            let mut models = self.monsters.keys().copied();
            models.find(|model| self.code_name(*model) == Some(name))
        };
        self.triggers = trigger::read(text, model)?;
        Ok(())
    }

    /// What happens in `layer` when something else does. The world that all share is the first.
    pub(crate) fn triggers_in(&self, layer: Layer) -> &[Trigger] {
        let world = layer.world().unwrap_or(1);
        self.triggers.get(&world).map_or(&[], Vec::as_slice)
    }

    /// What monsters drop, from the exported tables: `text` gives the text of a
    /// file, which is empty for one that is missing. The rows of the items come
    /// before ([`RefData::add_items`]).
    pub fn add_drops<'a>(&mut self, text: impl Fn(&str) -> &'a str) -> Result<(), LoadError> {
        self.drops = Drops::read(text, &self.items)?;
        Ok(())
    }

    /// What Haroeris and Seth, who change their shapes, have besides their rows: more skills
    /// ([`RefObjCharExtraSkill`]) and places for their helpers ([`RefGameWorldNpc`]).
    pub fn add_shapes<'a>(&mut self, text: impl Fn(&str) -> &'a str) -> Result<(), LoadError> {
        let more = Table::<RefObjCharExtraSkill>::parse(text(RefObjCharExtraSkill::FILES[0]))?;
        let skills = |row: &RefObjCharExtraSkill| {
            let skills = row.skills.into_iter().filter(|skill| *skill != 0);
            (row.character, skills.collect())
        };
        self.more_skills = more.rows().iter().map(skills).collect();
        let places = Table::<RefGameWorldNpc>::parse(text(RefGameWorldNpc::FILES[0]))?;
        let places = places.into_rows().into_iter();
        let places = places.filter(|place| place.group == "INS_DEFAULT");
        self.helper_places = places.map(|place| (place.name.clone(), place)).collect();
        Ok(())
    }

    /// What monsters, companions and mounts resist, from the exported tables; `text` as for
    /// [`RefData::add_drops`]. Their rows come before ([`RefData::add_characters`]).
    pub fn add_resists<'a>(&mut self, text: impl Fn(&str) -> &'a str) -> Result<(), LoadError> {
        let characters = Table::<RefObjChar>::parse(text(RefObjChar::FILES[0]))?;
        let models = Table::<RefObjCommon>::parse(text(RefObjCommon::FILES[0]))?;
        let monsters = self.monsters.iter_mut();
        let creatures = monsters.chain(&mut self.companions).chain(&mut self.mounts);
        for (&id, creature) in creatures {
            let row = models.get(id).and_then(|model| characters.get(model.link));
            creature.resists = row.copied().unwrap_or_default();
        }
        Ok(())
    }

    pub fn drops(&self) -> &Drops {
        &self.drops
    }

    /// Whether `ref_id` is an NPC's model: a characterdata row with the type
    /// ids 1/2/2.
    pub fn is_npc(&self, ref_id: u32) -> bool {
        let row = self.row(ref_id);
        row.is_some_and(|row| matches!(row.type_ids(), Some((1, 2, 2, _))))
    }

    /// The monster model `ref_id` (characterdata type ids 1/2/1); `None` for
    /// any other model and for a monster row without HP.
    pub fn monster(&self, ref_id: u32) -> Option<MonsterRef> {
        self.monsters.get(&ref_id).copied()
    }

    /// The models of the robbers on the side of `side` in `region` that are of `level`, or
    /// of the next lower one that has any.
    pub(crate) fn robbers(&self, side: Job, region: u16, level: u8) -> Vec<u32> {
        /// What the names of Europe's begin with.
        const EUROPES: &str = "MOB_EU_";

        let european = self.european.contains(&region);
        let all = self.monsters.iter();
        let all = all.filter(|(_, row)| row.side == Some(side) && row.level <= level);
        let mut here: Vec<(u8, u32)> = all.map(|(ref_id, row)| (row.level, *ref_id)).collect();
        here.retain(|(_, ref_id)| {
            let name = self.code_name(*ref_id);
            name.is_some_and(|name| name.starts_with(EUROPES) == european)
        });
        here.sort_unstable();
        let highest = here.last().map_or(0, |(level, _)| *level);
        let highest = here.into_iter().filter(|(level, _)| *level == highest);
        highest.map(|(_, ref_id)| ref_id).collect()
    }

    /// The monster model `ref_id` with `rarity` in place of its row's.
    pub(crate) fn monster_as(&self, ref_id: u32, rarity: u8) -> Option<MonsterRef> {
        let resists = self.monster(ref_id)?.resists;
        let ordinary = ordinary(self.row(ref_id)?);
        Some(MonsterRef {
            resists,
            ..ordinary.of_rarity(rarity)
        })
    }

    /// The mount `ref_id` (characterdata type ids 1/2/3/1 and 1/2/3/2): a horse or
    /// what is ridden like one, and a transport. `None` for any other model and for a
    /// row without HP.
    pub fn mount(&self, ref_id: u32) -> Option<MonsterRef> {
        self.mounts.get(&ref_id).copied()
    }

    /// The mount with the code name `name`: a scroll names what it calls.
    pub fn mount_named(&self, name: &str) -> Option<u32> {
        let mut models = self.mounts.keys().copied();
        models.find(|model| self.code_name(*model) == Some(name))
    }

    /// The companion `ref_id` and its kind: a transport, a growth pet, a grab pet or who goes along
    /// for a quest (characterdata type ids 1/2/3/2 to 1/2/3/4 and 1/2/3/6 to 1/2/3/8). `None` for
    /// any other model and for a row without HP.
    pub fn companion(&self, ref_id: u32) -> Option<(CosKind, MonsterRef)> {
        let data = *self.companions.get(&ref_id)?;
        Some((self.row(ref_id)?.cos_kind()?, data))
    }

    /// What the companion `ref_id` is at its next level; `None` at the last.
    pub fn next_level(&self, ref_id: u32) -> Option<u32> {
        self.companion_named(self.row(ref_id)?.next_level()?)
    }

    /// The companion with the code name `name`.
    pub fn companion_named(&self, name: &str) -> Option<u32> {
        let mut models = self.companions.keys().copied();
        models.find(|model| self.code_name(*model) == Some(name))
    }

    /// The value `name` as the passive skill among `skills` sets it that has it, 0 without
    /// one [F OpenVSRO, e404152d5].
    pub fn passive(&self, skills: &[u32], name: Option<&str>) -> f32 {
        let sets = |name| {
            let row = |id: &u32| self.skills.get(&i32::try_from(*id).ok()?);
            let passive = skills.iter().filter_map(row).filter(|r| r.activity() == 0);
            passive.filter_map(|r| r.sets(name)).max()
        };
        name.and_then(sets).unwrap_or(0) as f32
    }

    /// The passive skills among `skills` that add to a value.
    pub fn passive_boosts<'a>(
        &'a self,
        skills: &'a [u32],
    ) -> impl Iterator<Item = &'a PassiveBoosts> {
        skills.iter().filter_map(|id| self.passive_boosts.get(id))
    }

    /// The rows of `siegefortress.txt`.
    pub fn add_fortresses(&mut self, table: &str) -> Result<(), LoadError> {
        self.fortresses = Table::parse(table)?;
        Ok(())
    }

    pub fn fortresses(&self) -> &[Fortress] {
        self.fortresses.rows()
    }

    /// The rows of `siegefortressbattlerank.txt`.
    pub fn add_battle_ranks(&mut self, table: &str) -> Result<(), LoadError> {
        self.battle_ranks = BattleRankTable::parse(table)?;
        Ok(())
    }

    pub fn battle_ranks(&self) -> &BattleRankTable {
        &self.battle_ranks
    }

    /// The rows of `siegefortressitemforge.txt`.
    pub fn add_forge_wares(&mut self, table: &str) -> Result<(), LoadError> {
        self.forge_wares = Table::parse(table)?;
        Ok(())
    }

    /// What the smith or the trainer of the fortress makes of this item.
    pub fn forge_ware(&self, fortress_id: u32, item: u32) -> Option<&ForgeWare> {
        let mut wares = self.forge_wares.rows().iter();
        wares.find(|ware| (ware.fortress_id, ware.item) == (fortress_id, item))
    }

    /// The caves of the fortresses, from `refsiegedungeon.txt`.
    pub fn add_fortress_caves(&mut self, text: &str) -> Result<(), LoadError> {
        self.fortress_caves = Table::parse(text)?;
        Ok(())
    }

    /// The cave that the guild of the fortress may open.
    pub(crate) fn fortress_cave(&self, fortress_id: u32) -> Option<&FortressCave> {
        let mut rows = self.fortress_caves.rows().iter();
        rows.find(|row| row.fortress_id == fortress_id)
    }

    /// The blessings of the fortresses, from `refsiegeblessbuff.txt`.
    pub fn add_fortress_blessings(&mut self, text: &str) -> Result<(), LoadError> {
        self.fortress_blessings = Table::parse(text)?;
        Ok(())
    }

    pub(crate) fn fortress_blessings(&self) -> &[FortressBlessing] {
        self.fortress_blessings.rows()
    }

    /// The guards that may stand in the fortresses, from `siegefortressguard.txt`, and how they
    /// behave, from `reftactics.tsv`, which names only the first level of a kind. The rows of
    /// characterdata come before ([`RefData::add_characters`]).
    pub fn add_fortress_guards(&mut self, tables: [&str; 2]) -> Result<(), LoadError> {
        let [guards, tactics] = tables;
        self.fortress_guards = Table::parse(guards)?;
        let tactics = Table::<RefTactics>::parse(tactics)?;
        let first = self.characters.0.iter().filter_map(|(id, row)| {
            row.guard_kind()?;
            let name = kind_name(row);
            let is_first = name == row.code_name().as_str();
            let id = u32::try_from(*id).ok().filter(|_| is_first)?;
            Some((name.to_owned(), Tactics::alone(&tactics, id, 0)))
        });
        self.guard_tactics = first.collect();
        Ok(())
    }

    /// What a guild can put into a fortress, and how it behaves.
    pub(crate) fn guard(&self, ref_id: u32) -> Option<(GuardKind, MonsterRef, Tactics)> {
        let row = self.row(ref_id)?;
        let tactics = self.guard_tactics.get(kind_name(row)).copied();
        Some((
            row.guard_kind()?,
            ordinary(row),
            tactics.unwrap_or_default(),
        ))
    }

    /// The guards of this kind that may stand in the fortress: their levels and their models.
    pub(crate) fn guards_of(&self, fortress: u32, kind: &str) -> Vec<(u32, u32)> {
        let rows = self.fortress_guards.rows().iter();
        let rows = rows.filter(|row| row.fortress_id == fortress);
        let rows = rows.filter_map(|its| Some((its.model, self.row(its.model)?)));
        let its = rows.filter(|(_, row)| kind_name(row) == kind);
        its.map(|(model, row)| (row.level().unwrap_or(0), model))
            .collect()
    }

    /// The flag of a guild with the code name `code`, if it is one.
    pub(crate) fn flag_named(&self, code: &str) -> Option<u32> {
        let mut rows = self.characters.0.iter();
        let (id, _) = rows.find(|(_, row)| {
            row.guard_kind() == Some(GuardKind::Flag) && row.code_name().as_str() == code
        })?;
        u32::try_from(*id).ok()
    }

    /// The model of `level` that is of the kind `kind`.
    pub(crate) fn of_kind(&self, kind: &str, level: u32) -> Option<u32> {
        let mut rows = self.characters.0.iter();
        let (id, _) = rows.find(|(_, row)| row.level() == Some(level) && kind_name(row) == kind)?;
        u32::try_from(*id).ok()
    }

    /// The skill of the flag or the structure `ref_id` whose buff lies around it for its guild.
    pub(crate) fn aura_of(&self, ref_id: u32) -> Option<u32> {
        let mut skills = self.row(ref_id)?.default_skills();
        skills.find(|skill| {
            let area = self.buff(*skill).and_then(|buff| buff.area);
            area.is_some_and(|area| area.whom == OF_GUILD)
        })
    }

    /// The places in the fortresses for structures, from the tables of [`SIEGE_FILES`] in
    /// that order. The rows of the fortresses, of the structures and of the regions come before
    /// ([`RefData::add_fortresses`], [`RefData::add_characters`], [`RefData::add_regions`]).
    pub fn add_siege_places(&mut self, tables: [&str; 4]) -> Result<(), LoadError> {
        let [zones, worlds, settings, upgrades] = tables;
        let zones = Table::<EventZone>::parse(zones)?;
        let (worlds, settings) = (Table::parse(worlds)?, Table::parse(settings)?);
        let upgrades = Table::<StructureUpgrade>::parse(upgrades)?;
        let rows = self.characters.0.iter();
        let rows = rows.filter(|(_, row)| row.structure_kind().is_some());
        let structures: HashMap<&str, u32> = rows
            .filter_map(|(id, row)| Some((row.code_name().as_str(), u32::try_from(*id).ok()?)))
            .collect();
        let id_of = |fortress: &str| {
            let mut fortresses = self.fortresses.rows().iter();
            Some(fortresses.find(|row| row.codename == fortress)?.id)
        };
        let areas = fortress_areas(&settings);
        let areas = areas.filter_map(|(area, fortress)| Some((area, id_of(fortress)?)));
        let areas: HashMap<&str, u32> = areas.collect();
        let regions = self.lands.iter();
        let regions = regions.filter_map(|(id, land)| Some((*id, *areas.get(land.as_str())?)));
        self.fortress_regions = regions.collect();
        let place = |zone: &EventZone| {
            let fortress = fortress_of_world(&worlds, &settings, &zone.world)?;
            Some(SiegePlace {
                id: zone.id,
                fortress_id: id_of(fortress)?,
                name: zone.name.clone(),
                structure: *structures.get(zone.object.as_str())?,
            })
        };
        let places = zones.rows().iter().filter_map(place).collect();
        let steps = upgrades.rows().iter().filter_map(|row| {
            let model = structures.get(row.object.as_str())?;
            let next = row.next.each_ref();
            Some((
                *model,
                next.map(|name| structures.get(name.as_str()).copied()),
            ))
        });
        self.siege_steps = steps.collect();
        self.siege_places = places;
        Ok(())
    }

    /// What the structure `ref_id` of a fortress is built up to by one of its four choices, if it
    /// has that one.
    pub(crate) fn built_up(&self, ref_id: u32, choice: u8) -> Option<u32> {
        *self.siege_steps.get(&ref_id)?.get(usize::from(choice))?
    }

    /// The structure that `ref_id` was built up from, if it was.
    pub(crate) fn built_down(&self, ref_id: u32) -> Option<u32> {
        let mut steps = self.siege_steps.iter();
        let (model, _) = steps.find(|(_, next)| next.contains(&Some(ref_id)))?;
        Some(*model)
    }

    /// What the structure `ref_id` of a fortress costs its guild.
    pub(crate) fn structure_costs(&self, ref_id: u32) -> Option<StructureCosts> {
        self.row(ref_id)?.structure_costs()
    }

    /// The doors that worlds open and shut, from `eventzonedata.txt`.
    pub(crate) fn add_doors(&mut self, zones: &str) -> Result<(), LoadError> {
        let zones = Table::<EventZone>::parse(zones)?.into_rows();
        let doors = zones.into_iter().filter(|zone| zone.kind == "OBJECT");
        self.doors = doors.map(|zone| (zone.id, zone.name)).collect();
        Ok(())
    }

    /// The land that `region` is of, as `refregion.txt` names it.
    pub(crate) fn land(&self, region: u16) -> Option<&str> {
        self.lands.get(&region).map(String::as_str)
    }

    /// Nobody comes onto the structure at the place `id` of a fortress any more, or everybody
    /// does again ([`Ground::shut`]).
    pub(crate) fn shut_structure(&mut self, id: u32, is_shut: bool) {
        if let Some(place) = self.siege_places.iter().find(|place| place.id == id) {
            self.ground.shut(Layer::SHARED, &place.name, is_shut);
        }
    }

    /// Before the edge of the structure at the place `id` of a fortress, where it is nearest to
    /// `from` ([`Ground::beside_named`]).
    pub(crate) fn beside_structure(&self, id: u32, from: Position) -> Option<Position> {
        let place = self.siege_places.iter().find(|place| place.id == id)?;
        self.ground.beside_named(&place.name, from)
    }

    /// The fortress that `region` is of, if it is of one.
    pub fn fortress_at(&self, region: u16) -> Option<u32> {
        self.fortress_regions.get(&region).copied()
    }

    /// The place of the gate that the winch `ref_id` moves: the winch has its name where other
    /// models have that of the one they copy [F OpenVSRO, e404152d5].
    pub(crate) fn place_of_gate(&self, winch: u32) -> Option<&SiegePlace> {
        let name = self.row(winch)?.org_obj_code()?;
        self.siege_places.iter().find(|place| place.name == name)
    }

    /// The structure `ref_id` of a fortress (characterdata type ids 1/2/5); `None` for any
    /// other model. One that is a place to build at has no HP.
    pub(crate) fn structure(&self, ref_id: u32) -> Option<(StructureKind, MonsterRef)> {
        let row = self.row(ref_id)?;
        Some((row.structure_kind()?, ordinary(row)))
    }

    /// The fortress that taxes the entity of model `ref_id`: that of an NPC row or a TID1 4 row,
    /// if `siegefortress.txt` lists it. When such an entity is selected, the original client
    /// reads two bytes for the tax [V original handler]. The TID1 4 rows of the user's data are
    /// the gate buildings of `teleportbuilding.txt`.
    pub fn fortress_of(&self, ref_id: u32) -> Option<u32> {
        let name = match self.row(ref_id) {
            Some(row) if matches!(row.type_ids(), Some((1, 2, 2, _) | (4, _, _, _))) => {
                row.fortress()
            }
            Some(_) => None,
            None => {
                let owner = i32::try_from(ref_id).ok()?;
                self.teleports.buildings.get(&owner)?.fortress.as_deref()
            }
        };
        let name = name?;
        let mut fortresses = self.fortresses.rows().iter();
        Some(fortresses.find(|row| row.codename == name)?.id)
    }

    /// The characterdata row `ref_id` of a player's model, as far as the
    /// server uses it; `None` for a row that is no player's (type ids 1/1),
    /// whose spawn record a player's would not be.
    pub fn character(&self, ref_id: u32) -> Option<CharacterRef> {
        let row = self.row(ref_id).filter(|row| row.is_player())?;
        let (walk_speed, run_speed) = (row.walk_speed()?, row.run_speed()?);
        Some(CharacterRef {
            walk_speed,
            run_speed,
        })
    }
}

/// The lands of `refregion.txt` that are Europe or lie behind it [F OpenVSRO, e404152d5].
const EUROPEAN_LANDS: [&str; 6] = ["Eu", "Am", "Ca", "DELTA", "SD", "KingsValley"];

/// What the server takes of `row`, a monster's, a mount's or a companion's; `None` for a row
/// without HP.
fn figure(row: &CharacterDataRow) -> Option<MonsterRef> {
    row.max_hp()?;
    Some(ordinary(row).of_rarity(row.rarity()))
}

/// The name of the kind that a guard of a fortress is of: that of its first level, which the other
/// levels have as that of the model that they copy.
fn kind_name(row: &CharacterDataRow) -> &str {
    row.org_obj_code().unwrap_or(row.code_name().as_str())
}

/// [`figure`] without what the row's rarity makes of it.
fn ordinary(row: &CharacterDataRow) -> MonsterRef {
    MonsterRef {
        max_hp: row.max_hp().unwrap_or(0),
        rarity: 0,
        level: row.level().and_then(|l| u8::try_from(l).ok()).unwrap_or(0),
        exp: row.exp_to_give().unwrap_or(0),
        regeneration: row.regeneration().unwrap_or(0),
        walk_speed: row.walk_speed().unwrap_or(0.0),
        run_speed: row.run_speed().unwrap_or(0.0),
        radius: row.radius() as f32,
        defense: row.physical_defence().map_or(0.0, |v| v as f32),
        absorption: row.physical_absorption().map_or(0.0, |v| v as f32),
        parry: row.parry_ratio().map_or(0.0, |v| v as f32),
        mag_defense: row.magical_defence() as f32,
        mag_absorption: row.magical_absorption() as f32,
        block: row
            .block_ratio()
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(0),
        hit: row.hit_ratio() as f32,
        critical: i32::try_from(row.critical_ratio()).unwrap_or(0),
        resists: RefObjChar::default(),
        side: match row.type_ids() {
            Some((1, 2, 1, 2)) => Some(Job::Thief),
            Some((1, 2, 1, 3)) => Some(Job::Hunter),
            _ => None,
        },
    }
}

/// The gear that `row` names (`'reqi'`): its TypeID3 and TypeID4.
fn gear(row: &SkillDataRow) -> [Option<(u8, u8)>; 3] {
    let named = row.params().filter(|(key, _)| *key == "reqi");
    let mut named = named.filter_map(|(_, args)| match *args {
        [kind, of] => Some((u8::try_from(kind).ok()?, u8::try_from(of).ok()?)),
        _ => None,
    });
    std::array::from_fn(|_| named.next())
}

/// What the passive skill of `row` adds to the values, if anything.
fn passive_boosts(row: &SkillDataRow) -> Option<(u32, PassiveBoosts)> {
    let passive = PassiveBoosts {
        boosts: Boosts::of(row),
        gear: gear(row),
        all_gear: row.param("reqn").is_some(),
    };
    (passive.boosts != Boosts::default()).then_some((row.id(), passive))
}

/// What casting `skill`, the skill of `row`, takes.
fn cast(skill: u32, row: &SkillDataRow) -> Cast {
    Cast {
        skill,
        casting_ms: row.preparing_time_ms() + row.casting_time_ms(),
        duration_ms: row.action_duration_ms(),
        reuse_ms: row.reuse_delay_ms(),
        group: cooldown_group(row),
        mp: row.mp_cost(),
        weapons: row.required_weapons(),
        gear: gear(row),
        ammo: ammo(row),
        passives: passives(row),
    }
}

/// Each hit takes as many as the row names [F OpenVSRO, e404152d5].
fn ammo(row: &SkillDataRow) -> Option<Ammo> {
    let named = |n| u16::try_from(row.param_arg("cnsm", n)?).ok();
    Some(Ammo {
        kind: u8::try_from(named(1)?).ok()?,
        count: named(2)? * u16::from(row.hit_count()),
    })
}

/// The row names each of them alone, of those for one use [S].
fn passives(row: &SkillDataRow) -> Passives {
    let named = |names: &[&'static str]| names.iter().copied().find(|name| row.carries(name));
    Passives {
        power: named(&[
            "E1SA", "E2SA", "E2AA", "CBAT", "DGAT", "EAAT", "COAT", "FIAT", "LIAT", "DTAT", "BLAT",
            "MUAT", "HLAT",
        ]),
        aim: named(&["DGHR", "E2AH"]),
        reach: named(&["CBRA", "WIRU"]),
        lasts: named(&["DTDR"]),
        mp: named(&["WIMD", "BDMD", "HLMD"]),
        ambush: named(&["DGAA"]),
        sure: named(&["SAAA"]),
    }
}

/// The attack `skill` of `row`, reaching `reach`.
fn attack(row: &SkillDataRow, reach: f32) -> Option<AttackSkill> {
    let leaps = leap(row);
    let first = |key| u32::try_from(row.param_after(key).unwrap_or(0)).ok();
    let (sure, of_most_hp) = (first("pdmg")?, first("pdm2")?);
    let drains = |n| u32::try_from(row.param_arg("dmgt", n).unwrap_or(0)).unwrap_or(0);
    let bare = row.param("att").is_none();
    Some(AttackSkill {
        cast: cast(row.id(), row),
        chain: row.chain_code().and_then(|next| u32::try_from(next).ok()),
        hits: row.hit_count(),
        bare,
        harmless: bare && (sure + of_most_hp == 0 || pulse(row).is_some()),
        sure,
        of_most_hp,
        by_level: false,
        drains: [0, 1].map(drains),
        calls: row.helpers().next().is_some(),
        helps: false,
        shape: match row.ai_type() {
            b'X' => 1,
            b'Y' => 2,
            _ => 0,
        },
        turns: row.turns_into(),
        states: row.leaves_states(),
        taunt: taunt(row),
        percent: u16::try_from(row.attack_percent().unwrap_or(0)).ok()?,
        adds: attack_adds(row),
        ambush: 0.0,
        critical: row.param_after("att").is_some_and(|kind| kind & 4 != 0),
        magical: row.param_after("att").is_some_and(|kind| kind & 8 != 0),
        dru: row.param_after("att").is_some_and(|kind| kind & 3 != 0),
        imbued: row
            .param_arg("att", 4)
            .map_or(0, |share| u16::try_from(share).unwrap_or(0)),
        masteries: row.carries("MAAT").then(|| row.masteries()),
        reach,
        weight: row.ai_attack_chance(),
        targeted: row.target_required() && leaps.is_none_or(|leap| leap.kind == LeapKind::Charge),
        leaps,
        ahead: row.carries("fitp"),
        area: area(row, 1),
        curse: curse(row),
    })
}

fn leap(row: &SkillDataRow) -> Option<Leap> {
    let kinds = [
        ("tele", LeapKind::Run),
        ("tel2", LeapKind::Teleport),
        ("tel3", LeapKind::Charge),
    ];
    kinds.into_iter().find_map(|(key, kind)| {
        let far = row.param_arg(key, 1)? as f32;
        Some(Leap { far, kind })
    })
}

fn taunt(row: &SkillDataRow) -> Taunt {
    let key = if row.carries("tant") { "tant" } else { "tnt2" };
    let arg = |key, n| row.param_arg(key, n).unwrap_or(0) as u32;
    Taunt {
        percent: arg(key, 1),
        adds: arg(key, 0),
        weapon: arg("pwtt", 0),
    }
}

/// Every how many ms a skill strikes long after its cast and where, if it does: an aura has
/// `'pdmg'` and an `'efr'` of kind 2, and what lies on the ground for its time one of kind 3.
fn pulse(row: &SkillDataRow) -> Option<(u32, Area)> {
    let every_ms = u32::try_from(row.param_after("puls")?).ok()?;
    let aura = area(row, 2).filter(|_| row.carries("pdmg"));
    let field = || area(row, 3).filter(|_| row.duration_ms().is_some());
    Some((every_ms, aura.or_else(field)?))
}

/// How near one has to come to spring what a skill lays on the ground, if that is a trap that
/// strikes around it (`'trap'` with an `'efr'` of kind 1).
fn trap(row: &SkillDataRow) -> Option<f32> {
    let strikes = row.param("trap").is_some() && area(row, 1).is_some();
    Some(area(row, 3).filter(|_| strikes)?.radius)
}

fn capture(row: &SkillDataRow) -> Option<Capture> {
    Some(Capture {
        most_level: u8::try_from(row.param_after("mcap")?).ok()?,
        item: u32::try_from(row.param_arg("mcap", 1)?).ok()?,
    })
}

fn curse(row: &SkillDataRow) -> Option<Curse> {
    let turns = || {
        Some(Turns {
            every_ms: u32::try_from(row.param_after("puls")?).ok()?,
            most: usize::try_from(row.param_arg("lnks", 2)?).ok()?,
        })
    };
    let turns = turns().filter(|_| row.carries("lks2"));
    let takes = row.carries("terd") || row.carries("thrd");
    let arg = |n| u32::try_from(row.param_arg("stns", n)?).ok();
    let stone = || {
        Some(Stone {
            first_ms: arg(0)?,
            percent: arg(1)?,
            every_ms: arg(2)?,
        })
    };
    let curse = Curse {
        lasts_ms: row.duration_ms()?,
        turns,
        stone: stone(),
        baits: row.carries("hitm"),
        traces: link(row).filter(|_| row.carries("hntp")),
    };
    let ties = curse.turns.is_some() || curse.baits || curse.traces.is_some();
    (takes || ties || curse.stone.is_some()).then_some(curse)
}

/// What a buff ties its caster to whom it is on with (`'lnks'`). One that keeps to itself is of
/// no kind.
fn link(row: &SkillDataRow) -> Option<Link> {
    let &[kind, range, most, ..] = row.param("lnks")? else {
        return None;
    };
    Some(Link {
        kind: if row.carries("lks2") { 0 } else { kind },
        range: range as f32,
        most: u32::try_from(most).ok()?,
    })
}

/// What a skill lays on the ground for a monster to step into.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Snare {
    /// The models that it is for.
    pub monsters: Vec<u32>,
    /// How far from it they spring it.
    pub radius: f32,
    /// How far from it its caster may go (`'lnks'`).
    pub leash: f32,
    pub lasts_ms: u32,
}

/// The area of a skill: its `'efr'` of `kind`, 1 (whom a hit or a cast takes in), 2 (an
/// aura, whose number counts only if it strikes) or 3 (what it leaves on the ground),
/// with its shape, its radius, how many it hits with the target, 0 for any number, and
/// how much less each takes than the one before, in percent [F OpenVSRO, e404152d5].
pub(crate) fn area(row: &SkillDataRow, kind: i64) -> Option<Area> {
    let named = row.params().filter(|(key, _)| *key == "efr");
    let mut named = named.map(|(_, args)| args);
    let of_kind = named.find(|args| args.first() == Some(&kind))?;
    let &[_, shape, radius, most, less, whom] = of_kind else {
        return None;
    };
    let shape = match shape {
        1 => Shape::CircleAroundCaster,
        2 => Shape::Circle,
        3 => Shape::Line,
        4 => Shape::LineToTarget,
        6 => Shape::Chain,
        _ => return None,
    };
    let most = usize::try_from(most).ok()?;
    let most = if most == 0 { usize::MAX } else { most };
    Some(Area {
        shape,
        radius: radius as f32,
        most,
        share: u32::try_from(100 - less).ok()?,
        whom,
    })
}

/// The third and the fourth argument of `'att'`.
fn attack_adds(row: &SkillDataRow) -> (f32, f32) {
    let arg = |n| row.param_arg("att", n).map_or(0.0, |v| v as f32);
    (arg(2), arg(3))
}

/// The group a skill cools down with: the highest byte of Action_Overlap
/// [V original server]. The lower bytes are set in 1587 of the 30,661 rows
/// of the user's skilldata, so the column is no group by itself.
pub(crate) fn cooldown_group(row: &SkillDataRow) -> u8 {
    row.action_overlap().to_be_bytes()[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table row: `values` at their columns, 0 elsewhere.
    fn row(width: usize, values: &[(usize, &str)]) -> String {
        let mut row = vec!["0"; width];
        for (at, value) in values {
            row[*at] = value;
        }
        row.join("\t")
    }

    /// A store at NPC_CH_POTION selling, at tab 0, the MP potion in slot 5
    /// (a stack, package Data 0), an alchemy recipe in slot 6 (a stack whose
    /// package row has Data 1, as the user's _B recipes have) and a sword in
    /// slot 7. Only the potion lands as one stack; the recipe and the sword
    /// land piece by piece.
    #[test]
    fn a_good_lands_piece_by_piece_unless_it_is_a_stack_of_package_data_0() {
        let mut data = RefData::default();
        data.add_characters(&row(105, &[(1, "2005"), (2, "NPC_CH_POTION")]))
            .unwrap();
        for (id, code, tid) in [
            ("11", "ITEM_ETC_MP_POTION_01", ["3", "3", "1", "2"]),
            (
                "3800",
                "ITEM_ETC_ARCHEMY_REINFORCE_RECIPE_WEAPON_B",
                ["3", "3", "10", "1"],
            ),
            ("3632", "ITEM_CH_SWORD_01_A_DEF", ["3", "1", "6", "2"]),
        ] {
            let mut values = vec![(1, id), (2, code)];
            values.extend(tid.iter().enumerate().map(|(i, t)| (9 + i, *t)));
            data.add_items(&row(160, &values)).unwrap();
        }
        data.add_shops([
            "1\t15\t981\tGROUP_STORE_CH_POTION\tNPC_CH_POTION",
            "1\t15\tGROUP_STORE_CH_POTION\tSTORE_CH_POTION",
            "1\t15\tSTORE_CH_POTION\tSTORE_CH_POTION_GROUP1",
            "1\t15\t1\tSTORE_CH_POTION_TAB1\tSTORE_CH_POTION_GROUP1\tSN_STORE_CH_POTION_TAB1",
            "1\t15\tSTORE_CH_POTION_TAB1\tPACKAGE_MP\t5\n\
             1\t15\tSTORE_CH_POTION_TAB1\tPACKAGE_RECIPE\t6\n\
             1\t15\tSTORE_CH_POTION_TAB1\tPACKAGE_SWORD\t7",
            "1\t15\tPACKAGE_MP\tITEM_ETC_MP_POTION_01\t0\t0\t0\n\
             1\t15\tPACKAGE_RECIPE\tITEM_ETC_ARCHEMY_REINFORCE_RECIPE_WEAPON_B\t0\t0\t1\n\
             1\t15\tPACKAGE_SWORD\tITEM_CH_SWORD_01_A_DEF\t0\t0\t0",
            "1\t15\tPACKAGE_MP\t1\t0\t60\n\
             1\t15\tPACKAGE_RECIPE\t1\t0\t10\n\
             1\t15\tPACKAGE_SWORD\t1\t0\t890",
        ])
        .unwrap();
        let good = |item, price, per_piece| Good {
            item,
            price,
            besides: Vec::new(),
            per_piece,
        };
        let tab = data.shop_tab(2005, 0).unwrap();
        let sold = [5, 6, 7].map(|slot| data.shop_good(tab, slot));
        let expected = [
            Some(good(11, 60, false)),
            Some(good(3800, 10, true)),
            Some(good(3632, 890, true)),
        ];
        assert_eq!(sold, expected);
    }

    /// A basic attack's skilldata row: level 1, cast (activity 2), out of the
    /// skill book (tab 255), its duration, its cast weapons and its
    /// parameters from column 69 on.
    fn basic(id: &str, code: &str, duration: &str, weapons: [&str; 2], params: &[&str]) -> String {
        let mut values = vec![(1, id), (3, code), (7, "1"), (8, "2"), (13, duration)];
        values.extend([(50, weapons[0]), (51, weapons[1]), (57, "255")]);
        values.extend(params.iter().enumerate().map(|(at, p)| (69 + at, *p)));
        row(119, &values)
    }

    /// The sword of the bench and the basic attacks of the bare fist and the
    /// sword, with the values the user's data holds for them
    /// (itemdata_5000.txt:1683, skilldata_5000.txt:1 and :2).
    fn armoury() -> RefData {
        let mut data = RefData::default();
        let sword = [
            (1, "3632"),
            (9, "3"),
            (10, "1"),
            (11, "6"),
            (12, "2"),
            (94, "6"),
        ];
        let white = [(95, "15"), (96, "16"), (97, "16"), (98, "18")];
        data.add_items(&row(160, &[&sword[..], &white[..]].concat()))
            .unwrap();
        let att = |share| ["6386804", "5", share, "0", "0", share];
        data.add_skills(&basic(
            "1",
            "SKILL_PUNCH_01",
            "1500",
            ["1", "255"],
            &att("150"),
        ))
        .unwrap();
        let sword_base = [&att("60")[..], &["28003", "2", "2"]].concat();
        data.add_skills(&basic(
            "2",
            "SKILL_CH_SWORD_BASE_01",
            "1200",
            ["2", "3"],
            &sword_base,
        ))
        .unwrap();
        data
    }

    /// The sword strikes with the skill that names its type, for that skill's
    /// duration, hits and shares, as the rows above say; both basic attacks
    /// are of kind 5, which can be critical and which a 'dru' grows.
    #[test]
    fn a_weapons_basic_attack_comes_from_its_rows() {
        let data = armoury();
        let sword = AttackSkill {
            cast: Cast {
                skill: 2,
                duration_ms: 1200,
                weapons: Some((2, 3)),
                ..Cast::default()
            },
            hits: 2,
            harmless: false,
            percent: 60,
            critical: true,
            dru: true,
            imbued: 60,
            reach: 6.0,
            ..AttackSkill::default()
        };
        let fist = AttackSkill {
            cast: Cast {
                skill: 1,
                duration_ms: 1500,
                weapons: Some((1, 255)),
                ..Cast::default()
            },
            hits: 1,
            harmless: false,
            percent: 150,
            critical: true,
            dru: true,
            imbued: 150,
            ..AttackSkill::default()
        };
        assert_eq!(
            data.basic_attack(Some(3632), &Boosts::default()),
            Some(sword)
        );
        assert_eq!(data.basic_attack(None, &Boosts::default()), Some(fist));
    }

    /// SKILL_CH_SWORD_SMASH_A_01 as the user's data holds it
    /// (skilldata_5000.txt:3: 411 ms cast, 1022 ms action, 3000 ms reuse,
    /// Action_Overlap 0x02000000, 19 MP, mastery 257, `'att' 5 143 15 18 143
    /// 'getv' 'MAAT'`), cast with the sword: Action_Range 0 leaves the
    /// sword's reach, and the overlap's highest byte is its group, 2.
    #[test]
    fn an_attack_skill_comes_from_its_row() {
        let mut data = armoury();
        let columns = [(1, "3"), (3, "SKILL_CH_SWORD_SMASH_A_01"), (8, "2")];
        let times = [
            (12, "411"),
            (13, "1022"),
            (14, "3000"),
            (18, "33554432"),
            (34, "257"),
        ];
        let cast = [(22, "1"), (50, "2"), (51, "3"), (53, "19")];
        let params = [
            "6386804",
            "5",
            "143",
            "15",
            "18",
            "143",
            "1734702198",
            "1296122196",
        ];
        let params: Vec<_> = (69..).zip(params).collect();
        let values = [&columns[..], &times[..], &cast[..], &params[..]].concat();
        data.add_skills(&row(119, &values)).unwrap();
        let smash = AttackSkill {
            cast: Cast {
                skill: 3,
                casting_ms: 411,
                duration_ms: 1022,
                reuse_ms: 3000,
                group: 2,
                mp: 19,
                weapons: Some((2, 3)),
                ..Cast::default()
            },
            chain: None,
            hits: 1,
            harmless: false,
            percent: 143,
            adds: (15.0, 18.0),
            critical: true,
            dru: true,
            imbued: 143,
            masteries: Some((257, 0)),
            reach: 6.0,
            targeted: true,
            ..AttackSkill::default()
        };
        assert_eq!(
            data.attack_skill(3, Some(3632), &Boosts::default()),
            Some(smash)
        );
    }

    /// SKILL_CH_BOW_POWER_A_01 of the user's data draws the bow for 670 ms and aims for 800: it
    /// hits after both.
    #[test]
    fn a_cast_begins_with_its_preparing_time() {
        let mut data = armoury();
        let values = [(1, "87"), (8, "2"), (11, "670"), (12, "800"), (13, "530")];
        data.add_skills(&row(119, &values)).unwrap();
        let skill = data.attack_skill(87, None, &Boosts::default());
        let cast = skill.expect("it is an attack").cast;
        assert_eq!((cast.casting_ms, cast.lasts_ms()), (1470, 2000));
    }

    /// The bench's weapons in the user's data: the sword
    /// (itemdata_5000.txt:1683, white attack 15..16 to 16..18) strikes with
    /// SKILL_CH_SWORD_BASE_01 (skilldata_5000.txt:2: 1200 ms, share 60 %,
    /// 'mc' 2 2), the glaive (itemdata_5000.txt:1686, 16..17 to 20..22) with
    /// SKILL_CH_SPEAR_BASE_01 (skilldata_5000.txt:40: 1166 ms, 117 %, no
    /// 'mc'), bare hands with SKILL_PUNCH_01 (skilldata_5000.txt:1, 1500 ms).
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_benchs_weapons_strike_as_the_users_data_says() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let data = RefData::load(Path::new(&dir)).unwrap();
        let sword = data.basic_attack(
            data.item_named("ITEM_CH_SWORD_01_A_DEF"),
            &Boosts::default(),
        );
        let expected = AttackSkill {
            cast: Cast {
                skill: 2,
                duration_ms: 1200,
                reuse_ms: 1200,
                weapons: Some((2, 3)),
                ..Cast::default()
            },
            hits: 2,
            harmless: false,
            percent: 60,
            critical: true,
            dru: true,
            imbued: 60,
            masteries: Some((257, 0)),
            reach: 6.0,
            targeted: true,
            ..AttackSkill::default()
        };
        assert_eq!(sword, Some(expected));
        let glaive = data.basic_attack(
            data.item_named("ITEM_CH_TBLADE_01_A_DEF"),
            &Boosts::default(),
        );
        let expected = AttackSkill {
            cast: Cast {
                skill: 40,
                duration_ms: 1166,
                reuse_ms: 1166,
                weapons: Some((4, 5)),
                ..Cast::default()
            },
            hits: 1,
            harmless: false,
            percent: 117,
            critical: true,
            dru: true,
            imbued: 117,
            masteries: Some((258, 0)),
            reach: 18.0,
            targeted: true,
            ..AttackSkill::default()
        };
        assert_eq!(glaive, Some(expected));
        let fist = data
            .basic_attack(None, &Boosts::default())
            .map(|a| (a.cast.skill, a.cast.duration_ms, a.hits));
        assert_eq!(fist, Some((1, 1500, 1)));
        let basic: std::collections::HashSet<i32> = data.basic_skills.values().copied().collect();
        assert_eq!((data.basic_skills.len(), basic.len()), (15, 13));
    }

    /// The basic attacks are found by weapon type in an index built when the
    /// table loads, not by a search through all skills per swing (M9): the
    /// punch for bare hands (1), the sword's for swords and blades (2, 3).
    #[test]
    fn the_basic_attacks_are_indexed_by_weapon_type() {
        let data = armoury();
        assert_eq!(data.basic_skills, HashMap::from([(1, 1), (2, 2), (3, 2)]));
    }

    /// Gold as the user's data holds it: the Mangnyang is level 1
    /// (characterdata_5000.txt:27), a monster of level 1 drops 28 to 59
    /// (levelgold.txt:1), and 53 gold lie in ITEM_ETC_GOLD_01, 2850 in _02,
    /// each for 180 s (itemdata_5000.txt:1 and :2).
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_users_gold() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let data = RefData::load(Path::new(&dir)).unwrap();
        let level = data.monster(1933).map(|m| m.level);
        assert_eq!((level, data.gold_at(1)), (Some(1), Some(28..=59)));
        let piles = (data.gold_pile(53), data.gold_pile(2850));
        assert_eq!(piles, (Some(1), Some(2)));
        assert_eq!((data.decay_ms(1), data.decay_ms(2)), (180000, 180000));
    }

    /// The first columns of two rows of the user's `refregion.txt`: a dungeon,
    /// whose id the file has signed, and Jangan.
    #[test]
    fn a_region_is_read_by_its_id() {
        let mut data = RefData::default();
        let dungeon = "-32767\t0\t0\tWest_China\t?\t1\t1005\t-1\r\n";
        let jangan = "25000\t168\t97\tCHINA\tTown_Jangan\t0\t1001\t-1\r\n";
        data.add_regions(&(dungeon.to_owned() + jangan)).unwrap();
        assert_eq!(data.regions, [0x8001, 25000]);
        assert_eq!(
            [0x8001, 25000].map(|id| data.is_battlefield(id)),
            [true, false]
        );
        assert_eq!(
            (data.climate_of(0x8001), data.climate_of(25000)),
            (Some(1005), Some(1001))
        );
    }

    /// A monster has its row's HP, speed and radius times what its rarity gives:
    /// each row here has 100 HP and the numbers of the first line.
    #[test]
    fn a_monsters_rarity_makes_it_stronger_and_faster() {
        let mut data = RefData::default();
        for (rarity, expected) in [
            ("0", (1, 10.0, 20.0, 4.0)),
            ("1", (2, 15.0, 30.0, 6.0)),
            ("3", (1, 10.0, 20.0, 4.0)),
            ("4", (20, 30.0, 60.0, 12.0)),
            ("5", (100, 10.0, 20.0, 4.0)),
            ("6", (4, 17.0, 34.0, 6.0)),
            ("7", (30, 10.0, 20.0, 4.0)),
            ("8", (1, 10.0, 20.0, 4.0)),
        ] {
            let monster = [
                (1, "1"),
                (9, "1"),
                (10, "2"),
                (11, "1"),
                (15, rarity),
                (46, "10"),
                (47, "20"),
                (50, "4"),
                (59, "100"),
            ];
            data.add_characters(&row(100, &monster)).unwrap();
            let m = data.monster(1).unwrap();
            let has = (m.max_hp / 100, m.walk_speed, m.run_speed, m.radius);
            assert_eq!((m.rarity.to_string(), has), (rarity.to_owned(), expected));
        }
    }

    /// What is ridden is found by its number and its name. A transport gets about on
    /// its own legs too, a horse does not, and neither is a monster.
    #[test]
    fn a_mount_is_found_by_its_name() {
        let mut data = RefData::default();
        for (id, name, tid) in [
            ("2191", "COS_C_HORSE1", ["1", "2", "3", "1"]),
            ("2197", "COS_T_DHORSE1", ["1", "2", "3", "2"]),
            ("6106", "COS_P_WOLF_001", ["1", "2", "3", "3"]),
        ] {
            let mut values = vec![(1, id), (2, name), (59, "983")];
            values.extend((9..).zip(tid));
            data.add_characters(&row(100, &values)).unwrap();
        }
        let horse = data.mount_named("COS_C_HORSE1");
        assert_eq!(horse, Some(2191));
        assert_eq!(data.mount(2191).map(|m| m.max_hp), Some(983));
        assert_eq!(data.monster(2191), None);
        assert_eq!(data.companion(2191), None);
        assert_eq!(data.mount_named("COS_T_DHORSE1"), Some(2197));
        let kind = data.companion(2197).map(|(kind, _)| kind);
        assert_eq!(kind, Some(CosKind::Transport));
        assert_eq!(data.mount_named("COS_P_WOLF_001"), None);
    }

    /// Whoever goes along for a quest is a companion: what somebody caught, who follows, and who
    /// fights, too. A mercenary is none.
    #[test]
    fn who_goes_along_for_a_quest_is_a_companion() {
        let mut data = RefData::default();
        for (id, kind) in [("5", "5"), ("6", "6"), ("7", "7"), ("8", "8")] {
            let tid = [(9, "1"), (10, "2"), (11, "3"), (12, kind)];
            let values = [&[(1, id), (2, "COS"), (59, "983")][..], &tid].concat();
            data.add_characters(&row(100, &values)).unwrap();
        }
        let kinds = [5, 6, 7, 8].map(|id| data.companion(id).map(|(kind, _)| kind));
        let [caught, follows, fights] =
            [CosKind::Captured, CosKind::Follower, CosKind::Assaulter].map(Some);
        assert_eq!(kinds, [None, caught, follows, fights]);
    }

    /// The speeds of the bench characters' model come from the user's table.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_users_player_speeds() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let data = RefData::load(Path::new(&dir)).unwrap();
        let speeds = data.character(1907).map(|c| (c.walk_speed, c.run_speed));
        assert_eq!(speeds, Some((16.0, 50.0)));
    }

    #[test]
    fn a_character_has_the_masteries_of_its_country() {
        let mut data = RefData::default();
        data.add_characters(&row(105, &[(1, "1907"), (2, "CHAR_CH_MAN_A")]))
            .unwrap();
        data.add_characters(&row(105, &[(1, "14875"), (2, "CHAR_EU_MAN_A"), (14, "1")]))
            .unwrap();
        assert_eq!(data.masteries_of(1907), [257, 258, 259, 273, 274, 275, 276]);
        assert_eq!(data.masteries_of(14875), [513, 514, 515, 516, 517, 518]);
        assert_eq!(data.masteries_of(5), data.masteries_of(1907));
    }

    /// All 26 European models are there, whether or not the shards carry them.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_users_european_models_are_all_there() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let data = RefData::load(Path::new(&dir)).unwrap();
        let european = (14875..=14900).filter(|id| data.country(*id) == Some(EUROPE));
        assert_eq!(european.count(), 26);
    }

    /// What killing the bench's monsters gives, as the user's data says:
    /// MOB_CH_MANGNYANG 24 (characterdata_5000.txt:27), MOB_CH_YEOHA 235
    /// (:37), MOB_CH_TIGERWOMAN 451200 (:48).
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_monsters_give_the_users_exp() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let data = RefData::load(Path::new(&dir)).unwrap();
        let exp = |model| data.monster(model).map(|m| m.exp);
        let read = (exp(1933), exp(1943), exp(1954));
        assert_eq!(read, (Some(24), Some(235), Some(451200)));
    }

    /// What monsters of level 1, 10, 14 and 20 keep off of a fire: nothing
    /// without the tables of `docs/shard-export.md`.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_monsters_resist_as_the_users_do() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let dir = Path::new(&dir);
        let data = RefData::load(dir).unwrap();
        let burn = |model| data.monster(model).map(|m| m.resists.burn);
        let expected = if dir.join(RefObjChar::FILES[0]).exists() {
            [0, 20, 28, 40]
        } else {
            [0; 4]
        };
        assert_eq!([1933, 1943, 1947, 1956].map(burn), expected.map(Some));
    }
}
