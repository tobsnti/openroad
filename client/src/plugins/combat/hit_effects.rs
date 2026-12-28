//! What a hit looks like at who is hit, from `skilleffect.txt` [F OpenVSRO, e404152d5].
//! Every hit shows the effect of the strongest skill that runs at who strikes: that of the
//! blow, of the power that lies on the weapon, or of the berserk. A skill that guards who
//! is hit shows its own instead. With either comes what the body gives off: blood, or bits
//! of stone, wood or ice.

use std::cmp::Reverse;

use bevy::prelude::*;

use super::hit_sounds::Fighter;
use super::DamagePopup;
use crate::plugins::skills::cast::spawn_impact_effect;
use crate::plugins::textdata::Tables;

/// `coming` are the hits that have yet to land, each with the seconds until then.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_hits(
    time: Res<Time>,
    mut popups: MessageReader<DamagePopup>,
    fighters: Query<Fighter>,
    places: Query<&GlobalTransform>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut coming: Local<Vec<(f32, DamagePopup)>>,
    mut commands: Commands,
) {
    coming.extend(popups.read().map(|popup| (popup.delay, popup.clone())));
    coming.retain_mut(|(left, popup)| {
        *left -= time.delta_secs();
        if *left > 0.0 {
            return true;
        }
        if let Some(shown) = shown(popup, &fighters, &places, &tables) {
            for efp in shown.efps {
                spawn_impact_effect(&mut commands, &asset_server, efp, shown.from, shown.at, 0.0);
            }
        }
        false
    });
}

/// What a hit shows, turned as if it came `from` who strikes.
#[derive(Debug, PartialEq)]
struct Shown<'a> {
    efps: Vec<&'a str>,
    from: Vec3,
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

    let from = places.get(blow.attacker).ok()?.translation();
    let feet = places.get(popup.anchor).ok()?.translation();
    let towards = (from - feet).normalize_or_zero();
    let at = feet + towards * body.hit_reach + Vec3::Y * body.hit_height;
    Some(Shown { efps, from, at })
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

    #[test]
    fn a_hit_shows_once_it_lands() {
        let mut app = App::new();
        let [player, golem] = fight(app.world_mut());
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_resource::<Time>()
            .add_message::<DamagePopup>()
            .add_systems(Update, show_hits);
        app.world_mut().write_message(DamagePopup {
            delay: 0.3,
            ..hit(player, SMASH, golem)
        });
        let mut effects_after = |secs| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(secs));
            app.update();
            let mut effects = app.world_mut().query::<&DelayedEffect>();
            effects.iter(app.world()).count()
        };
        assert_eq!(effects_after(0.2), 0);
        assert_eq!(effects_after(0.2), 2);
        assert_eq!(effects_after(0.2), 2);
    }
}
