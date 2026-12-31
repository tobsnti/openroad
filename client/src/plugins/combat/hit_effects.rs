//! What a hit looks like at who is hit, from `skilleffect.txt` [F OpenVSRO, e404152d5].
//! Every hit shows the effect of the strongest skill that runs at who strikes: that of the
//! blow, of the power that lies on the weapon, or of the berserk. A skill that guards who
//! is hit shows its own instead. With either comes what the body gives off: blood, or bits
//! of stone, wood or ice.
//!
//! The hits the player has a part in always show. Of those of others the nearest do: how
//! the original keeps a large fight cheap is not known.

use std::cmp::Reverse;

use bevy::prelude::*;

use super::hit_sounds::Fighter;
use super::DamagePopup;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::player::Player;
use crate::plugins::skills::cast::spawn_impact_effect;
use crate::plugins::textdata::Tables;

/// So many hits of others show in a second. In a fight of hundreds ten times as many land,
/// and the blood of each is a hundred particles.
const MOST: f32 = 32.0;
/// A hit so far from the player shows only if hardly any other does.
const FAR: f32 = 1000.0;

/// How many hits of others may show right now.
pub(super) struct Room(f32);

impl Default for Room {
    fn default() -> Self {
        Self(MOST)
    }
}

impl Room {
    fn grow(&mut self, seconds: f32) {
        self.0 = (self.0 + MOST * seconds).min(MOST);
    }

    /// Whether a hit so far from the player shows. The farther it is, the more room it has
    /// to leave for nearer ones.
    fn takes(&mut self, distance: f32) -> bool {
        let leaves = (MOST - 1.0) * (distance / FAR).min(1.0);
        let takes = self.0 >= 1.0 + leaves;
        if takes {
            self.0 -= 1.0;
        }
        takes
    }
}

/// `coming` are the hits that have yet to land, each with the seconds until then.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_hits(
    time: Res<Time>,
    mut popups: MessageReader<DamagePopup>,
    fighters: Query<Fighter>,
    places: Query<&GlobalTransform>,
    players: Query<(Entity, &GlobalTransform), With<Player>>,
    selected: Res<SelectedEntity>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut coming: Local<Vec<(f32, DamagePopup)>>,
    mut room: Local<Room>,
    mut commands: Commands,
) {
    room.grow(time.delta_secs());
    let player = players.single().ok();
    coming.extend(popups.read().map(|popup| (popup.delay, popup.clone())));
    coming.retain_mut(|(left, popup)| {
        *left -= time.delta_secs();
        if *left > 0.0 {
            return true;
        }
        let Some(shown) = shown(popup, &fighters, &places, &tables) else {
            return false;
        };
        let shows = player.is_none_or(|(player, place)| {
            has_part_in(popup, player, selected.0)
                || room.takes(place.translation().distance(shown.at))
        });
        if shows {
            for efp in shown.efps {
                spawn_impact_effect(
                    &mut commands,
                    &asset_server,
                    efp,
                    shown.looks,
                    shown.at,
                    0.0,
                );
            }
        }
        false
    });
}

/// Whether the player strikes, is hit, or has `selected` who is hit.
fn has_part_in(popup: &DamagePopup, player: Entity, selected: Option<Entity>) -> bool {
    let strikes = popup.blow.is_some_and(|blow| blow.attacker == player);
    strikes || popup.anchor == player || selected == Some(popup.anchor)
}

/// What a hit shows, turned like who strikes.
#[derive(Debug, PartialEq)]
struct Shown<'a> {
    efps: Vec<&'a str>,
    looks: Quat,
    at: Vec3,
}

/// `None` where neither the blow nor a guard shows anything, or who strikes or is hit has
/// gone.
fn shown<'a>(
    popup: &DamagePopup,
    fighters: &Query<Fighter>,
    places: &Query<&GlobalTransform>,
    tables: &'a Tables,
) -> Option<Shown<'a>> {
    let blow = popup.blow?;
    let attacker = fighters.get(blow.attacker).ok()?;
    let victim = fighters.get(popup.anchor).ok()?;
    let body = victim.effects(tables)?;

    let running = victim.running();
    let guards = running.filter_map(|skill| {
        let aniset = &tables.skill_effects.get(skill)?.aniset;
        Some((aniset.priority, aniset.defense_efp.as_deref()?))
    });
    // The first of the strongest.
    let guard = guards.min_by_key(|(priority, _)| Reverse(*priority));
    let guard = guard.map(|(_, efp)| efp);
    let strike = || {
        let own = tables.skill_data.look(blow.skill)?;
        let skill = attacker.strikes_with(own, tables);
        let aniset = &tables.skill_effects.get(skill)?.aniset;
        aniset.damage_efp.as_deref()
    };
    let mut efps = vec![guard.or_else(strike)?];
    // A guard that takes the whole hit spares the body.
    if guard.is_none() || !popup.blocked {
        efps.extend(body.hit_efp.as_deref());
    }

    let striker = places.get(blow.attacker).ok()?;
    let feet = places.get(popup.anchor).ok()?.translation();
    let at = feet + body.hit_from(striker.translation() - feet);
    let looks = striker.rotation();
    Some(Shown { efps, looks, at })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::asset::AssetPlugin;
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::prelude::BODY_STATE_BERSERK;

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::skilldata::SkillData;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::plugins::combat::hit_sounds::tests::{hit, line, runs, SMASH};
    use crate::plugins::effects::spawn::DelayedEffect;
    use crate::plugins::net::entities::{BodyState, CharacterRef};
    use crate::plugins::skills::berserk;
    use crate::plugins::textdata::{ClientCharacterData, ClientSkillData, ClientSkillEffects};

    const GOLEM: u32 = 1950;

    fn tables() -> Tables {
        let golem = line(105, &[(1, "1950"), (2, "GOLEM")]);
        let smash = line(118, &[(1, "3"), (3, "SMASH_A_01"), (5, "SMASH_A")]);
        let body = |name, place, gives| line(16, &[(0, name), (8, place), (9, gives)]);
        let skill = |name, priority, guard, strike| {
            let cells = [(0, "1"), (2, name), (3, priority)];
            line(27, &[&cells[..], &[(13, guard), (14, strike)]].concat())
        };
        let effects = [
            "#section\tcharacterInfo".to_string(),
            body("CHAR_CH_MAN_ADVENTURER", "0,13,-2", "hit_2_redblood"),
            body("GOLEM", "0,20,-5", "hit_2_stone"),
            "#section\tskillaniset2".to_string(),
            skill("SMASH_A", "0", "none", "smash.efp"),
            skill("POWER_A", "2", "none", "power.efp"),
            skill(berserk::CODENAME, "10", "none", "berserk.efp"),
            skill("WALL_A", "0", "wall.efp", "none"),
        ];
        Tables {
            skill_data: ClientSkillData::from_data(SkillData::parse_shard(&smash).unwrap()),
            skill_effects: ClientSkillEffects::from_table(
                parse_skilleffect(&effects.join("\n")).unwrap(),
            ),
            character_data: ClientCharacterData::from_table(
                CharacterData::parse_shard(&golem).unwrap(),
            ),
            ..default()
        }
    }

    /// Two who fight ten units apart: a player, and a golem east of it.
    fn fight(world: &mut World) -> [Entity; 2] {
        world.insert_resource(tables());
        let player = world.spawn(GlobalTransform::default()).id();
        let golem = (
            CharacterRef(GOLEM),
            GlobalTransform::from_xyz(10.0, 0.0, 0.0),
        );
        [player, world.spawn(golem).id()]
    }

    fn shows(world: &mut World, popup: DamagePopup) -> (Vec<String>, Vec3) {
        let system = move |fighters: Query<Fighter>,
                           places: Query<&GlobalTransform>,
                           tables: Res<Tables>| {
            let shown = shown(&popup, &fighters, &places, &tables).expect("the blow has one");
            let efps = shown.efps.into_iter().map(str::to_string);
            (Vec::from_iter(efps), shown.at)
        };
        world.run_system_once(system).unwrap()
    }

    #[test]
    fn a_hit_shows_what_strikes_and_what_the_body_gives_off() {
        let mut world = World::new();
        let [player, golem] = fight(&mut world);
        let stone = "hiteffect/hit_2_stone.efp";
        let (efps, at) = shows(&mut world, hit(player, SMASH, golem));
        assert_eq!(efps, ["smash.efp", stone]);
        // Five units before its middle.
        assert_eq!(at, Vec3::new(5.0, 20.0, 0.0));
        world.entity_mut(player).insert(runs("POWER_A"));
        let (efps, _) = shows(&mut world, hit(player, SMASH, golem));
        assert_eq!(efps, ["power.efp", stone]);
        let berserk = BodyState(BODY_STATE_BERSERK);
        world.entity_mut(player).insert(berserk);
        let (efps, _) = shows(&mut world, hit(player, SMASH, golem));
        assert_eq!(efps, ["berserk.efp", stone]);
    }

    #[test]
    fn a_guard_shows_instead_of_the_blow_and_can_spare_the_body() {
        let mut world = World::new();
        let [player, golem] = fight(&mut world);
        let blood = "hiteffect/hit_2_redblood.efp";
        let blow = hit(golem, SMASH, player);
        let blocked = DamagePopup {
            blocked: true,
            ..blow.clone()
        };
        assert_eq!(shows(&mut world, blocked.clone()).0, ["smash.efp", blood]);
        world.entity_mut(player).insert(runs("WALL_A"));
        assert_eq!(shows(&mut world, blow).0, ["wall.efp", blood]);
        assert_eq!(shows(&mut world, blocked).0, ["wall.efp"]);
    }

    /// A world that shows hits.
    fn arena() -> App {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_resource::<Time>()
            .init_resource::<SelectedEntity>()
            .add_message::<DamagePopup>()
            .add_systems(Update, show_hits);
        app
    }

    /// How many effects there are after so many seconds more.
    fn effects_after(app: &mut App, seconds: f32) -> usize {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(seconds));
        app.update();
        let mut effects = app.world_mut().query::<&DelayedEffect>();
        effects.iter(app.world()).count()
    }

    #[test]
    fn a_hit_shows_once_it_lands() {
        let mut app = arena();
        let [player, golem] = fight(app.world_mut());
        app.world_mut().write_message(DamagePopup {
            delay: 0.3,
            ..hit(player, SMASH, golem)
        });
        assert_eq!(effects_after(&mut app, 0.2), 0);
        assert_eq!(effects_after(&mut app, 0.2), 2);
        assert_eq!(effects_after(&mut app, 0.2), 2);
    }

    #[test]
    fn the_hits_the_player_has_a_part_in_always_show() {
        let mut app = arena();
        let [player, golem] = fight(app.world_mut());
        app.world_mut().entity_mut(player).insert(Player);
        let other = app.world_mut().spawn(GlobalTransform::default()).id();
        let new_effects = |app: &mut App, hits: Vec<DamagePopup>| {
            let before = effects_after(app, 0.0);
            app.world_mut().write_message_batch(hits);
            effects_after(app, 0.0) - before
        };
        // More than there is room for.
        let others = new_effects(&mut app, vec![hit(other, SMASH, golem); 40]);
        assert!((2..=2 * MOST as usize).contains(&others));
        let of_another = vec![hit(other, SMASH, golem)];
        assert_eq!(new_effects(&mut app, of_another.clone()), 0);
        assert_eq!(new_effects(&mut app, vec![hit(player, SMASH, golem)]), 2);
        assert_eq!(new_effects(&mut app, vec![hit(golem, SMASH, player)]), 2);
        app.world_mut().resource_mut::<SelectedEntity>().0 = Some(golem);
        assert_eq!(new_effects(&mut app, of_another), 2);
    }

    #[test]
    fn of_the_hits_of_others_the_nearest_show() {
        let (mut room, mut near, mut far) = (Room::default(), 0, 0);
        // Ten seconds, in each of which 15 near hits land and 240 far ones.
        for frame in 0..600 {
            room.grow(1.0 / 60.0);
            far += (0..4).filter(|_| room.takes(800.0)).count();
            near += usize::from(frame % 4 == 0 && room.takes(100.0));
        }
        assert_eq!(near, 150);
        // What the near ones leave, and a few more at the start.
        assert!((170..180).contains(&far), "{far}");
    }
}
