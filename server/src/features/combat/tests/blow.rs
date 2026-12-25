use packets::agent::ingame::{ActionKind, ObjectActionUpdate};
use packets::Packet;

use super::hero;
use crate::features::combat::blow::strike;
use crate::features::movement::api::{dismount, mount};
use crate::features::testing::fight::{against, lair, over, MANGNYANG};
use crate::features::testing::{frames, horse_row, opcodes, steps, HORSE};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// Hero on a horse beside a Mangnyang, whose hits land `casting` ms after the
/// blow: his session, his unique id, the horse's and the monster's.
fn hunted(casting: &str) -> (World, SessionId, u32, u32, u32) {
    let mut refdata = lair(MANGNYANG, casting);
    refdata.add_characters(&horse_row()).unwrap();
    let (mut world, s, uid, mob) = against(refdata, hero());
    mount(&mut world, uid, HORSE, 983);
    let horse = world.mover(uid);
    frames(&mut world, s);
    (world, s, uid, horse, mob)
}

/// The HP of Hero, and of the horse if he has one.
fn left(world: &World, uid: u32) -> (u32, Option<u32>) {
    let hp = world.player(uid).unwrap().character.hp;
    (hp, world.mount(uid).map(|mount| mount.hp))
}

/// The blow names the horse and takes its HP, which its rider alone is told.
/// The one that takes the last of them ends the ride, and the next is Hero's
/// [F OpenVSRO, 3fd41c714].
#[test]
fn a_horse_takes_the_blows_for_its_rider() {
    let (mut world, s, uid, horse, mob) = hunted("0");
    let bite = world.refdata().monster_attacks(1933)[0];
    strike(&mut world, mob, uid, bite);
    let (239, Some(hp)) = left(&world, uid) else {
        panic!("the horse alone is hurt");
    };
    assert!(hp < 983);
    let sent: Vec<Packet> = over(&mut world, s, 1).into_iter().map(|f| f.1).collect();
    let [Packet::ObjectActionUpdate(ObjectActionUpdate::Success { target, kind, .. }), Packet::EntityStateUpdate(fights), Packet::EntityBarsUpdate(bars)] =
        &sent[..]
    else {
        panic!("a blow, a fight and what is left");
    };
    let ActionKind::Attack {
        damage: Some(dealt),
    } = kind
    else {
        panic!("it hits at once: {kind:?}");
    };
    assert_eq!((*target, dealt.entities[0].target), (horse, horse));
    assert_eq!(fights.unique_id, uid);
    let told = (bars.unique_id, bars.source, bars.flag, bars.hp, bars.mp);
    assert_eq!(told, (horse, 1, 7, Some(hp), Some(0)));

    world.mount_mut(uid).unwrap().hp = 1;
    strike(&mut world, mob, uid, bite);
    let sent = opcodes(&frames(&mut world, s));
    assert_eq!(sent, [0xB070, 0x30D0, 0x3016, 0x30C9, 0xB0CB]);
    assert_eq!(left(&world, uid), (239, None));

    strike(&mut world, mob, uid, bite);
    assert!(left(&world, uid).0 < 239);
}

/// A blow with a casting time that began at a horse finds nobody when the horse
/// is gone.
#[test]
fn a_blow_at_a_horse_does_not_land_on_who_got_off() {
    let (mut world, s, uid, _, mob) = hunted("500");
    let bite = world.refdata().monster_attacks(1933)[0];
    strike(&mut world, mob, uid, bite);
    dismount(&mut world, uid);
    frames(&mut world, s);
    steps(&mut world, STEPS_PER_SECOND);
    assert_eq!(opcodes(&frames(&mut world, s)), []);
    assert_eq!(left(&world, uid), (239, None));
}
