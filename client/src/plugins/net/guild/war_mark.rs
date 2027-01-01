//! The mark over the head of each player whose guild is at war, and of each who wants to help
//! others ([`NameFlags::helper`]). Everybody sees it [F OpenVSRO, e404152d5].
//!
//! A player has one mark at most: the war comes before the help, and a cape glows in the place of
//! either.
//!
//! Who comes into view brings the war in its record (`scenes/game_scene.rs`), and who joins a guild
//! in 0x30FF ([`super::on_entity_guild`]). 0x30EF tells that the first war of a guild in view
//! begins, or that its last one ends. The wars of the player's own are in the [`GuildRoster`].

use bevy::prelude::*;

use packets::agent::guild_war::GuildRelationUpdate;

use super::{GuildNumber, GuildRoster};
use crate::assets::textdata::skilleffect::EffectPhase;
use crate::commands::SkeletonBinding;
use crate::plugins::capes::WornCape;
use crate::plugins::foes::WornSuit;
use crate::plugins::net::name_flags::NameFlags;
use crate::plugins::player::Player;
use crate::plugins::siege_sides::SiegeSides;
use crate::plugins::skills::status::spawn_buff_phase;
use crate::plugins::textdata::Tables;

/// The rows of the marks in `skilleffect.txt`, as if they were skills.
const WAR: &str = "SYSTEM_GUILD_WAR_MARK";
const HELP: &str = "SYSTEM_HELPERMARK";

/// A player in view whose guild fights another.
#[derive(Component, Debug, PartialEq)]
pub struct GuildAtWar;

/// Puts a player on the war footing of its guild, or takes it off. The byte is 0 for a guild
/// at war, but also for who has none.
pub fn set(player: &mut EntityCommands, guild_id: u32, at_peace: u8) {
    if guild_id != 0 && at_peace == 0 {
        player.try_insert(GuildAtWar);
    } else {
        player.try_remove::<GuildAtWar>();
    }
}

/// 0x30EF.
pub(super) fn on_state(
    mut states: MessageReader<GuildRelationUpdate>,
    players: Query<(Entity, &GuildNumber)>,
    mut commands: Commands,
) {
    for state in states.read() {
        let of_guild = players.iter().filter(|(_, of)| of.0 == state.guild_id);
        for (player, _) in of_guild {
            set(&mut commands.entity(player), state.guild_id, state.at_peace);
        }
    }
}

/// Which mark a player has, and what is seen of it.
#[derive(Component)]
pub(super) struct HeadMark(&'static str, Vec<Entity>);

type Candidate<'a> = (
    Entity,
    Has<GuildAtWar>,
    Has<Player>,
    Has<WornCape>,
    Has<WornSuit>,
    Option<&'a NameFlags>,
    Option<&'a HeadMark>,
);
type MayHaveMark = Or<(
    With<GuildAtWar>,
    With<Player>,
    With<NameFlags>,
    With<HeadMark>,
)>;

/// The suit of a job hides the guild. Nobody has the mark of a war for a player who is in a
/// fortress that is fought for: there the dress tells the sides.
#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    players: Query<Candidate, MayHaveMark>,
    roster: Res<GuildRoster>,
    sides: SiegeSides,
    tables: Res<Tables>,
    skeletons: Query<&SkeletonBinding>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let in_siege = sides.is_in_war();
    for (player, at_war, is_own, in_cape, in_suit, flags, mark) in &players {
        let at_war = at_war || is_own && !roster.wars.is_empty();
        let helps = flags.is_some_and(|flags| flags.helper());
        let wanted = if in_cape {
            None
        } else if at_war && !in_siege && !in_suit {
            Some(WAR)
        } else {
            helps.then_some(HELP)
        };
        if wanted == mark.map(|mark| mark.0) {
            continue;
        }
        for &effect in mark.iter().flat_map(|mark| &mark.1) {
            commands.entity(effect).try_despawn();
        }
        let rows = wanted.and_then(|mark| Some((mark, tables.skill_effects.get(mark)?)));
        let Some((wanted, rows)) = rows else {
            commands.entity(player).try_remove::<HeadMark>();
            continue;
        };
        let effects = spawn_buff_phase(
            rows,
            EffectPhase::ActL,
            player,
            &skeletons,
            &asset_server,
            &mut commands,
        );
        let mark = HeadMark(wanted, effects);
        commands.entity(player).try_insert(mark);
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;
    use packets::agent::cape::Cape;
    use packets::agent::job::Job;
    use packets::agent::prelude::NAME_FLAG_HELPER;

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::plugins::net::guild::war::War;
    use crate::plugins::siege_sides::tests::{at_peace, go_to_war};
    use crate::plugins::textdata::ClientSkillEffects;

    const GUILD: u32 = 5;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<SroResource>()
            .insert_resource(Tables {
                skill_effects: ClientSkillEffects::from_emissions(&[
                    [WAR, "ACT_L", "war.bsr", "*"],
                    [HELP, "ACT_L", "help.bsr", "*"],
                ]),
                ..default()
            })
            .add_message::<GuildRelationUpdate>()
            .add_systems(Update, (on_state, show).chain());
        at_peace(&mut app);
        app
    }

    /// Who of `players` has a mark over its head after a frame.
    fn marked<const N: usize>(app: &mut App, players: [Entity; N]) -> [bool; N] {
        app.update();
        let hung = |player| app.world().get::<Children>(player).map_or(0, |on| on.len());
        players.map(|player| hung(player) == 1)
    }

    #[test]
    fn a_guild_is_marked_as_long_as_it_is_at_war() {
        let mut app = app();
        let world = app.world_mut();
        let players = [GUILD, GUILD, 6].map(|guild| world.spawn(GuildNumber(guild)).id());
        for (state, expected) in [(0, [true, true, false]), (1, [false; 3])] {
            app.world_mut().write_message(GuildRelationUpdate {
                at_peace: state,
                guild_id: GUILD,
            });
            assert_eq!(marked(&mut app, players), expected);
            assert_eq!(marked(&mut app, players), expected);
        }
    }

    /// Its own wars mark the player, but neither in a cape nor in the suit of a job.
    #[test]
    fn a_cape_and_a_suit_hide_the_mark() {
        let mut app = app();
        let own = app.world_mut().spawn(Player).id();
        assert_eq!(marked(&mut app, [own]), [false]);
        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        roster.wars.insert(1, War::default());
        assert_eq!(marked(&mut app, [own]), [true]);
        app.world_mut().entity_mut(own).insert(WornCape(Cape::Red));
        assert_eq!(marked(&mut app, [own]), [false]);
        app.world_mut().entity_mut(own).remove::<WornCape>();
        assert_eq!(marked(&mut app, [own]), [true]);
        app.world_mut().entity_mut(own).insert(WornSuit(Job::Thief));
        assert_eq!(marked(&mut app, [own]), [false]);
    }

    #[test]
    fn nobody_is_marked_where_a_fortress_is_fought_for() {
        let mut app = app();
        let other = app.world_mut().spawn(GuildAtWar).id();
        assert_eq!(marked(&mut app, [other]), [true]);
        go_to_war(app.world_mut(), &[]);
        assert_eq!(marked(&mut app, [other]), [false]);
    }

    /// The mark of a helper stays in the suit of a job, but gives way to a war and to a cape.
    #[test]
    fn a_helper_is_marked() {
        let mut app = app();
        let helper = app.world_mut().spawn(NameFlags(NAME_FLAG_HELPER)).id();
        let mark = |app: &mut App| {
            let [is_marked] = marked(app, [helper]);
            let mark = app.world().get::<HeadMark>(helper).map(|mark| mark.0);
            assert_eq!(mark.is_some(), is_marked);
            mark
        };
        assert_eq!(mark(&mut app), Some(HELP));
        app.world_mut().entity_mut(helper).insert(GuildAtWar);
        assert_eq!(mark(&mut app), Some(WAR));
        app.world_mut()
            .entity_mut(helper)
            .insert(WornSuit(Job::Thief));
        assert_eq!(mark(&mut app), Some(HELP));
        app.world_mut()
            .entity_mut(helper)
            .insert(WornCape(Cape::Red));
        assert_eq!(mark(&mut app), None);
        app.world_mut().entity_mut(helper).remove::<WornCape>();
        assert_eq!(mark(&mut app), Some(HELP));
        app.world_mut().entity_mut(helper).insert(NameFlags(0));
        assert_eq!(mark(&mut app), None);
    }

    /// The record of who has no guild is all zeros.
    #[test]
    fn who_has_no_guild_is_at_peace() {
        let mut world = World::new();
        let who = world.spawn_empty().id();
        for (guild, at_peace, expected) in [(GUILD, 0, true), (GUILD, 1, false), (0, 0, false)] {
            set(&mut world.commands().entity(who), guild, at_peace);
            world.flush();
            assert_eq!(world.get::<GuildAtWar>(who).is_some(), expected);
        }
    }
}
