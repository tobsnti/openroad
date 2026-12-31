//! On whose side a guild is in the war for the fortress that the player stands in. By it goes
//! whom the player fights there, whom it can leave out of sight, and what everybody wears.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::net::guild::{GuildNumber, GuildRoster};
use super::net::siege::FortressWar;
use super::player_place::PlayerPlace;
use super::textdata::Tables;

/// What a guild is to the player's [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Both defend the fortress, or both attack it and are one guild or of one union.
    Friend,
    /// Both attack it, but are of no union.
    Rival,
    /// One defends it, and the other attacks it.
    Enemy,
}

#[derive(SystemParam)]
pub struct SiegeSides<'w, 's> {
    war: Res<'w, FortressWar>,
    roster: Res<'w, GuildRoster>,
    tables: Res<'w, Tables>,
    place: PlayerPlace<'w, 's>,
    guilds: Query<'w, 's, &'static GuildNumber>,
}

impl SiegeSides<'_, '_> {
    /// `None` where no war is, and if one of the two has no guild.
    pub fn of(&self, who: Entity) -> Option<Side> {
        let own = self.roster.data.as_ref().filter(|_| self.is_in_war())?;
        let own = own.guild_id;
        let guild = self.guilds.get(who).ok()?.0;
        let mut union = self.roster.union.iter().flat_map(|union| &union.guilds);
        Some(
            match [own, guild].map(|guild| self.war.is_defended_by(guild)) {
                [true, true] => Side::Friend,
                [false, false] if own == guild || union.any(|ally| ally.guild_id == guild) => {
                    Side::Friend
                }
                [false, false] => Side::Rival,
                _ => Side::Enemy,
            },
        )
    }

    /// The dress that a character has on, by its material set. In the war everybody in the
    /// fortress wears one [F OpenVSRO, e404152d5]: an enemy the red one, a rival the blue one,
    /// and whoever is neither the green one. `None` where no war is.
    pub fn dress(&self, who: Entity) -> Option<u32> {
        self.is_in_war().then(|| match self.of(who) {
            Some(Side::Enemy) => 3,
            Some(Side::Rival) if self.war.is_defended() => 4,
            _ => 0,
        })
    }

    /// Whether the player is in a fortress while the war is on.
    pub fn is_in_war(&self) -> bool {
        let place = self.place.get().filter(|_| self.war.on);
        let fortresses = &self.tables.fortress_places;
        place.is_some_and(|place| fortresses.fortress_at(place.region).is_some())
    }
}

#[cfg(test)]
pub mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::guild::GuildData;
    use packets::agent::guild_union::UnionData;

    use super::*;
    use crate::assets::textdata::siegeplaces::FortressPlaces;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::minimap::MinimapDungeonContext;
    use crate::plugins::net::guild::union::tests::guild;
    use crate::plugins::net::party::PartyRoster;
    use crate::plugins::world_origin::WorldOrigin;

    const FORTRESS: u16 = 24_937;

    /// The guild that the player is of.
    pub const OWN: u32 = 1;
    /// One of its union.
    pub const ALLY: u32 = 2;

    /// What tells the sides and the foes, and nobody is at war or in a party.
    pub fn at_peace(app: &mut App) {
        app.init_resource::<GuildRoster>()
            .init_resource::<PartyRoster>()
            .init_resource::<FortressWar>()
            .init_resource::<Tables>()
            .init_resource::<WorldOrigin>();
    }

    /// The player is in a fortress that these guilds defend, and war is on for it.
    pub fn go_to_war(world: &mut World, defenders: &[u32]) {
        let mut roster = GuildRoster::default();
        roster.data = Some(GuildData {
            guild_id: OWN,
            ..record()
        });
        roster.union = Some(UnionData {
            union_id: 9,
            crest: 0,
            master_guild: ALLY,
            guilds: vec![guild(OWN, "Own", 2), guild(ALLY, "Ally", 2)],
        });
        let mut war = FortressWar::default().with_defenders(defenders);
        war.on = true;
        world.insert_resource(roster);
        world.insert_resource(war);
        world.insert_resource(WorldOrigin::default());
        world.insert_resource(MinimapDungeonContext {
            region_id: FORTRESS,
            floor: String::new(),
            group: None,
            floor_number: None,
        });
        world.get_resource_or_init::<Tables>().fortress_places =
            FortressPlaces::default().with_region(FORTRESS, 6);
    }

    fn side(world: &mut World, guild: u32) -> Option<Side> {
        let who = world.spawn(GuildNumber(guild)).id();
        let of = move |sides: SiegeSides| sides.of(who);
        world.run_system_once(of).unwrap()
    }

    #[test]
    fn a_guild_is_friend_or_foe_by_who_defends_the_fortress() {
        let mut world = World::new();
        let sides = |world: &mut World| [OWN, ALLY, 3, 4].map(|guild| side(world, guild));
        let [friend, rival, enemy] = [Side::Friend, Side::Rival, Side::Enemy].map(Some);
        go_to_war(&mut world, &[3]);
        assert_eq!(sides(&mut world), [friend, friend, enemy, rival]);
        go_to_war(&mut world, &[OWN, 3]);
        assert_eq!(sides(&mut world), [friend, enemy, friend, enemy]);
        go_to_war(&mut world, &[OWN, ALLY]);
        assert_eq!(sides(&mut world), [friend, friend, enemy, enemy]);
    }

    /// Who has no guild is green, and so are all while no guild defends the fortress.
    #[test]
    fn everybody_in_the_war_wears_the_dress_of_a_side() {
        let mut world = World::new();
        let mut worn = |defenders: Option<&[u32]>| {
            go_to_war(&mut world, defenders.unwrap_or_default());
            world.resource_mut::<FortressWar>().on = defenders.is_some();
            [Some(ALLY), Some(3), Some(4), None].map(|guild| {
                let who = world.spawn_empty().id();
                if let Some(guild) = guild {
                    world.entity_mut(who).insert(GuildNumber(guild));
                }
                let dress = move |sides: SiegeSides| sides.dress(who);
                world.run_system_once(dress).unwrap()
            })
        };
        assert_eq!(worn(Some(&[3])), [0, 3, 4, 0].map(Some));
        assert_eq!(worn(Some(&[])), [Some(0); 4]);
        assert_eq!(worn(None), [None; 4]);
    }

    #[test]
    fn there_are_sides_only_in_the_war_and_for_a_guild() {
        let mut world = World::new();
        go_to_war(&mut world, &[3]);
        let stray = world.spawn_empty().id();
        let of = move |sides: SiegeSides| sides.of(stray);
        assert_eq!(world.run_system_once(of).unwrap(), None);

        world.resource_mut::<MinimapDungeonContext>().region_id = 1;
        assert_eq!(side(&mut world, 3), None);
        go_to_war(&mut world, &[3]);
        world.resource_mut::<FortressWar>().on = false;
        assert_eq!(side(&mut world, 3), None);
        go_to_war(&mut world, &[3]);
        world.resource_mut::<GuildRoster>().data = None;
        assert_eq!(side(&mut world, 3), None);
    }
}
