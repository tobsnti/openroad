//! What a state does to the body of its character for as long as it lasts: a colour that pulses
//! in it, and its size [F OpenVSRO, e404152d5].

use std::collections::HashMap;
use std::mem;

use bevy::mesh::MeshTag;
use bevy::prelude::*;
use packets::agent::prelude::Ailment;

use crate::assets::bmt::rim::SroRimMaterial;
use crate::assets::bmt::sheen::SroSheenMaterial;
use crate::assets::textdata::skilleffect::{BodyChange, Pulse};
use crate::commands::SkeletonBinding;
use crate::plugins::net::entities::EntityAilments;
use crate::plugins::player::body_shape::Grown;

/// The colours of a body under `ailment`, for those that have some.
fn ailment_pulse(ailment: Ailment) -> Option<Pulse> {
    let (colors, secs): ([[u8; 3]; 2], _) = match ailment {
        Ailment::Frostbite => ([[120, 140, 255], [80, 98, 255]], 1.0),
        Ailment::ElectricShock | Ailment::Darkness | Ailment::Stun => {
            ([[255, 255, 64], [160, 255, 0]], 1.0)
        }
        Ailment::Burn => ([[255, 80, 80], [255, 144, 32]], 1.0),
        Ailment::Poison => ([[28, 50, 16], [64, 91, 45]], 1.0),
        Ailment::Zombie => ([[104, 80, 255], [80, 48, 154]], 1.0),
        // The row `PARAM_STONE` of `skilleffect.txt`.
        Ailment::Petrify => ([[89, 89, 89], [74, 69, 42]], 2.0),
        _ => return None,
    };
    let colors = colors.map(|color| color.map(f32::from));
    Some(Pulse { colors, secs })
}

impl Pulse {
    /// Its colour at `now`: red, green and blue from the lowest byte up.
    fn tint(&self, now: f32) -> u32 {
        let [from, to] = self.colors;
        let way = 1.0 - (now / self.secs % 2.0 - 1.0).abs();
        let mix = |i: usize| (from[i] + (to[i] - from[i]) * way) as u8;
        u32::from_le_bytes([mix(0), mix(1), mix(2), 0])
    }
}

/// The parts of a body, whose shaders read its tag.
pub type BodyPart = Or<(
    With<MeshMaterial3d<SroRimMaterial>>,
    With<MeshMaterial3d<SroSheenMaterial>>,
)>;

/// The bits in the tag of a body part that are not its colour, but say how much
/// of it is missing (`plugins::player::fade`).
pub const MISSING: u32 = 0xFF00_0000;

/// Colours the bodies of who suffers an ailment, and of who is in a state that has colours. The
/// colour travels in the tag of each part, as bodies share their materials.
#[allow(clippy::too_many_arguments)]
pub(super) fn tint_bodies(
    time: Res<Time>,
    changes: Query<(&BodyChange, &ChildOf)>,
    models: Query<&ChildOf, With<SkeletonBinding>>,
    ailing: Query<(Entity, &EntityAilments)>,
    children: Query<&Children>,
    mut parts: Query<Option<&mut MeshTag>, BodyPart>,
    mut tints: Local<HashMap<Entity, u32>>,
    mut commands: Commands,
) {
    let now = time.elapsed_secs_wrapped();
    // Who had a colour until now loses it, unless it has one again below.
    tints.retain(|_, tint| mem::take(tint) != 0);
    for (change, on) in &changes {
        if let (BodyChange::Colors(pulse), Ok(model)) = (change, models.get(on.parent())) {
            tints.insert(model.parent(), pulse.tint(now));
        }
    }
    for (who, ailments) in &ailing {
        if let Some(pulse) = ailments.0.ailments().filter_map(ailment_pulse).last() {
            tints.insert(who, pulse.tint(now));
        }
    }
    for (&who, &tint) in tints.iter() {
        for part in children.iter_descendants(who) {
            match parts.get_mut(part) {
                Ok(Some(mut tag)) => {
                    let missing = tag.value & MISSING;
                    tag.set_if_neq(MeshTag::new(missing | tint));
                }
                Ok(None) => {
                    commands.entity(part).try_insert(MeshTag::new(tint));
                }
                Err(_) => {}
            }
        }
    }
}

/// Lets who is in a state that makes it larger grow, and shrink again when the state is over.
pub(super) fn grow_bodies(
    time: Res<Time>,
    changes: Query<(&BodyChange, &ChildOf)>,
    models: Query<&ChildOf, With<SkeletonBinding>>,
    mut bodies: Query<(Entity, &mut Grown)>,
) {
    let mut goals = HashMap::new();
    for (change, on) in &changes {
        if let (&BodyChange::Grows { times, secs }, Ok(model)) = (change, models.get(on.parent())) {
            goals.insert(model.parent(), (times, (times - 1.0).abs() / secs));
        }
    }
    for (who, mut grown) in &mut bodies {
        let (goal, speed) = goals.get(&who).copied().unwrap_or((1.0, grown.speed));
        if grown.times != goal {
            let step = speed * time.delta_secs();
            grown.times += (goal - grown.times).clamp(-step, step);
            grown.speed = speed;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use packets::agent::prelude::BadStatus;

    use super::*;

    fn body(world: &mut World) -> [Entity; 2] {
        let who = world.spawn(Grown::default()).id();
        let model = SkeletonBinding {
            bones: HashMap::new(),
            bind_poses: HashMap::new(),
        };
        [who, world.spawn((model, ChildOf(who))).id()]
    }

    /// A burning body goes from one of its colours to the other and back, a second each way.
    /// What else hangs on it keeps its tag, and the part of it that is missing stays so.
    #[test]
    fn a_body_pulses_in_the_colours_of_its_state() {
        let burn = ailment_pulse(Ailment::Burn).unwrap();
        let [from, to] = [[255, 80, 80, 0], [255, 144, 32, 0]];
        let seen = [0.0, 0.5, 1.0, 2.0].map(|secs| burn.tint(secs).to_le_bytes());
        assert_eq!(seen, [from, [255, 112, 56, 0], to, from]);

        let mut world = World::new();
        world.init_resource::<Time>();
        let [who, model] = body(&mut world);
        let skin = MeshMaterial3d::<SroRimMaterial>(Handle::default());
        let part = world
            .spawn((skin, MeshTag::new(MISSING), ChildOf(model)))
            .id();
        let plate = world.spawn((MeshTag::new(7), ChildOf(model))).id();
        let tint = world.register_system(tint_bodies);
        let tags = |world: &mut World| {
            world.run_system(tint).unwrap();
            [part, plate].map(|e| world.get::<MeshTag>(e).unwrap().value)
        };
        let ember = Pulse {
            colors: [[64.0, 16.0, 0.0], [140.0, 32.0, 0.0]],
            secs: 1.0,
        };
        let state = world
            .spawn((BodyChange::Colors(ember), ChildOf(model)))
            .id();
        let colored = |rgb| [MISSING | u32::from_le_bytes(rgb), 7];
        assert_eq!(tags(&mut world), colored([64, 16, 0, 0]));
        let ailing = EntityAilments(BadStatus(Ailment::Burn.bit()));
        world.entity_mut(who).insert(ailing);
        assert_eq!(tags(&mut world), colored(from));
        world.entity_mut(who).remove::<EntityAilments>();
        world.despawn(state);
        assert_eq!(tags(&mut world), colored([0; 4]));
    }

    #[test]
    fn a_character_grows_as_long_as_its_state_lasts() {
        let mut world = World::new();
        world.init_resource::<Time>();
        let [who, model] = body(&mut world);
        let grows = BodyChange::Grows {
            times: 1.5,
            secs: 1.0,
        };
        let state = world.spawn((grows, ChildOf(model))).id();
        let grow = world.register_system(grow_bodies);
        let after = |world: &mut World, ms| {
            let mut time = world.resource_mut::<Time>();
            time.advance_by(Duration::from_millis(ms));
            world.run_system(grow).unwrap();
            world.get::<Grown>(who).unwrap().times
        };
        assert_eq!(
            [500, 500, 500].map(|ms| after(&mut world, ms)),
            [1.25, 1.5, 1.5]
        );
        world.despawn(state);
        assert_eq!(
            [500, 500, 500].map(|ms| after(&mut world, ms)),
            [1.25, 1.0, 1.0]
        );
    }
}
