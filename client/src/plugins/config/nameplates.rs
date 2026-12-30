//! Nameplate settings: floating name-label colors as AARRGGBB hex strings so
//! they can be customized in `config.yaml` without recompiling. Invalid hex
//! values warn and fall back to the built-in default at resolve time (mirrors
//! the chat color settings).

use bevy::prelude::*;
use serde::Deserialize;

use crate::plugins::config::chat::parse_argb;

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct NameplateSettings {
    pub colors: NameplateColorSettings,
}

/// AARRGGBB hex per nameplate kind.
#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct NameplateColorSettings {
    /// Your own character's name, outside a party.
    pub local_player: String,
    /// Other players.
    pub player: String,
    /// Whose name begins with `[GM]`.
    pub game_master: String,
    /// Who is of your party, you too.
    pub party: String,
    /// Who attacks the fortress that your guild attacks, but is of no union with it.
    pub rival: String,
    /// Foes by cape, job, guild or in the war for a fortress, and murderers.
    pub enemy: String,
    /// Who struck somebody that did nothing a moment ago.
    pub assaulter: String,
    /// Over a player of your own guild, and over yourself.
    pub own_guild: String,
    /// Over a player of another guild of the union.
    pub allied_guild: String,
    /// Over a player of a guild that yours is at war with.
    pub enemy_guild: String,
    /// Any other guild.
    pub guild: String,
    /// The title of an open stall, over its owner.
    pub stall: String,
    pub npc: String,
    pub monster: String,
    /// Unique/world-boss monsters.
    pub unique_monster: String,
    /// Pets, mounts and transports. Their owner's line over it has the colour of the owner.
    pub pet: String,
    /// A plain ground drop's hover label.
    pub item: String,
    /// A ground drop whose spawn record's rarity byte is non-zero, i.e. one
    /// carrying magic ("blue") options. Matches the inventory tooltip's
    /// `MAGIC_COLOR`.
    pub item_magic: String,
    /// A Seal-grade ("_RARE") ground drop — the ones that also get the sparkle
    /// pillar. Matches the inventory tooltip's `NAME_COLOR`.
    pub item_rare: String,
}

impl Default for NameplateColorSettings {
    fn default() -> Self {
        Self {
            local_player: "FFFFFFFF".into(),
            // [F OpenVSRO, e404152d5]
            player: "FFFFFFFF".into(),
            game_master: "FFFFD87A".into(),
            party: "FF62F5B1".into(),
            rival: "FF1ABAFF".into(),
            enemy: "FFFF6262".into(),
            assaulter: "FFFF58FE".into(),
            own_guild: "FFFEAD2E".into(),
            allied_guild: "FFA0FE68".into(),
            enemy_guild: "FFFF0000".into(),
            guild: "FF66B9FF".into(),
            stall: "FFFEB5FF".into(),
            npc: "FFFFFFFF".into(),
            monster: "FFFFFFFF".into(),
            unique_monster: "FFFF8C1A".into(),
            // [F OpenVSRO, e404152d5]
            pet: "FFFFFF55".into(),
            item: "FFFFFFFF".into(),
            // the inventory tooltip's MAGIC_COLOR / NAME_COLOR, so an item
            // reads the same colour on the ground and in the bag
            item_magic: "FF80B3FF".into(),
            item_rare: "FFFFD952".into(),
        }
    }
}

/// The parsed, ready-to-use colors (a resource so the per-frame update system
/// doesn't re-parse hex strings).
#[derive(Resource, Debug, Clone)]
pub struct NameplateColors {
    pub local_player: Color,
    pub player: Color,
    pub game_master: Color,
    pub party: Color,
    pub rival: Color,
    pub enemy: Color,
    pub assaulter: Color,
    pub own_guild: Color,
    pub allied_guild: Color,
    pub enemy_guild: Color,
    pub guild: Color,
    pub stall: Color,
    pub npc: Color,
    pub monster: Color,
    pub unique_monster: Color,
    pub pet: Color,
    pub item: Color,
    pub item_magic: Color,
    pub item_rare: Color,
}

/// The palette a default (or absent) `NameplateColorSettings` block resolves to.
///
/// Needed because the resource is now `init_resource`d and (re)filled by an
/// apply system whenever `ClientConfig` changes — see
/// [`crate::plugins::settings::live`] — instead of being derived once in
/// `Plugin::build`, where a later config edit could never reach it.
impl Default for NameplateColors {
    fn default() -> Self {
        NameplateColorSettings::default().resolved()
    }
}

impl NameplateColorSettings {
    pub fn resolved(&self) -> NameplateColors {
        let defaults = NameplateColorSettings::default();
        let parse = |field: &str, value: &str, default: &str| {
            parse_argb(value).unwrap_or_else(|| {
                warn!("config: invalid nameplate color {field}={value:?}, using {default}");
                parse_argb(default).expect("default nameplate colors are valid")
            })
        };
        NameplateColors {
            local_player: parse("local_player", &self.local_player, &defaults.local_player),
            player: parse("player", &self.player, &defaults.player),
            game_master: parse("game_master", &self.game_master, &defaults.game_master),
            party: parse("party", &self.party, &defaults.party),
            rival: parse("rival", &self.rival, &defaults.rival),
            enemy: parse("enemy", &self.enemy, &defaults.enemy),
            assaulter: parse("assaulter", &self.assaulter, &defaults.assaulter),
            own_guild: parse("own_guild", &self.own_guild, &defaults.own_guild),
            allied_guild: parse("allied_guild", &self.allied_guild, &defaults.allied_guild),
            enemy_guild: parse("enemy_guild", &self.enemy_guild, &defaults.enemy_guild),
            guild: parse("guild", &self.guild, &defaults.guild),
            stall: parse("stall", &self.stall, &defaults.stall),
            npc: parse("npc", &self.npc, &defaults.npc),
            monster: parse("monster", &self.monster, &defaults.monster),
            unique_monster: parse(
                "unique_monster",
                &self.unique_monster,
                &defaults.unique_monster,
            ),
            pet: parse("pet", &self.pet, &defaults.pet),
            item: parse("item", &self.item, &defaults.item),
            item_magic: parse("item_magic", &self.item_magic, &defaults.item_magic),
            item_rare: parse("item_rare", &self.item_rare, &defaults.item_rare),
        }
    }
}
