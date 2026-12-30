//! How an attack pet and a grab pet go. Their pace is always that of running, which the server
//! sets to the pace of their owner, and it alone says whether they walk, and how fast the clip of
//! their legs plays `[F OpenVSRO, e404152d5: CICCos::Update]`. What motion the server names counts
//! for the other kinds only.

use bevy::prelude::*;

use super::CosEntity;
use crate::plugins::net::character_info::MovementSpeed;
use crate::plugins::net::entities::RemoteMovement;
use crate::plugins::skills::tempo::Stride;

/// Up to this pace a pet walks.
const WALKS_UP_TO: f32 = 20.0;
/// The pace at which it runs at the tempo its clip was made with.
const RUN_PACE: f32 = 50.0;
/// Its clip plays no faster than that, however fast it goes.
const FASTEST: f32 = 1.5;

/// Whether a pet of this pace walks, and the tempo of its legs on the way.
fn gait(pace: f32) -> (bool, f32) {
    let walks = pace <= WALKS_UP_TO;
    let tempo = if walks { 1.0 } else { pace / RUN_PACE };
    (walks, tempo.min(FASTEST))
}

pub fn go_by_pace(mut pets: Query<(&CosEntity, &MovementSpeed, &mut RemoteMovement, &mut Stride)>) {
    for (cos, speed, mut movement, mut stride) in &mut pets {
        if !cos.kind.is_pet() {
            continue;
        }
        let (walks, tempo) = gait(speed.run);
        if (movement.speed, movement.walking) != (speed.run, walks) {
            movement.speed = speed.run;
            movement.walking = walks;
        }
        let is_on_its_way = movement.target.is_some();
        stride.set_if_neq(Stride(if is_on_its_way { tempo } else { 1.0 }));
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::pet::CosKind;

    use super::*;

    /// A wolf that goes with an owner who walks, one that runs along and one with a fast owner,
    /// one that stands, and a horse, which the server alone leads.
    #[test]
    fn a_pet_goes_by_its_pace_and_a_horse_by_what_the_server_names() {
        let there = Some(Vec3::X);
        for (kind, run, target, now) in [
            (CosKind::GrowthPet, 16.0, there, (true, 16.0, 1.0)),
            (CosKind::GrabPet, 45.0, there, (false, 45.0, 0.9)),
            (CosKind::GrowthPet, 150.0, there, (false, 150.0, 1.5)),
            (CosKind::GrowthPet, 150.0, None, (false, 150.0, 1.0)),
            (CosKind::Vehicle, 150.0, there, (true, 30.0, 1.0)),
        ] {
            let mut world = World::new();
            let cos = CosEntity {
                kind,
                owner_uid: None,
            };
            let speed = MovementSpeed {
                walk: 30.0,
                run,
                ..MovementSpeed::DEFAULT
            };
            let movement = RemoteMovement {
                target,
                speed: speed.walk,
                walking: true,
            };
            let pet = world.spawn((cos, speed, movement)).id();
            world.run_system_once(go_by_pace).expect("the system runs");
            let movement = world.get::<RemoteMovement>(pet).unwrap();
            let Stride(stride) = world.get(pet).unwrap();
            assert_eq!(
                (movement.walking, movement.speed, *stride),
                now,
                "{kind:?} at {run}, {target:?}"
            );
        }
    }
}
