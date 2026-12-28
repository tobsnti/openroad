//! The streak behind a blade that strikes, from `skilleffect.txt` [F OpenVSRO, e404152d5].
//!
//! While a skill runs, from the wind-up to the end of its clip, every frame keeps the place
//! of the blade for some 50 to 240 milliseconds, and a band through these places is added
//! to the picture, over everything. After the clip it runs out. The streak is that of the
//! strongest skill that runs at who strikes: a power on the weapon colours every blow, and
//! the berserk all of them. Weapons have the two bones it needs, and a few monsters at the
//! body itself.
//!
//! **Ours** is that the band goes through all of these places. The original takes the
//! latest 20, which shortens it at more than 83 frames a second.

use std::collections::VecDeque;

use bevy::asset::AssetEventSystems;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::color::ColorToComponents;
use bevy::ecs::change_detection::Tick;
use bevy::ecs::entity::EntityHashMap;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, MeshTag};
use bevy::prelude::*;
use bevy::transform::TransformSystems;

use super::hit_sounds::Fighter;
use super::AttackSwingStarted;
use crate::assets::efp::format::EeResource;
use crate::assets::textdata::skilleffect::Afterimage;
use crate::commands::attach::WornBy;
use crate::commands::SkeletonBinding;
use crate::plugins::effects::material::SroEffectMaterial;
use crate::plugins::effects::trail::empty_trail_mesh;
use crate::plugins::effects::{EffectAdditiveIntensity, EffectLdrAdditive, EffectsEnabled};
use crate::plugins::player::{ClipPriority, KnockedDown, OneShotAttack};
use crate::plugins::skills::cast::SkillSwingStarted;
use crate::plugins::textdata::Tables;

/// The bones of a blade, at its grip and at its tip.
const BONES: [&str; 2] = ["ai_start", "ai_end"];
/// The parts of the curve from one place to the next.
const STEPS: usize = 4;
/// Half a texel from the edges of the textures, which are 128 wide and high: the original
/// clamps them there, and our sampler repeats.
const UV_OFFSET_SCALE: Vec4 = Vec4::new(1.0 / 256.0, 1.0 / 256.0, 127.0 / 128.0, 127.0 / 128.0);

pub(super) fn plugin(app: &mut App) {
    // Once the clips have moved the blades of this frame.
    let systems = (follow_blades, draw_streaks)
        .chain()
        .after(TransformSystems::Propagate)
        .before(AssetEventSystems);
    app.init_resource::<Streaks>()
        .add_systems(PostUpdate, systems);
}

/// The streaks in the air, by the piece that leaves them.
#[derive(Resource, Default)]
struct Streaks(EntityHashMap<Streak>);

struct Streak {
    /// Whose clip it lasts with, and when that clip began: the next one is another.
    body: Entity,
    clip: Tick,
    bones: [Entity; 2],
    look: Afterimage,
    /// Where the bones were, the latest first, and how many seconds ago.
    places: VecDeque<([Vec3; 2], f32)>,
}

#[allow(clippy::too_many_arguments)]
fn follow_blades(
    time: Res<Time>,
    enabled: Res<EffectsEnabled>,
    tables: Res<Tables>,
    mut blows: MessageReader<AttackSwingStarted>,
    mut casts: MessageReader<SkillSwingStarted>,
    fighters: Query<Fighter>,
    clips: Query<Ref<OneShotAttack>, Without<KnockedDown>>,
    blades: Query<(Entity, &SkeletonBinding, Option<&WornBy>)>,
    places: Query<&GlobalTransform>,
    shown: Query<&InheritedVisibility>,
    mut streaks: ResMut<Streaks>,
) {
    let blows = blows.read().map(|blow| {
        let skill = blow.skill.and_then(|skill| tables.skill_data.look(skill));
        (blow.owner, blow.wrapper, skill.unwrap_or_default())
    });
    let casts = casts
        .read()
        .map(|cast| (cast.owner, cast.wrapper, cast.codename.as_str()));
    let row = |skill: &str| Some(&tables.skill_effects.get(skill)?.aniset);
    for (owner, body, skill) in blows.chain(casts) {
        let (Ok(fighter), Ok(clip)) = (fighters.get(owner), clips.get(body)) else {
            continue;
        };
        // A power has no clip of its own: who calls one in a dance dances on.
        if clip.0 < ClipPriority::Action {
            continue;
        }
        if row(skill).is_some_and(|aniset| aniset.hides_weapon) {
            continue;
        }
        let strongest = fighter.strongest(skill, &tables, |aniset| aniset.afterimage.is_some());
        let Some(look) = row(strongest).and_then(|aniset| aniset.afterimage.as_ref()) else {
            continue;
        };
        let clip = clip.last_changed();
        for (piece, skeleton, worn_by) in &blades {
            if piece != body && worn_by.is_none_or(|by| by.0 != body) {
                continue;
            }
            let [Some(&grip), Some(&tip)] = BONES.map(|bone| skeleton.bones.get(bone)) else {
                continue;
            };
            // The echo of a predicted blow only tells what it is.
            let same = streaks
                .0
                .remove(&piece)
                .filter(|streak| streak.clip == clip);
            let streak = Streak {
                body,
                clip,
                bones: [grip, tip],
                look: look.clone(),
                places: same.map(|streak| streak.places).unwrap_or_default(),
            };
            streaks.0.insert(piece, streak);
        }
    }

    streaks.0.retain(|piece, streak| {
        for (_, age) in &mut streak.places {
            *age += time.delta_secs();
        }
        let life = f32::from(streak.look.life_ms) / 1000.0;
        streak.places.retain(|(_, age)| *age < life);
        let clip = clips.get(streak.body);
        let strikes = enabled.0 && clip.is_ok_and(|clip| clip.last_changed() == streak.clip);
        let seen = shown.get(*piece).is_ok_and(|shown| shown.get());
        if let Ok(ends) = places.get_many(streak.bones) {
            if strikes && seen {
                let ends = ends.map(|end| end.translation());
                streak.places.push_front((ends, 0.0));
            }
        }
        strikes || !streak.places.is_empty()
    });
}

/// What shows all the streaks of a texture, as one: a crowd that strikes costs no more
/// draws than there are textures, eight.
#[derive(Component)]
struct Sheet(String);

#[allow(clippy::too_many_arguments)]
fn draw_streaks(
    streaks: Res<Streaks>,
    asset_server: Res<AssetServer>,
    intensity: Res<EffectAdditiveIntensity>,
    ldr: Res<EffectLdrAdditive>,
    mut sheets: Query<(&Sheet, &Mesh3d, &mut Visibility)>,
    mut textures: Local<Vec<String>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<SroEffectMaterial>>,
    mut commands: Commands,
) {
    for (sheet, mesh, mut visibility) in &mut sheets {
        let mut band = Band::default();
        for streak in streaks.0.values() {
            if streak.look.texture == sheet.0 {
                band.add(streak);
            }
        }
        if band.indices.is_empty() {
            visibility.set_if_neq(Visibility::Hidden);
        } else if let Some(mut mesh) = meshes.get_mut(&mesh.0) {
            visibility.set_if_neq(Visibility::Inherited);
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, band.positions);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, band.uvs);
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, band.colours);
            mesh.insert_indices(Indices::U32(band.indices));
        }
    }
    for streak in streaks.0.values() {
        let texture = &streak.look.texture;
        if textures.contains(texture) {
            continue;
        }
        textures.push(texture.clone());
        // D3DBLEND_SRCALPHA, D3DBLEND_ONE and D3DTOP_MODULATE2X.
        let mut added = EeResource {
            src_blend: 5,
            dst_blend: 2,
            ..default()
        };
        added.texture_stage[2] = 5;
        let image = asset_server.load(format!("particles://{texture}"));
        let mut material = SroEffectMaterial::from_resource(&added, Some(image));
        material.params.x *= intensity.0;
        material.set_ldr_additive(ldr.0);
        material.uv_offset_scale = UV_OFFSET_SCALE;
        material.on_top = true;
        commands.spawn((
            Name::from("Streaks"),
            Sheet(texture.clone()),
            Mesh3d(meshes.add(empty_trail_mesh())),
            MeshMaterial3d(materials.add(material)),
            MeshTag::new(u32::MAX),
            NoFrustumCulling,
            NotShadowCaster,
            Visibility::Hidden,
        ));
    }
}

#[derive(Default)]
struct Band {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colours: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Band {
    /// Along a streak u goes from 0, now, to 1, across it v from 1 at the grip to 0.
    fn add(&mut self, streak: &Streak) {
        let Some(last) = streak.places.len().checked_sub(1).filter(|last| *last > 0) else {
            return;
        };
        let colour = streak.look.colour.to_linear().to_f32_array();
        let first = self.positions.len() as u32;
        let rungs = last * STEPS;
        for rung in 0..=rungs {
            let (at, part) = (rung / STEPS, (rung % STEPS) as f32 / STEPS as f32);
            let near = [at.saturating_sub(1), at, at + 1, at + 2];
            let near = near.map(|place| streak.places[place.min(last)].0);
            for (end, v) in [(0, 1.0), (1, 0.0)] {
                let point = curve(near.map(|ends| ends[end]), part);
                self.positions.push(point.to_array());
                self.uvs.push([rung as f32 / rungs as f32, v]);
                self.colours.push(colour);
            }
        }
        for rung in 0..rungs as u32 {
            let corner = first + 2 * rung;
            let corners = [0, 1, 2, 2, 1, 3].map(|next| corner + next);
            self.indices.extend(corners);
        }
    }
}

/// The Catmull-Rom curve from `b` to `c`, a `part` of the way.
fn curve([a, b, c, d]: [Vec3; 4], part: f32) -> Vec3 {
    let straight = 2.0 * b + (c - a) * part;
    let square = 2.0 * a - 5.0 * b + 4.0 * c - d;
    let cube = 3.0 * (b - c) + d - a;
    0.5 * (straight + square * part.powi(2) + cube * part.powi(3))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::assets::textdata::skilldata::SkillData;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::plugins::combat::hit_sounds::tests::{line, runs, SMASH};
    use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects};

    const THROW: u32 = 4;

    fn tables() -> Tables {
        let skill = |id, code, group| line(118, &[(1, id), (3, code), (5, group)]);
        let skills = [
            skill("3", "SMASH_A_01", "SMASH_A"),
            skill("4", "THROW_A_01", "THROW_A"),
        ];
        let streak = |name, priority, hides, texture| {
            let cells = [(0, "1"), (2, name), (3, priority), (5, hides)];
            let look = [(15, "100"), (16, "200,255,255,255"), (18, texture)];
            line(27, &[&cells[..], &look].concat())
        };
        let effects = [
            "#section\tskillaniset2".to_string(),
            streak("SMASH_A", "0", "0", "Smash.ddj"),
            streak("THROW_A", "0", "2", "Throw.ddj"),
            streak("POWER_A", "2", "0", "Power.ddj"),
        ];
        Tables {
            skill_data: ClientSkillData::from_data(
                SkillData::parse_shard(&skills.join("\n")).unwrap(),
            ),
            skill_effects: ClientSkillEffects::from_table(
                parse_skilleffect(&effects.join("\n")).unwrap(),
            ),
            ..default()
        }
    }

    /// One who strikes with a blade.
    struct Fight {
        app: App,
        who: Entity,
        body: Entity,
        blade: Entity,
        bones: [Entity; 2],
    }

    impl Fight {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((
                bevy::app::TaskPoolPlugin::default(),
                bevy::asset::AssetPlugin::default(),
                plugin,
            ))
            .init_asset::<Mesh>()
            .init_asset::<Image>()
            .init_asset::<SroEffectMaterial>()
            .init_resource::<Time>()
            .init_resource::<EffectsEnabled>()
            .init_resource::<EffectAdditiveIntensity>()
            .init_resource::<EffectLdrAdditive>()
            .add_message::<AttackSwingStarted>()
            .add_message::<SkillSwingStarted>()
            .insert_resource(tables());
            let world = app.world_mut();
            let [who, body, grip, tip] = [(); 4].map(|_| world.spawn_empty().id());
            let bones = [grip, tip];
            let skeleton = || SkeletonBinding {
                bones: BONES.map(str::to_string).into_iter().zip(bones).collect(),
                bind_poses: default(),
            };
            // Somebody else stands by with a blade like it.
            world.spawn((skeleton(), InheritedVisibility::VISIBLE));
            let blade = (WornBy(body), skeleton(), InheritedVisibility::VISIBLE);
            let blade = world.spawn(blade).id();
            Self {
                app,
                who,
                body,
                blade,
                bones,
            }
        }

        /// A clip takes the body.
        fn clip(&mut self, priority: ClipPriority) {
            let mut body = self.app.world_mut().entity_mut(self.body);
            body.insert(OneShotAttack(priority));
        }

        fn blow(&mut self, skill: Option<u32>) {
            self.app.world_mut().write_message(AttackSwingStarted {
                owner: self.who,
                wrapper: self.body,
                skill,
            });
        }

        /// 40 milliseconds on, the blade stands upright at `x`.
        fn frame(&mut self, x: f32) {
            let world = self.app.world_mut();
            for (bone, height) in self.bones.into_iter().zip([1.0, 2.0]) {
                let place = GlobalTransform::from_xyz(x, height, 0.0);
                world.entity_mut(bone).insert(place);
            }
            let mut time = world.resource_mut::<Time>();
            time.advance_by(Duration::from_millis(40));
            self.app.update();
        }

        /// The textures of the streaks that are seen.
        fn seen(&mut self) -> Vec<String> {
            let world = self.app.world_mut();
            let mut sheets = world.query::<(&Sheet, &Visibility)>();
            let sheets = sheets.iter(world);
            let seen = sheets.filter(|(_, shown)| **shown != Visibility::Hidden);
            seen.map(|(sheet, _)| sheet.0.clone()).collect()
        }
    }

    #[test]
    fn a_streak_follows_a_blow_and_runs_out_after_it() {
        let mut fight = Fight::new();
        fight.clip(ClipPriority::Action);
        fight.blow(Some(SMASH));
        fight.frame(0.0);
        fight.frame(10.0);
        assert_eq!(fight.seen(), ["textures/smash.ddj"]);
        let streaks = &fight.app.world().resource::<Streaks>().0;
        assert_eq!(streaks.keys().collect::<Vec<_>>(), [&fight.blade]);

        fight.clip(ClipPriority::Emote);
        fight.frame(20.0);
        assert_eq!(fight.seen(), ["textures/smash.ddj"]);
        fight.frame(30.0);
        assert!(fight.seen().is_empty());

        // What begins no clip of its own leaves none in a dance.
        fight.blow(Some(SMASH));
        fight.frame(40.0);
        fight.frame(50.0);
        assert!(fight.seen().is_empty());
    }

    #[test]
    fn a_power_colours_a_blow_that_has_no_name_yet() {
        let mut fight = Fight::new();
        fight.clip(ClipPriority::Action);
        fight.blow(Some(SMASH));
        fight.frame(0.0);

        let who = fight.who;
        let world = fight.app.world_mut();
        world.entity_mut(who).insert(runs("POWER_A"));
        fight.clip(ClipPriority::Action);
        fight.blow(None);
        fight.frame(10.0);
        // The echo of the server names it, and the streak goes on.
        fight.blow(Some(SMASH));
        fight.frame(20.0);
        assert_eq!(fight.seen(), ["textures/power.ddj"]);
    }

    #[test]
    fn a_blade_out_of_sight_leaves_no_streak() {
        let mut fight = Fight::new();
        fight.clip(ClipPriority::Action);
        fight.blow(Some(THROW));
        fight.frame(0.0);
        fight.frame(10.0);
        assert!(fight.seen().is_empty());

        let blade = fight.blade;
        let world = fight.app.world_mut();
        world.entity_mut(blade).insert(InheritedVisibility::HIDDEN);
        fight.clip(ClipPriority::Action);
        fight.blow(Some(SMASH));
        fight.frame(20.0);
        fight.frame(30.0);
        assert!(fight.seen().is_empty());

        // Nor does one in sight, with the effects switched off.
        let world = fight.app.world_mut();
        world.entity_mut(blade).insert(InheritedVisibility::VISIBLE);
        world.insert_resource(EffectsEnabled(false));
        fight.clip(ClipPriority::Action);
        fight.blow(Some(SMASH));
        fight.frame(40.0);
        fight.frame(50.0);
        assert!(fight.seen().is_empty());
    }

    #[test]
    fn a_band_runs_through_every_place_from_now_to_the_oldest() {
        let at = |x| ([Vec3::new(x, 1.0, 0.0), Vec3::new(x, 2.0, 0.0)], 0.0);
        let mut streak = Streak {
            body: Entity::PLACEHOLDER,
            clip: Tick::new(0),
            bones: [Entity::PLACEHOLDER; 2],
            look: Afterimage {
                life_ms: 100,
                colour: Color::WHITE,
                texture: String::new(),
            },
            places: VecDeque::from([at(30.0), at(10.0), at(0.0)]),
        };
        let mut band = Band::default();
        band.add(&streak);
        let corners = band.positions.len();
        assert_eq!(band.positions[..2], [[30.0, 1.0, 0.0], [30.0, 2.0, 0.0]]);
        assert_eq!(band.uvs[..2], [[0.0, 1.0], [0.0, 0.0]]);
        assert_eq!(band.positions[2 * STEPS], [10.0, 1.0, 0.0]);
        // Half the way to the next it is not half the way there: it is a curve.
        assert_eq!(band.positions[3 * STEPS], [3.75, 1.0, 0.0]);
        let last = corners - 2;
        assert_eq!(band.positions[last..], [[0.0, 1.0, 0.0], [0.0, 2.0, 0.0]]);
        assert_eq!(band.uvs[last..], [[1.0, 1.0], [1.0, 0.0]]);

        // The next begins behind it, and one place alone makes none.
        band.add(&streak);
        assert_eq!(band.indices[band.indices.len() / 2], corners as u32);
        assert_eq!(band.indices.iter().max(), Some(&(2 * corners as u32 - 1)));
        streak.places.truncate(1);
        band.add(&streak);
        assert_eq!(band.positions.len(), 2 * corners);
    }
}
