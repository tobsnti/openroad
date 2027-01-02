//! A leap: who casts it is at once where it asks to be, or at the target it charges at, no
//! further than the skill reaches, and stays where it is if it may not go.

use glam::Vec2;
use packets::agent::ingame::{
    ActionCommand, ActionKind, ActionTarget, HitPosition, ObjectActionRequest, ObjectActionUpdate,
};
use packets::Packet;

use super::super::ailment::bring;
use super::states::ROOT;
use crate::features::testing::fight::{
    against, armed, attack, cast, fizzles, lair, learn, learn_for, learn_one, over, refused,
    MANGNYANG,
};
use crate::features::testing::{character, send, shard, steps, REGION};
use crate::ground::Ground;
use crate::layer::Layer;
use crate::refdata::RefData;
use crate::store::{Character, Position};
use crate::world::{SessionId, World};

/// SKILL_CH_LIGHTNING_GYEONGGONG_B_01, the first run there is, for 10 MP.
const RUN: &str = "114 261 1 2 0 0 5000 0 10 tele 500 100";

/// SKILL_EU_WIZARD_PSYCHICA_TELEPORT_A_01, for 10 MP.
const TELEPORT: &str = "10619 672 1 2 0 0 5000 0 10 tel2 500 100";

/// SKILL_EU_WARRIOR_FRENZYA_TOUNT_SPRINT_A_01, for 10 MP, which reaches 80 units, without what
/// it does besides its hit.
const CHARGE: &str = "8479 540 1 2 0 0 7000 0 10 att 5 46 111 136 0 mc 2 1 tel3 500 80";

/// SKILL_CH_COLD_BINGBYEOK_A_01.
const WALL: &str = "99 246 1 2 1000 1000 10000 11 0 onff 5000 0 pw 7 824 0 11 0";

/// Hero at `x`, 1419, who knows them all.
fn hero(refdata: &mut RefData, x: f32) -> Character {
    let mut skills = learn(refdata, WALL);
    skills.extend([RUN, TELEPORT].map(|line| learn_one(refdata, line, true)));
    skills.push(learn_for(refdata, CHARGE, &[(21, "80"), (22, "1")]));
    let hero = character("Hero", x, 1419.0);
    armed(Character { skills, ..hero })
}

/// [`hero`] with a Mangnyang at 979, 1419 in the world of `refdata`: his session and both uids.
fn ready(mut refdata: RefData, x: f32) -> (World, SessionId, u32, u32) {
    let hero = hero(&mut refdata, x);
    against(refdata, hero)
}

fn place(x: i32, z: i32) -> HitPosition {
    HitPosition {
        region: REGION,
        x,
        y: 0,
        z,
    }
}

fn casts(ref_skill_id: u32, target: ActionTarget) -> ObjectActionRequest {
    ObjectActionRequest::Execute(ActionCommand::CastSkill {
        ref_skill_id,
        target,
    })
}

fn to(skill: u32, x: i32, z: i32) -> ObjectActionRequest {
    casts(skill, ActionTarget::Ground { place: place(x, z) })
}

fn charge(target: u32) -> ObjectActionRequest {
    casts(8479, ActionTarget::Entity { unique_id: target })
}

/// The leap of `uid` within `n` steps, as the client of `session` is told of it, and where
/// `uid` is then.
fn goes(
    world: &mut World,
    session: SessionId,
    uid: u32,
    n: u64,
) -> (Option<ActionKind>, (f32, f32)) {
    let leap = |(_, packet): (u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            kind: kind @ ActionKind::Leap { .. },
            source,
            ..
        }) if source == uid => Some(kind),
        _ => None,
    };
    let leap = over(world, session, n + 1).into_iter().find_map(leap);
    let at = world.player(uid).unwrap().character.position;
    (leap, (at.x, at.z))
}

/// Hero is at the place he asks for in one step, and pays. A place out of reach brings him
/// as far on the way there as the skill reaches.
#[test]
fn who_leaps_is_there_at_once() {
    for (skill, runs) in [(114, true), (10619, false)] {
        let (mut world, s, hero, _) = ready(lair(MANGNYANG, "0"), 969.0);
        let ends = |x, z| {
            let leap = ActionKind::Leap {
                to: place(x, z),
                runs,
                damage: None,
            };
            (Some(leap), (x as f32, z as f32))
        };
        let mp = world.player(hero).unwrap().character.mp;
        send(&mut world, s, to(skill, 969, 1479));
        assert_eq!(goes(&mut world, s, hero, 1), ends(969, 1479));
        assert_eq!(world.player(hero).unwrap().character.mp, mp - 10);

        steps(&mut world, 150);
        send(&mut world, s, to(skill, 969, 1179));
        assert_eq!(goes(&mut world, s, hero, 1), ends(969, 1379));
    }
}

/// A wall 50 units from him ends the way, and so does the shut gate of a fortress.
#[test]
fn a_leap_ends_at_a_wall() {
    let wall = [0.0, 1920.0].map(|x| Vec2::new(x, 1469.0));
    let gate = Position::at(REGION, 969.0, 0.0, 1489.0);
    for skill in [114, 10619] {
        let walled = Ground::flat(REGION, 0.0, vec![wall.into()]);
        let gated = Ground::flat(REGION, 0.0, Vec::new()).with_floor(gate, 0.0, 0);
        let mut gated = gated.with_named_floor("gate", gate);
        gated.shut(Layer::SHARED, "gate", true);
        for ground in [walled, gated] {
            let mut refdata = lair(MANGNYANG, "0");
            refdata.ground = ground;
            let (mut world, s, hero, _) = ready(refdata, 969.0);
            send(&mut world, s, to(skill, 969, 1519));
            let (leap, (x, z)) = goes(&mut world, s, hero, 1);
            assert!(leap.is_some() && x == 969.0);
            assert!((1460.0..1469.0).contains(&z), "{z}");
        }
    }
}

/// A leap waits behind his swing.
#[test]
fn a_leap_waits_for_the_swing() {
    let (mut world, s, hero, mob) = ready(lair(MANGNYANG, "0"), 969.0);
    send(&mut world, s, attack(mob));
    steps(&mut world, 2);
    send(&mut world, s, to(114, 969, 1479));
    assert_eq!(goes(&mut world, s, hero, 5).0, None);
    assert!(goes(&mut world, s, hero, 60).0.is_some());
}

/// A charge kills its target and yet ends where the bodies of both met, of 4 and 6 units. From
/// as far off as the skill reaches past them it goes no further than that.
#[test]
fn a_charge_strikes_and_ends_at_its_target() {
    for (from, end) in [(919.0, 969.0), (889.5, 969.5)] {
        let (mut world, s, hero, mob) = ready(lair(MANGNYANG, "0"), from);
        world.monster_mut(mob).unwrap().hp = 1;
        send(&mut world, s, charge(mob));
        let (leap, there) = goes(&mut world, s, hero, 1);
        let Some(ActionKind::Leap {
            to,
            runs: true,
            damage: Some(damage),
        }) = leap
        else {
            panic!("{leap:?}")
        };
        assert_eq!((to, there), (place(969, 1419), (end, 1419.0)));
        let [struck] = &damage.entities[..] else {
            panic!("{damage:?}")
        };
        assert!(struck.target == mob && struck.hits[0].killing_blow);
    }
}

/// Who sees Hero, but not the Mangnyang, is told where he goes too.
#[test]
fn everybody_who_sees_him_sees_where_he_charges() {
    let mut refdata = lair(MANGNYANG, "0");
    let hero = hero(&mut refdata, 919.0);
    let cast = vec![hero, character("Other", 600.0, 1419.0)];
    let (mut world, cast) = shard(refdata, |_| {}, cast);
    let [(s, hero), (other, _)] = cast[..] else {
        panic!("both are in the game")
    };
    let mob = world.monsters().next().unwrap().0;
    assert!(world.knows(other, hero) && !world.knows(other, mob));
    send(&mut world, s, charge(mob));
    assert!(goes(&mut world, other, hero, 1).0.is_some());
}

/// A run or a charge without where to go is taken and ends without a code, and so does a blow at
/// nobody [F OpenVSRO, e404152d5].
#[test]
fn a_leap_to_nowhere_only_begins_and_ends() {
    let (mut world, s, hero, _) = ready(lair(MANGNYANG, "0"), 919.0);
    let blow = ObjectActionRequest::Execute(ActionCommand::Attack(ActionTarget::None));
    for asked in [cast(114), cast(10619), cast(8479), blow] {
        assert!(fizzles(&mut world, s, asked.clone()), "{asked:?}");
    }
    let at = world.player(hero).unwrap().character.position;
    assert_eq!((at.x, at.z), (919.0, 1419.0));
}

/// A run is refused if it is to go to a monster, a charge if there is a wall between, and every
/// leap to who holds one.
#[test]
fn a_leap_is_refused() {
    let mut refdata = lair(MANGNYANG, "0");
    let wall = [0.0, 1920.0].map(|z| Vec2::new(949.0, z));
    refdata.ground = Ground::flat(REGION, 0.0, vec![wall.into()]);
    let (mut world, s, hero, mob) = ready(refdata, 919.0);
    let to_it = casts(114, ActionTarget::Entity { unique_id: mob });
    assert_eq!(refused(&mut world, s, to_it), Some(0x3006));
    assert_eq!(refused(&mut world, s, charge(mob)), Some(0x3010));

    send(&mut world, s, cast(99));
    steps(&mut world, 70);
    for leap in [to(114, 919, 1479), to(10619, 919, 1479), charge(mob)] {
        assert_eq!(refused(&mut world, s, leap), Some(0x3009));
    }
    let at = world.player(hero).unwrap().character.position;
    assert_eq!((at.x, at.z), (919.0, 1419.0));
}

/// A root holds who would run or charge, but nobody who teleports.
#[test]
fn only_a_teleport_leaps_out_of_a_root() {
    let mut refdata = lair(MANGNYANG, "0");
    let root = learn(&mut refdata, ROOT)[0];
    let (mut world, s, hero, mob) = ready(refdata, 919.0);
    bring(&mut world, mob, hero, root, 1);
    for (leap, error) in [
        (to(114, 919, 1479), Some(0x3009)),
        (charge(mob), Some(0x3009)),
        (to(10619, 919, 1479), None),
    ] {
        assert_eq!(refused(&mut world, s, leap), error);
    }
    assert_eq!(world.player(hero).unwrap().character.position.z, 1479.0);
}
