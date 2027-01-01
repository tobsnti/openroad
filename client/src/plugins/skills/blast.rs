//! What is seen when the trap of a wizard or the bomb of a warlock goes off, and at each turn of
//! an aura that strikes (0xB0BC).
//!
//! The trap is gone in the same frame. So the burst is on whom it hit, on the first of them that
//! the client knows. That of an aura is on who has it [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::prelude::SkillEvent;

use super::ground::SkillObject;
use super::status::spawn_buff_phase;
use crate::assets::textdata::skilleffect::EffectPhase;
use crate::commands::SkeletonBinding;
use crate::plugins::camera::shake::shake_in;
use crate::plugins::net::entities::{NetworkEntities, RemoteEntity};
use crate::plugins::textdata::Tables;

/// The bombs of all skills go off like this one [F OpenVSRO, e404152d5].
const BOMB: &str = "SKILL_EU_WARLOCK_BLOODA_EXPLOSION_A";

/// Runs before what the server takes from the view goes.
pub(super) fn show_blasts(
    mut told: MessageReader<SkillEvent>,
    net: Res<NetworkEntities>,
    traps: Query<&SkillObject>,
    others: Query<&RemoteEntity>,
    children: Query<&Children>,
    skeletons: Query<&SkeletonBinding>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for told in told.read() {
        let (skill, struck) = match told {
            SkillEvent::Object { object, damage } => {
                let trap = net.get(*object).and_then(|it| traps.get(it).ok());
                let mut struck = damage.entities.iter().filter_map(|hit| net.get(hit.target));
                (
                    trap.and_then(|trap| tables.skill_data.look(trap.0)),
                    struck.next(),
                )
            }
            SkillEvent::Explosion { target, .. } => (Some(BOMB), net.get(*target)),
            SkillEvent::Pulse {
                source,
                ref_skill_id,
                ..
            } => (tables.skill_data.look(*ref_skill_id), net.get(*source)),
            _ => continue,
        };
        let rows = skill.and_then(|skill| tables.skill_effects.get(skill));
        let Some((rows, struck)) = rows.zip(struck) else {
            continue;
        };
        let phase = match told {
            SkillEvent::Pulse { .. } if rows.keyed => EffectPhase::Shot,
            _ => EffectPhase::Return,
        };
        let mut parts = children.get(struck).into_iter().flatten();
        let body = parts.find(|part| skeletons.contains(**part));
        let body = *body.unwrap_or(&struck);
        spawn_buff_phase(rows, phase, body, &skeletons, &asset_server, &mut commands);
        // What another player takes does not shake the view.
        if others.get(struck) != Ok(&RemoteEntity::Player) {
            for shake in rows.shakes.iter().filter(|shake| shake.phase == phase) {
                shake_in(0.0, body, shake.shake, &mut commands);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;
    use packets::agent::prelude::{DamageContent, PerEntityDamage};

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::assets::textdata::test_row;
    use crate::plugins::combat::hit_sounds::tests::line;
    use crate::plugins::effects::spawn::DelayedEffect;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects};

    /// The app with the skills 1, 2 and so on, called `names`, and `sheet`.
    fn app(names: &[&str], sheet: ClientSkillEffects) -> App {
        let row = |(at, name): (usize, &&str)| {
            let mut columns = vec!["0".to_string(); 119];
            (columns[1], columns[5]) = ((at + 1).to_string(), name.to_string());
            (at as i32 + 1, test_row(columns))
        };
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_resource::<NetworkEntities>()
            .insert_resource(Tables {
                skill_data: ClientSkillData::from_rows(names.iter().enumerate().map(row)),
                skill_effects: sheet,
                ..default()
            })
            .add_message::<SkillEvent>()
            .add_systems(Update, show_blasts);
        app
    }

    /// What is seen, and on whom.
    fn bursts(app: &mut App) -> Vec<(String, Entity)> {
        let world = app.world_mut();
        let mut bursts = world.query::<(&DelayedEffect, &ChildOf)>();
        let bursts = bursts.iter(world).map(|(effect, on)| {
            let file = effect.handle.path().unwrap().to_string();
            (file, on.parent())
        });
        bursts.collect()
    }

    /// The client does not know the first whom the trap hits.
    #[test]
    fn a_trap_and_a_bomb_go_off_on_whom_they_hit() {
        let emissions = [
            ["TRAP", "SHOT", "laid.efp", "none"],
            ["TRAP", "S_RETURN", "trap.efp", "none"],
            [BOMB, "S_RETURN", "bomb.efp", "none"],
        ];
        let mut app = app(&["TRAP"], ClientSkillEffects::from_emissions(&emissions));
        let world = app.world_mut();
        world.spawn((NetworkId(9), SkillObject(1)));
        let [near, bearer] = [6, 7].map(|uid| world.spawn(NetworkId(uid)).id());
        let hit = |target| PerEntityDamage {
            target,
            hits: vec![],
        };
        let damage = DamageContent {
            instance_count: 0,
            entities: vec![hit(5), hit(6), hit(7)],
        };
        world.write_message(SkillEvent::Object { object: 9, damage });
        world.write_message(SkillEvent::Explosion {
            killing_blow: false,
            target: 7,
            damage: 60,
        });
        app.update();
        let expected = [("trap", near), ("bomb", bearer)];
        let expected = expected.map(|(file, on)| (format!("particles://{file}.efp"), on));
        assert_eq!(bursts(&mut app), expected);
    }

    /// A tower shoots at each turn, and the armour of a warlock bursts. A curse, whose shot was
    /// seen as it was cast, only hurts.
    #[test]
    fn the_turn_of_an_aura_shows_on_who_has_it() {
        let rows = [
            ("TOWER", "SHOT", "TRUE", "shoots.efp"),
            ("ARMOUR", "SHOT", "FALSE", "cast.efp"),
            ("ARMOUR", "S_RETURN", "FALSE", "bursts.efp"),
            ("CURSE", "SHOT", "FALSE", "cast.efp"),
        ];
        let rows = rows.map(|(skill, phase, keyed, file)| {
            line(28, &[(1, skill), (2, phase), (4, keyed), (18, file)])
        });
        let sheet = format!("#section\tskilleffectset\n{}", rows.join("\n"));
        let sheet = ClientSkillEffects::from_table(parse_skilleffect(&sheet).unwrap());
        let mut app = app(&["TOWER", "ARMOUR", "CURSE"], sheet);
        let world = app.world_mut();
        let [tower, warlock, _] = [1, 2, 3].map(|uid| {
            world.write_message(SkillEvent::Pulse {
                source: uid,
                ref_skill_id: uid,
                damage: DamageContent {
                    instance_count: 0,
                    entities: vec![],
                },
            });
            world.spawn(NetworkId(uid)).id()
        });
        app.update();
        let shown = bursts(&mut app);
        let files = shown.iter().map(|(file, on)| {
            let name = file.rsplit(['/', '\\']).next();
            (name.unwrap(), *on)
        });
        let expected = [("shoots.efp", tower), ("bursts.efp", warlock)];
        assert_eq!(Vec::from_iter(files), expected);
    }
}
