//! Whom the curse of a monster turns to stone.

use packets::agent::ingame::{ActionKind, ObjectActionUpdate, SkillEnd, SkillEvent};
use packets::agent::inventory::{InventoryMoveRequest, InventoryOperationRequest};
use packets::agent::prelude::{ItemUseRequest, MovementRequest};
use packets::Packet;

use super::super::blow::cast;
use super::super::target::{exposed, most_hp};
use super::kill::novice;
use crate::features::movement::api::mount;
use crate::features::testing::fight::{
    against, attack, cancel, lair, learn_for, over, refused, MANGNYANG,
};
use crate::features::testing::{frames, horse_row, send, steps, HORSE, REGION};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// MSKILL_TQ_WHITESNAKE_ATTACK03, by which White Snake turns those around her to stone, but for
/// four seconds, and it takes a tenth of their HP after one and after three.
const STONE: u32 = 12294;
const STONES: &str = "12294 0 1 2 1000 1000 2000 0 0 att 10 1300 12633 13983 100 \
    efr 1 1 250 20 0 24 dura 4000 stns 1000 10 2000 nbuf";

/// Hero next to a Mangnyang that begins to cast `stones`, a row of [`STONE`], on him, on a horse
/// or not: the world, its session, his uid and the monster's.
fn cursed(stones: &str, rides: bool) -> (World, SessionId, u32, u32) {
    let mut refdata = lair(MANGNYANG, "0");
    refdata.add_characters(&horse_row()).unwrap();
    learn_for(&mut refdata, stones, &[(21, "100")]);
    let (mut world, a, uid, mob) = against(refdata, novice());
    if rides {
        mount(&mut world, uid, HORSE, 983);
    }
    frames(&mut world, a);
    cast(&mut world, mob, STONE, uid);
    (world, a, uid, mob)
}

/// Whether the character `uid` of `session` goes when it is told to.
fn walks(world: &mut World, session: SessionId, uid: u32) -> bool {
    let at = |world: &World| world.player(uid).unwrap().character.position;
    let before = at(world);
    let away = MovementRequest::ToLocation {
        region: REGION,
        x: 1069,
        y: 0,
        z: 1419,
    };
    send(world, session, away);
    steps(world, 10);
    at(world) != before
}

/// The curse hits nobody. It comes when it is cast, takes its part of the most HP of who has
/// it, or of the horse under him, again and again, and ends [F OpenVSRO, e404152d5].
#[test]
fn a_curse_turns_to_stone() {
    for rides in [false, true] {
        let (mut world, a, uid, _) = cursed(STONES, rides);
        let (stone, most) = (world.mover(uid), most_hp(&world, uid));
        let seen = over(&mut world, a, 6 * STEPS_PER_SECOND).into_iter();
        let told = seen.filter_map(|(step, packet)| {
            let what = match packet {
                Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                    kind: ActionKind::None,
                    ..
                }) => "is cast",
                Packet::SkillEnd(SkillEnd::Success {
                    kind: ActionKind::None,
                    ..
                }) => "was cast",
                Packet::BuffAdd(added) if added.unique_id == stone => "comes",
                Packet::SkillEvent(SkillEvent::Damage { target, damage, .. }) => {
                    assert_eq!((target, damage), (stone, vec![most / 10]));
                    "takes"
                }
                Packet::BuffRemove(_) => "ends",
                _ => return None,
            };
            Some((step, what))
        });
        let second = |n| n * STEPS_PER_SECOND;
        let all = [
            (0, "is cast"),
            (second(1), "was cast"),
            (second(1), "comes"),
            (second(2), "takes"),
            (second(4), "takes"),
            (second(5) + 1, "ends"),
        ];
        assert_eq!(told.collect::<Vec<_>>(), all);
    }
}

/// A stone does not strike, walk, use anything or put anything on or off, nor can it end its
/// curse, and no monster strikes it [F OpenVSRO, e404152d5].
#[test]
fn a_stone_does_nothing_until_its_curse_ends() {
    let (mut world, a, uid, mob) = cursed(STONES, false);
    assert!(exposed(&world, mob, uid).is_some());
    steps(&mut world, STEPS_PER_SECOND);
    send(&mut world, a, cancel(STONE, None));
    assert!(exposed(&world, mob, uid).is_none());
    assert_eq!(refused(&mut world, a, attack(mob)), Some(0x3009));
    assert!(!walks(&mut world, a, uid));

    frames(&mut world, a);
    let potion = ItemUseRequest::Simple {
        slot: 13,
        type_id: 0x08EC,
    };
    send(&mut world, a, potion);
    let sword = InventoryMoveRequest {
        source: 6,
        target: 13,
        amount: 0,
    };
    send(&mut world, a, InventoryOperationRequest::Move(sword));
    let answers = [(0xB04C, vec![2, 0x3E, 0x18]), (0xB034, vec![2, 0x34, 0x18])];
    assert_eq!(frames(&mut world, a), answers);

    steps(&mut world, 5 * STEPS_PER_SECOND);
    assert!(exposed(&world, mob, uid).is_some());
    assert!(walks(&mut world, a, uid));
}

/// The undines breathe their stone ahead: it does not turn who has stepped aside in time.
#[test]
fn who_steps_aside_does_not_turn_to_stone() {
    let ahead = STONES.replace("efr 1 1 250 20", "fitp efr 1 3 20 3");
    for aside in [0.0, 60.0] {
        let (mut world, a, uid, _) = cursed(&ahead, false);
        world.player_mut(uid).unwrap().character.position.z += aside;
        steps(&mut world, 40);
        assert_eq!(walks(&mut world, a, uid), aside > 0.0);
    }
}
