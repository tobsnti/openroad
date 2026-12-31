//! What is seen and heard at a companion as it comes: a pet that is called shines and rings
//! out, and a monster that was caught for a quest has a mark over its head from then on.

use bevy::prelude::*;
use packets::agent::pet::CosKind;
use rand::Rng;

use super::CosEntity;
use crate::assets::textdata::effectsound::SoundAddress;
use crate::commands::SkeletonBinding;
use crate::plugins::animation_sounds::WorldSound;
use crate::plugins::audio_events::pick_variant;
use crate::plugins::skills::status::spawn_buff_auras;
use crate::plugins::textdata::Tables;

/// Their rows in `skilleffect.txt`, as if they were skills [F OpenVSRO, e404152d5].
const CALLED: &str = "SYSTEM_PET_APPEAR";
const CAUGHT: &str = "SYSTEM_CAPTURE_MARK";

/// A pet that was put into the world just now, not one that comes into sight.
#[derive(Component)]
pub struct JustCalled;

/// As soon as the body has loaded, on which the effects are.
pub(super) fn show(
    bodies: Query<(Entity, &ChildOf), Added<SkeletonBinding>>,
    companions: Query<(&CosEntity, Has<JustCalled>)>,
    skeletons: Query<&SkeletonBinding>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut sounds: MessageWriter<WorldSound>,
    mut commands: Commands,
) {
    for (body, child_of) in &bodies {
        let companion = child_of.parent();
        let Ok((cos, just_called)) = companions.get(companion) else {
            continue;
        };
        if just_called {
            commands.entity(companion).try_remove::<JustCalled>();
            sounds.write_batch(ring(companion, &tables));
        }
        let codename = match cos.kind {
            CosKind::Captured => CAUGHT,
            _ if just_called => CALLED,
            _ => continue,
        };
        if let Some(rows) = tables.skill_effects.get(codename) {
            spawn_buff_auras(rows, body, &skeletons, &asset_server, &mut commands);
        }
    }
}

fn ring(emitter: Entity, tables: &Tables) -> Option<WorldSound> {
    let address = SoundAddress::new("UI", "SND_COS_SUMMON");
    let rows = tables.effect_sounds.sounds(&address);
    let row = pick_variant(rows, rand::rng().random::<f32>())?;
    Some(WorldSound {
        emitter,
        path: row.path.clone(),
        volume: row.gain(),
        varied: false,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::effectsound::EffectSoundTable;
    use crate::plugins::textdata::{ClientEffectSounds, ClientSkillEffects};

    const RING: &str = "\tUI\tSND_COS_SUMMON\t-\t-\t-\t-\t0\tskill\\\tring.wav\t60\tcall\t\r\n";

    fn tables() -> Tables {
        Tables {
            skill_effects: ClientSkillEffects::from_emissions(&[
                [CALLED, "ACT_S", "light.efp", "none"],
                [CAUGHT, "ACT_L", "mark.bsr", "*"],
            ]),
            effect_sounds: ClientEffectSounds::from_table(EffectSoundTable::parse(RING).unwrap()),
            ..default()
        }
    }

    /// One pet is called, one comes into sight, and so does a captive.
    #[test]
    fn a_pet_shines_and_rings_as_it_is_called_and_a_captive_is_marked() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_asset::<SroResource>()
            .insert_resource(tables())
            .add_message::<WorldSound>()
            .add_systems(Update, show);
        let world = app.world_mut();
        let pet = CosKind::GrowthPet;
        let companions = [pet, pet, CosKind::Captured].map(|kind| {
            let owner_uid = None;
            world.spawn(CosEntity { kind, owner_uid }).id()
        });
        world.entity_mut(companions[0]).insert(JustCalled);
        let bodies = companions.map(|companion| {
            let body = SkeletonBinding {
                bones: HashMap::new(),
                bind_poses: HashMap::new(),
            };
            world.spawn((body, ChildOf(companion))).id()
        });
        app.update();

        let world = app.world_mut();
        let shown = bodies.map(|body| {
            let effects = world.get::<Children>(body)?;
            let [effect] = effects[..] else {
                panic!("one effect each");
            };
            world.get::<Name>(effect).map(|name| name.to_string())
        });
        let effect = |file: &str| Some(format!("skill effect: {file}"));
        assert_eq!(shown, [effect("light.efp"), None, effect("mark.bsr")]);
        let mut sounds = world.resource_mut::<Messages<WorldSound>>();
        let rings: Vec<_> = sounds.drain().map(|sound| sound.emitter).collect();
        assert_eq!(rings, [companions[0]]);
        assert!(!world.entity(companions[0]).contains::<JustCalled>());
    }
}
