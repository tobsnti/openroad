//! The buff that a character has as long as another module says that it earns it.

use super::*;
use crate::registrar::Registrar;

/// The buff SKILL_TC_SILVER_BUFF_01, a row of the user's as [`learn`] takes it, under a number
/// that no module gives. It has no duration.
const SILVER: u32 = 60001;
const ROW: &str = "60001 812 1 1 0 0 1000 0 0 nbuf hst3 20";

/// Who has gold earns it.
fn earned(world: &World, uid: u32) -> &'static [u32] {
    match world.player(uid).unwrap().character.gold {
        0 => &[],
        _ => &[SILVER],
    }
}

/// The hero, who has some gold, and what it was told of its buffs and its speed in its first
/// second.
fn rich() -> (World, SessionId, u32, Vec<u16>) {
    let mut refdata = arena("");
    learn(&mut refdata, ROW);
    let hero = Character {
        gold: 1,
        ..character("Hero", 969.0, 1419.0)
    };
    let earns = |r: &mut Registrar| r.earned_buffs(&[SILVER], earned);
    let (mut world, entered) = shard(refdata, earns, vec![hero]);
    let (session, uid) = entered[0];
    let told = in_a_second(&mut world, session);
    (world, session, uid, told)
}

fn in_a_second(world: &mut World, session: SessionId) -> Vec<u16> {
    steps(world, 30);
    let mut told = opcodes(&frames(world, session));
    told.retain(|opcode| [0xB0BD, 0xB072, 0x30D0].contains(opcode));
    told
}

/// The hero asks to end it, in vain.
#[test]
fn an_earned_buff_runs_until_it_is_not_earned_any_more() {
    let (mut world, session, hero, told) = rich();
    assert_eq!(told, [0xB0BD, 0x30D0]);
    send(&mut world, session, cancel(SILVER, None));
    assert_eq!(in_a_second(&mut world, session), [0; 0]);
    world.player_mut(hero).unwrap().character.gold = 0;
    assert_eq!(in_a_second(&mut world, session), [0xB072, 0x30D0]);
}

#[test]
fn an_earned_buff_outlives_who_has_it() {
    let (mut world, session, hero, _) = rich();
    kill(&mut world, hero);
    assert_eq!(in_a_second(&mut world, session), [0; 0]);
}
