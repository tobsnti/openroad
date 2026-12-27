//! What a character rides gets about for it, and is seen with it.

use packets::agent::entity_spawn::{parse_single_spawn, SpawnKind, SpawnedEntity};
use packets::agent::ingame::{
    EntitySpeedUpdate, EntityStateUpdate, MovementAngleRequest, MovementAngleResponse,
    MOTION_STATE_WALK, STATE_KIND_MOTION,
};
use packets::agent::prelude::{MovementRequest, MovementResponse};

use super::hero;
use crate::features::movement::motion::{change_gait, sit};
use crate::features::movement::walking::{face, go, update_speeds};
use crate::features::testing::{
    character, frames, horse_row, send, shard, steps, teleport, wire, HORSE, REGION,
};
use crate::mount::Mount;
use crate::refdata::RefData;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// [`hero`] on a horse, which runs 90 units a second, and Other beside it: the
/// world, the horse's unique id, and the two.
fn riding() -> (World, u32, [(SessionId, u32); 2]) {
    let mut refdata = RefData::default();
    refdata.add_characters(&horse_row()).unwrap();
    let cast = vec![hero(), character("Other", 979.0, 1419.0)];
    let (mut world, cast) = shard(refdata, |_| {}, cast);
    let mount = world.next_uid();
    let horse = Mount {
        uid: mount,
        ref_id: HORSE,
        hp: 983,
    };
    world.set_mount(cast[0].1, Some(horse));
    (world, mount, [cast[0], cast[1]])
}

/// To the point 180 units from [`hero`]: two seconds on the horse.
fn away() -> MovementRequest {
    MovementRequest::ToLocation {
        region: REGION,
        x: 1149,
        y: 0,
        z: 1419,
    }
}

/// The mount gets about, at its own speeds, and every frame names it. What the
/// client asks for the rider itself does nothing.
#[test]
fn who_rides_gets_about_as_its_mount() {
    let (mut world, unique_id, [(session, uid), _]) = riding();
    update_speeds(&mut world, uid);
    let speeds = EntitySpeedUpdate {
        unique_id,
        walk_speed: 45.0,
        run_speed: 90.0,
    };
    assert_eq!(frames(&mut world, session), [wire(speeds)]);

    send(&mut world, session, away());
    send(&mut world, session, MovementAngleRequest { angle: 0x8000 });
    assert_eq!(frames(&mut world, session), []);

    go(&mut world, uid, away());
    let answer = MovementResponse {
        unique_id,
        has_destination: true,
        region: REGION,
        x: 1149,
        y: 0,
        z: 1419,
        ..Default::default()
    };
    assert_eq!(frames(&mut world, session), [wire(answer)]);
    steps(&mut world, 2 * STEPS_PER_SECOND);
    assert_eq!(world.player(uid).unwrap().character.position.x, 1149.0);

    face(&mut world, uid, 0x4000);
    let turned = MovementAngleResponse {
        unique_id,
        angle: 0x4000,
    };
    assert_eq!(frames(&mut world, session), [wire(turned)]);
}

/// The records (0x3015) `session` was shown.
fn shown(world: &mut World, session: SessionId) -> Vec<SpawnedEntity> {
    let seen = frames(world, session).into_iter();
    let records = seen.filter(|f| f.0 == 0x3015);
    let tables = world.refdata().spawn_tables();
    records
        .map(|(_, record)| parse_single_spawn(&record, &tables).unwrap().0)
        .collect()
}

/// Who comes later is shown the mount first, with the way and the gait, and then
/// its rider, who stands. A new gait is told of both.
#[test]
fn a_rider_stands_while_its_mount_goes() {
    let (mut world, mount, [(_, uid), (other, _)]) = riding();
    teleport(&mut world, other, 979.0, 1419.0);
    frames(&mut world, other);
    change_gait(&mut world, uid, true);
    let walks = |unique_id| {
        wire(EntityStateUpdate {
            unique_id,
            kind: STATE_KIND_MOTION,
            value: MOTION_STATE_WALK,
            unk_u8_00: None,
        })
    };
    let told = frames(&mut world, other);
    assert_eq!(told[told.len() - 2..], [walks(mount), walks(uid)]);
    sit(&mut world, uid);
    assert_eq!(frames(&mut world, other), []);

    go(&mut world, uid, away());
    teleport(&mut world, other, 979.0, 1419.0);
    let records = shown(&mut world, other);
    let at = |entity: &SpawnedEntity| {
        let (state, way) = (entity.state.as_ref(), entity.movement.as_ref());
        let (state, way) = (state.unwrap(), way.unwrap());
        let gait = (state.motion_state, way.move_type);
        (entity.unique_id, way.has_destination, gait, state.run_speed)
    };
    let seen: Vec<_> = records.iter().map(at).collect();
    assert_eq!(
        seen,
        [(mount, true, (2, 0), 90.0), (uid, false, (0, 0), 90.0)]
    );
    assert_eq!(records[0].ref_id, HORSE);
    let SpawnKind::Player {
        riding, riding_uid, ..
    } = &records[1].kind
    else {
        panic!("a rider is a player");
    };
    assert_eq!((*riding, *riding_uid), (1, Some(mount)));
}
