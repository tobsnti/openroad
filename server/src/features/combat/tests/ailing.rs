//! The states a hit brings onto a character: what its client is told, and what it can
//! still do.

use packets::agent::ingame::{
    AilmentDamage, EntityHwanSpeedUpdate, EntitySpeedUpdate, ObjectActionRequest,
    ObjectActionUpdate, StateBoard, StateSlot,
};
use packets::agent::prelude::MovementRequest;
use packets::Packet;

use super::super::ailment::bring;
use super::ailment::{FIRE, FROST, FROSTBITE, OUT, SHOCK};
use super::foes::{crowd, heard, hp, BLUE, OF_17, RED};
use super::kill::levels;
use crate::features::movement::api::mount;
use crate::features::testing::fight::{attack, cast, learn, over};
use crate::features::testing::{
    horse_row, of, opcodes, record, send, steps, teleport, wire, HORSE, REGION,
};
use crate::values;
use crate::world::{SessionId, World};

/// Red and Blue, foes 5 units apart who can use the imbue `row`, which is the skill: the
/// world, their sessions and uids, and the skill.
fn foes(row: &str) -> (World, [(SessionId, u32); 2], u32) {
    let mut refdata = levels();
    refdata.add_levels(OF_17).unwrap();
    refdata.add_characters(&horse_row()).unwrap();
    let imbue = learn(&mut refdata, row)[0];
    let (world, cast) = crowd(refdata, &[imbue], &[RED, BLUE]);
    (world, [cast[0], cast[1]], imbue)
}

/// Red's blow lights a fire on Blue, whose client is told how long it lasts and how strong
/// it is, and both clients what it takes. Who burns to death loses no EXP and burns no
/// more [F OpenVSRO, e404152d5].
#[test]
fn a_foe_burns_to_death_without_a_loss() {
    let (mut world, [(red, _), (blue, b)], fire) = foes(FIRE);
    send(&mut world, red, cast(fire));
    steps(&mut world, 2);
    send(&mut world, red, attack(b));
    world.step();
    let burns = StateSlot {
        index: 3,
        lasts: 225,
        elapsed: 0,
        strength: 30,
    };
    let board = StateBoard { slots: vec![burns] };
    assert!(heard(&mut world, blue).contains(&wire(board)));
    send(&mut world, red, ObjectActionRequest::Cancel);
    heard(&mut world, red);
    let before = hp(&world, b);
    world.step();
    assert_eq!(hp(&world, b), before - 8);
    let taken = wire(AilmentDamage {
        unique_id: b,
        damage: 8,
    });
    for session in [red, blue] {
        assert_eq!(heard(&mut world, session)[0], taken);
    }

    steps(&mut world, 62);
    let c = &mut world.player_mut(b).unwrap().character;
    (c.hp, c.level, c.max_level, c.exp) = (8, 17, 17, 35);
    world.step();
    let player = world.player(b).unwrap();
    assert!(player.dead);
    assert_eq!((player.character.level, player.character.exp), (17, 35));
    heard(&mut world, red);
    world.step();
    assert_eq!(heard(&mut world, red), [(0x3057, of(b, &OUT))]);
}

/// Blue is frozen on its way: it stops, and what it asks for is dropped or refused. What it
/// asks for while it thaws begins when it has, 1.5 s after the 2.91 s of the frost
/// [F OpenVSRO, e404152d5].
#[test]
fn who_is_frozen_does_nothing_until_it_has_thawed() {
    let (mut world, [(red, a), (blue, b)], frost) = foes(FROST);
    let mangnyang = world.monsters().next().unwrap().0;
    let away = || MovementRequest::ToLocation {
        region: REGION,
        x: 1069,
        y: 0,
        z: 1419,
    };
    send(&mut world, blue, away());
    steps(&mut world, 10);
    heard(&mut world, red);
    bring(&mut world, a, b, frost, 1);
    let began = world.steps();
    assert_eq!(opcodes(&heard(&mut world, red)), [0xB023]);
    let here = |world: &World| world.player(b).unwrap().character.position;
    let stands = here(&world);
    teleport(&mut world, red, 969.0, 1419.0);
    let shown = record(&mut world, red, b).state.unwrap();
    assert_eq!(shown.motion_state, 10);
    heard(&mut world, blue);
    send(&mut world, blue, away());
    send(&mut world, blue, attack(mangnyang));
    world.step();
    let refused = [
        (0xB070, vec![2, 0x09, 0x30]),
        (0xB074, vec![3, 0, 0x04, 0x40]),
    ];
    assert_eq!(heard(&mut world, blue), refused);

    let thaws = began + 88 - world.steps();
    steps(&mut world, thaws);
    heard(&mut world, blue);
    send(&mut world, blue, attack(mangnyang));
    let strikes = |(_, packet): &(u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. }) => *source == b,
        _ => false,
    };
    assert!(!over(&mut world, blue, 44).iter().any(strikes));
    assert_eq!(here(&world), stands);
    assert!(over(&mut world, blue, 60).iter().any(strikes));
}

/// Under a frostbite Blue goes at half its speed and strikes half as often, which who sees
/// it is told and finds in its record, and after 7.5 s it is as before [F OpenVSRO,
/// e404152d5].
#[test]
fn a_frostbitten_character_goes_and_strikes_half_as_fast() {
    let (mut world, [(red, a), (blue, b)], bite) = foes(FROSTBITE);
    let player = world.player(b).unwrap();
    let (walks, runs) = (player.walk_speed, player.run_speed);
    let told = |pace: f32| {
        let speeds = EntitySpeedUpdate {
            unique_id: b,
            walk_speed: walks * pace,
            run_speed: runs * pace,
        };
        let acts = EntityHwanSpeedUpdate {
            unique_id: b,
            hwan_speed: 100.0 / pace,
        };
        [wire(speeds), wire(acts)]
    };
    bring(&mut world, a, b, bite, 1);
    assert_eq!(heard(&mut world, red), told(0.5));
    steps(&mut world, 225);
    assert_eq!(heard(&mut world, red), told(1.0));

    bring(&mut world, a, b, bite, 1);
    send(&mut world, blue, attack(a));
    let strikes = |(step, packet): (u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. }) if source == b => {
            Some(step)
        }
        _ => None,
    };
    let seen = over(&mut world, blue, 100).into_iter();
    let strikes: Vec<_> = seen.filter_map(strikes).collect();
    assert_eq!(strikes[1] - strikes[0], 2 * 36 + 3);
    teleport(&mut world, red, 969.0, 1419.0);
    let shown = record(&mut world, red, b).state.unwrap();
    assert_eq!((shown.run_speed, shown.hwan_speed), (runs * 0.5, 200.0));
}

/// Under a shock of 50 in 100 Blue has half its parry, and all of it again after 15 s; its
/// client is told its values both times (0x303D) [F OpenVSRO, e404152d5].
#[test]
fn a_shocked_character_parries_half_as_well() {
    let (mut world, [(_, a), (blue, b)], shock) = foes(&format!("{SHOCK} 50"));
    let parry = |world: &World| values::now(world, b).parry;
    let usual = parry(&world);
    bring(&mut world, a, b, shock, 1);
    assert_eq!(parry(&world), usual / 2);
    assert_eq!(opcodes(&heard(&mut world, blue)), [0x303D, 0x30D2]);
    steps(&mut world, 450);
    assert_eq!(parry(&world), usual);
    assert!(opcodes(&heard(&mut world, blue)).contains(&0x303D));
}

/// Who rides gets no state, and neither does what it rides [F OpenVSRO, e404152d5].
#[test]
fn a_rider_gets_no_state() {
    let (mut world, [(_, a), (blue, b)], fire) = foes(FIRE);
    mount(&mut world, b, HORSE, 983);
    heard(&mut world, blue);
    bring(&mut world, a, b, fire, 1);
    assert!(heard(&mut world, blue).is_empty());
}
