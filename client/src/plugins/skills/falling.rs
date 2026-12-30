//! What a skill lets fall on its target, as the icicles of Snow Storm and the rocks of
//! Tahomet [F OpenVSRO, e404152d5: CIDecoSkill, CIDecoMoveObj].

use std::f32::consts::{FRAC_PI_2, PI};

use bevy::prelude::*;

use super::cast::{pitched_shot_rotation, ProjectileLaunch, SkillProjectile, SRO_MIRROR};
use crate::assets::textdata::skilleffect::SkillEmission;
use crate::plugins::combat::TimedEffect;
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::effects::spawn::DelayedEffect;

/// The way of one of them. The times are in seconds from now.
pub(super) struct Fall {
    from: Vec3,
    pub to: Vec3,
    begins: f32,
    pub lands: f32,
}

impl Fall {
    /// The way of the object of `emission` that comes to `target` after `delay` and the
    /// wait of its own row. An object without a speed does not fall, it stands there.
    pub fn of(emission: &SkillEmission, target: Vec3, delay: f32) -> Option<Fall> {
        if emission.act_type != "AT_TARGET" || emission.mov_speed <= 0.0 {
            return None;
        }
        // In the directions of the world, whichever way the target looks.
        let [from, to] = [emission.start_offset, emission.target_offset]
            .map(|offset| target + offset * SRO_MIRROR);
        let begins = delay + emission.mov_delay_ms as f32 / 1000.0;
        Some(Fall {
            from,
            to,
            begins,
            lands: begins + from.distance(to) / emission.mov_speed,
        })
    }

    pub fn begin(
        &self,
        emission: &SkillEmission,
        name: Name,
        asset_server: &AssetServer,
        commands: &mut Commands,
    ) {
        let path = &emission.efp_path;
        let is_model = path.ends_with(".bsr");
        let rotation = if is_model {
            // A model stays upright and looks along the x axis.
            Quat::from_rotation_y(-FRAC_PI_2)
        } else {
            // The body in the effect is a mesh, whose nose is at -Z: with the half turn
            // the icicles come down point first (seen in the game, on Ice Rain).
            let way = (self.to - self.from).normalize_or(Vec3::NEG_Y);
            pitched_shot_rotation(way) * Quat::from_rotation_y(PI)
        };
        let mut falling = commands.spawn((
            name,
            SkillProjectile {
                to: self.to,
                speed: emission.mov_speed,
                arc: emission.arc,
                model_frame: true,
                from: None,
                progress: 0.0,
            },
            TimedEffect::new(self.lands + 1.0),
            Transform::from_translation(self.from)
                .with_rotation(rotation)
                .with_scale(SRO_MIRROR),
        ));
        let timer = Timer::from_seconds(self.begins, TimerMode::Once);
        if is_model {
            falling.insert((
                UnloadedResource(asset_server.load(format!("data://{path}"))),
                MirroredResource,
                ProjectileLaunch(timer),
                Visibility::Hidden,
            ));
        } else {
            let handle = asset_server.load(format!("particles://{path}"));
            falling.insert((DelayedEffect { handle, timer }, Visibility::Visible));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::app::TaskPoolPlugin;
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::textdata::skilleffect::{EffectPhase, EffectSize, Hold};
    use crate::plugins::skills::cast::move_skill_projectiles;

    fn rock(speed: f32) -> SkillEmission {
        SkillEmission {
            phase: EffectPhase::Shot,
            start_event: 1,
            act_type: "AT_TARGET".to_string(),
            times: 1,
            efp_path: "res/mob/roc/skill_small_stone1.bsr".to_string(),
            start_bone: None,
            hold: Hold::Along,
            start_offset: Vec3::new(20.0, 200.0, 15.0),
            turn: Quat::IDENTITY,
            size: EffectSize::Own,
            impact_efp: None,
            target_offset: Vec3::new(20.0, 0.0, 15.0),
            over_target: false,
            arc: None,
            mov_delay_ms: 500,
            mov_speed: speed,
            arrival_sound: None,
            arrival_shake: None,
            mover: false,
        }
    }

    /// It is out of sight until it falls, and gone when it has landed.
    #[test]
    fn a_rock_falls_beside_its_target() {
        let target = Vec3::new(100.0, 5.0, 40.0);
        assert!(Fall::of(&rock(0.0), target, 0.5).is_none());
        let rock = rock(200.0);
        let fall = Fall::of(&rock, target, 0.5).expect("it has a speed");
        assert_eq!(fall.to, Vec3::new(80.0, 5.0, 55.0));
        assert_eq!(fall.lands, 2.0);

        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<SroResource>()
            .init_resource::<Time>()
            .add_systems(Update, move_skill_projectiles);
        let begin = move |assets: Res<AssetServer>, mut commands: Commands| {
            fall.begin(&rock, Name::new("rock"), &assets, &mut commands);
        };
        app.world_mut().run_system_once(begin).unwrap();
        let mut heights = Vec::new();
        for _ in 0..8 {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_millis(250));
            app.update();
            let mut rocks = app.world_mut().query::<(&Transform, &Visibility)>();
            let seen = rocks.iter(app.world());
            heights.extend(seen.filter_map(|(at, visible)| {
                (visible == Visibility::Visible).then_some(at.translation.y)
            }));
        }
        assert_eq!(heights, [155.0, 105.0, 55.0]);
    }
}
