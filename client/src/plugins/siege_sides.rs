//! On whose side a guild is in the war for the fortress that the player stands in. By it goes
//! whom the player fights there, and whom it can leave out of sight.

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
    /// It defends what the player's guild attacks.
    Defender,
    /// It attacks, whichever the player's guild does.
    Attacker,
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
        let own = self.roster.data.as_ref().filter(|_| self.war.on)?.guild_id;
        let guild = self.guilds.get(who).ok()?.0;
        let region = self.place.get()?.region;
        self.tables.fortress_places.fortress_at(region)?;
        let mut union = self.roster.union.iter().flat_map(|union| &union.guilds);
        Some(
            match [own, guild].map(|guild| self.war.is_defended_by(guild)) {
                [true, true] => Side::Friend,
                [false, true] => Side::Defender,
                [false, false] if own == guild || union.any(|ally| ally.guild_id == guild) => {
                    Side::Friend
                }
                _ => Side::Attacker,
            },
        )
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
        let [friend, defender, attacker] = [Side::Friend, Side::Defender, Side::Attacker].map(Some);
        go_to_war(&mut world, &[3]);
        assert_eq!(sides(&mut world), [friend, friend, defender, attacker]);
        go_to_war(&mut world, &[OWN, 3]);
        assert_eq!(sides(&mut world), [friend, attacker, friend, attacker]);
        go_to_war(&mut world, &[OWN, ALLY]);
        assert_eq!(sides(&mut world), [friend, friend, attacker, attacker]);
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
