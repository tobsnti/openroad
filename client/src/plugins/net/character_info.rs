//! Components holding server-sent character data on in-world entities.
//!
//! Deliberately entity-agnostic: today only the local player receives them
//! (from CHARACTER_DATA, 0x3013), but remote players and NPCs share the same
//! wire blocks, so the same components will carry their data later.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::character_data::{
    ActiveQuest, CharacterStats, CollectedTalismans, EntityState, InventoryItem, JobInfo,
    KnownSkill, Mastery, ParsedCharacterInfo, PlayerExtras,
};

use crate::plugins::foes::WornSuit;
use crate::plugins::net::entities::DisplayName;
use crate::plugins::player::Player;

/// The world that all characters share. A dungeon, a fight and the like have one of their own.
const SHARED_WORLD: u32 = 0x0001_0001;

/// The character record the server sent for this entity. Sections the parser
/// could not extract stay `None`/empty (see `packets::agent::character_data`).
#[derive(Component, Clone, Debug, Default)]
#[allow(dead_code)] // parsed-but-unconsumed SRO data; UI/gameplay reads land later
pub struct CharacterInfo {
    pub name: Option<String>,
    pub stats: Option<CharacterStats>,
    pub inventory_size: Option<u8>,
    pub inventory: Vec<InventoryItem>,
    pub avatar_items: Vec<InventoryItem>,
    pub masteries: Vec<Mastery>,
    pub skills: Vec<KnownSkill>,
    pub completed_quests: Vec<u32>,
    /// The active-quest records of the quest section, mirrored here like every
    /// other section of the record (layout: [`ActiveQuest`]); `None` when the
    /// record did not parse that far, so "no quests" and "not known" stay
    /// apart in the quest window.
    pub active_quests: Option<Vec<ActiveQuest>>,
    pub collection: Vec<CollectedTalismans>,
    pub job: Option<JobInfo>,
    pub extras: Option<PlayerExtras>,
    /// The character's body state at login (invisibility/stealth/berserk), from
    /// the state block — `None` if the state block was absent.
    pub body_state: Option<u8>,
}

impl CharacterInfo {
    /// The highest level it ever had. The record does not follow a level-up, so the `level` it
    /// has now counts as well.
    pub fn highest_level(&self, level: u8) -> u8 {
        self.stats.map_or(level, |stats| stats.max_level.max(level))
    }

    /// Whether it is not in the world that all characters share.
    pub fn in_own_world(&self) -> bool {
        let extras = self.extras.as_ref();
        extras.is_some_and(|extras| extras.world != SHARED_WORLD)
    }
}

impl From<&ParsedCharacterInfo> for CharacterInfo {
    fn from(info: &ParsedCharacterInfo) -> Self {
        Self {
            name: info.name.clone(),
            stats: info.stats,
            inventory_size: info.inventory_size,
            inventory: info.inventory.clone().unwrap_or_default(),
            avatar_items: info.avatar_items.clone().unwrap_or_default(),
            masteries: info.masteries.clone().unwrap_or_default(),
            skills: info.skills.clone().unwrap_or_default(),
            completed_quests: info.completed_quests.clone().unwrap_or_default(),
            active_quests: info.active_quests.clone(),
            collection: info
                .collection
                .as_ref()
                .map(|book| book.themes.clone())
                .unwrap_or_default(),
            job: info.job.clone(),
            extras: info.extras.clone(),
            body_state: info.state.as_ref().map(|s| s.body_state),
        }
    }
}

type Names = (
    &'static DisplayName,
    Option<&'static WornSuit>,
    Option<&'static CharacterInfo>,
);

/// The name that the others read over the player's head: in the suit of a job his alias. The
/// server goes by it wherever strangers meet, as in a party and in its chat, so there the player
/// finds himself by it.
#[derive(SystemParam)]
pub struct ShownName<'w, 's>(Query<'w, 's, Names, With<Player>>);

impl ShownName<'_, '_> {
    /// None while there is no player, as in the headless harness.
    pub fn get(&self) -> Option<&str> {
        let (name, suit, info) = self.0.single().ok()?;
        let job = suit.and(info).and_then(|info| info.job.as_ref());
        let alias = job.map(|job| job.job_name.as_str());
        Some(alias.filter(|alias| !alias.is_empty()).unwrap_or(&name.0))
    }
}

/// Server-authoritative movement speeds (game units per second) of an
/// in-world character, from its spawn/state block or a speed update (0x30D0).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MovementSpeed {
    pub walk: f32,
    pub run: f32,
    pub hwan: f32,
}

impl MovementSpeed {
    /// go-sro's defaults for a fresh character; used until the server tells us
    /// otherwise.
    pub const DEFAULT: Self = Self {
        walk: 16.0,
        run: 100.0,
        hwan: 100.0,
    };

    /// Speeds from a spawn/state block, falling back per-field to the defaults
    /// when the server sent zero or garbage.
    pub fn from_state(state: &EntityState) -> Self {
        let sane = |v: f32, fallback: f32| {
            if v.is_finite() && v > 0.0 {
                v
            } else {
                fallback
            }
        };
        Self {
            walk: sane(state.walk_speed, Self::DEFAULT.walk),
            run: sane(state.run_speed, Self::DEFAULT.run),
            hwan: sane(state.hwan_speed, Self::DEFAULT.hwan),
        }
    }

    /// Apply a speed update (0x30D0), keeping the old value where the server
    /// sent zero or garbage.
    pub fn apply_update(&mut self, walk: f32, run: f32) {
        let sane = |v: f32| (v.is_finite() && v > 0.0).then_some(v);
        if let Some(walk) = sane(walk) {
            self.walk = walk;
        }
        if let Some(run) = sane(run) {
            self.run = run;
        }
    }

    /// 0x3200, by the same rule.
    pub fn apply_action_speed(&mut self, hwan: f32) {
        if hwan.is_finite() && hwan > 0.0 {
            self.hwan = hwan;
        }
    }

    /// How many times as long as usual its blows and casts last: the third speed says it in
    /// percent [F OpenVSRO, e404152d5].
    pub fn action_lasts(&self) -> f32 {
        self.hwan / Self::DEFAULT.hwan
    }

    /// The speed movement currently happens at. SRO characters run by default;
    /// a walk/run toggle is a follow-up.
    pub fn current(&self) -> f32 {
        self.run
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use packets::agent::job::Job;

    /// The alias shows only while the suit is worn.
    #[test]
    fn the_suit_of_a_job_shows_the_alias() {
        let mut world = World::new();
        let job = JobInfo {
            job_name: "Fox".into(),
            job_type: 1,
            job_level: 1,
            job_exp: 0,
            job_contribution: 0,
            job_reward: 0,
        };
        let info = CharacterInfo {
            job: Some(job),
            ..default()
        };
        let player = world.spawn((Player, DisplayName("Ann".into()), info)).id();
        let shown = |world: &mut World| {
            let name = |name: ShownName| name.get().map(String::from);
            world.run_system_cached(name).expect("it runs")
        };
        assert_eq!(shown(&mut world).as_deref(), Some("Ann"));
        world.entity_mut(player).insert(WornSuit(Job::Trader));
        assert_eq!(shown(&mut world).as_deref(), Some("Fox"));
    }
}
