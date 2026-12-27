//! A leap: who casts it is at once where it asks to be, no further than the skill reaches,
//! and stays where it is if it may not go.

use glam::Vec2;
use packets::agent::ingame::{
    ActionCommand, ActionKind, ActionTarget, HitPosition, ObjectActionRequest, ObjectActionUpdate,
};
use packets::Packet;

use super::kill::novice;
use crate::features::testing::fight::{
    against, attack, cast, lair, learn, learn_one, over, MANGNYANG,
};
use crate::features::testing::{frames, send, steps, REGION};
use crate::ground::Ground;
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

/// SKILL_CH_LIGHTNING_GYEONGGONG_B_01, the first there is, for 10 MP.
const LEAP: &str = "114 261 1 2 0 0 5000 0 10 tele 500 100";

/// SKILL_CH_COLD_BINGBYEOK_A_01.
const WALL: &str = "99 246 1 2 1000 1000 10000 11 0 onff 5000 0 pw 7 824 0 11 0";

/// Hero, who knows both, at 969, 1419, with a Mangnyang beside him: the world of `refdata`,
/// his session and both uids.
fn ready(mut refdata: RefData) -> (World, SessionId, u32, u32) {
    let leap = learn_one(&mut refdata, LEAP, true);
    let skills = [vec![leap], learn(&mut refdata, WALL)].concat();
    against(refdata, Character { skills, ..novice() })
}

fn place(x: i32, z: i32) -> HitPosition {
    HitPosition {
        region: REGION,
        x,
        y: 0,
        z,
    }
}

fn to(x: i32, z: i32) -> ObjectActionRequest {
    let target = ActionTarget::Ground { place: place(x, z) };
    let ref_skill_id = 114;
    ObjectActionRequest::Execute(ActionCommand::CastSkill {
        ref_skill_id,
        target,
    })
}

/// Where the skill of `uid` brings it within `n` steps, as it is told, and where it is then.
fn goes(world: &mut World, s: SessionId, uid: u32, n: u64) -> (Option<HitPosition>, (f32, f32)) {
    let told = |(_, packet): (u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            kind: ActionKind::Teleport { to },
            source,
            target: 0,
            ..
        }) if source == uid => Some(to),
        _ => None,
    };
    let told = over(world, s, n).into_iter().find_map(told);
    let at = world.player(uid).unwrap().character.position;
    (told, (at.x, at.z))
}

/// Hero is at the place he asks for in one step, and pays. A place out of reach brings him
/// as far on the way there as the skill reaches.
#[test]
fn who_leaps_is_there_at_once() {
    let (mut world, s, hero, _) = ready(lair(MANGNYANG, "0"));
    let mp = world.player(hero).unwrap().character.mp;
    send(&mut world, s, to(969, 1479));
    let there = goes(&mut world, s, hero, 1);
    assert_eq!(there, (Some(place(969, 1479)), (969.0, 1479.0)));
    assert_eq!(world.player(hero).unwrap().character.mp, mp - 10);

    steps(&mut world, 150);
    send(&mut world, s, to(969, 1179));
    let there = goes(&mut world, s, hero, 1);
    assert_eq!(there, (Some(place(969, 1379)), (969.0, 1379.0)));
}

/// A wall 50 units from him ends the way.
#[test]
fn a_leap_ends_at_a_wall() {
    let mut refdata = lair(MANGNYANG, "0");
    let wall = [0.0, 1920.0].map(|x| Vec2::new(x, 1469.0));
    refdata.ground = Ground::flat(REGION, 0.0, vec![wall.into()]);
    let (mut world, s, hero, _) = ready(refdata);
    send(&mut world, s, to(969, 1509));
    let (told, (x, z)) = goes(&mut world, s, hero, 1);
    assert!(told.is_some() && x == 969.0);
    assert!((1460.0..1469.0).contains(&z), "{z}");
}

/// A leap waits behind his swing. It is refused without a place and to who holds a wall.
#[test]
fn a_leap_waits_and_may_be_refused() {
    let (mut world, s, hero, mob) = ready(lair(MANGNYANG, "0"));
    send(&mut world, s, attack(mob));
    steps(&mut world, 2);
    send(&mut world, s, to(969, 1479));
    assert_eq!(goes(&mut world, s, hero, 5).0, None);
    assert!(goes(&mut world, s, hero, 60).0.is_some());

    world.monster_mut(mob).unwrap().hp = 0;
    steps(&mut world, 150);
    frames(&mut world, s);
    let refused = |code| [(0xB070, vec![2, code, 0x30]), (0xB074, vec![2, 0])];
    let taken = [(0xB074, vec![1, 1])];
    send(&mut world, s, cast(114));
    steps(&mut world, 1);
    let nowhere = [&taken[..], &refused(0x06)].concat();
    assert_eq!(frames(&mut world, s), nowhere);

    send(&mut world, s, cast(99));
    steps(&mut world, 70);
    frames(&mut world, s);
    send(&mut world, s, to(969, 1419));
    steps(&mut world, 1);
    assert_eq!(frames(&mut world, s), [&taken[..], &refused(0x09)].concat());
}
