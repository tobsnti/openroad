//! A wall or a floor between Hero and the Mangnyang that he attacks.

use glam::Vec2;
use packets::agent::ingame::{ActionCommand, ActionTarget, ObjectActionRequest};

use super::hero;
use crate::features::testing::fight::{against, arena, attack, learn};
use crate::features::testing::{frames, opcodes, send, steps, REGION};
use crate::ground::Ground;
use crate::store::{Character, Position};
use crate::world::{SessionId, World};

/// An attack skill that strikes at once.
const SKILL: &str = "4 1 1 2 0 1100 3000 0 0 att 5 160 64 78 160";

/// Hero, who knows [`SKILL`], with a wall `wall` units east of him, across the
/// whole region, and a Mangnyang `mob` units east of him: his session and the
/// Mangnyang's uid.
fn walled(wall: f32, mob: f32) -> (World, SessionId, u32) {
    let from = hero().position.x;
    let mut refdata = arena(&format!("1933\t{REGION}\t{}\t0.0\t1419.0\r\n", from + mob));
    let skills = learn(&mut refdata, SKILL);
    let wall = [0.0, 1920.0].map(|z| Vec2::new(from + wall, z));
    refdata.ground = Ground::flat(REGION, 0.0, vec![wall.into()]);
    let (world, s, _, mob) = against(refdata, Character { skills, ..hero() });
    (world, s, mob)
}

/// "Cannot attack due to an obstacle.", and the attack is over.
fn barred() -> [(u16, Vec<u8>); 2] {
    [(0xB070, vec![2, 0x10, 0x30]), (0xB074, vec![2, 0])]
}

/// Hero asks to swing at the Mangnyang far beyond the wall. He is refused at
/// once and does not set out.
#[test]
fn a_swing_at_what_is_out_of_sight_is_refused_from_afar() {
    let (mut world, s, mob) = walled(50.0, 200.0);
    send(&mut world, s, attack(mob));
    steps(&mut world, 2);
    let taken = [(0xB074, vec![1, 1])];
    assert_eq!(frames(&mut world, s), [&taken[..], &barred()].concat());
}

/// Hero asks for a skill on the Mangnyang right beyond the wall. He runs into
/// reach, before the wall, and is refused there.
#[test]
fn a_skill_is_refused_in_reach_of_what_is_out_of_sight() {
    let (mut world, s, mob) = walled(50.0, 51.0);
    let skill = ObjectActionRequest::Execute(ActionCommand::CastSkill {
        ref_skill_id: 4,
        target: ActionTarget::Entity { unique_id: mob },
    });
    send(&mut world, s, skill);
    steps(&mut world, 1);
    assert_eq!(opcodes(&frames(&mut world, s)), [0xB074, 0xB021]);
    steps(&mut world, 30);
    assert_eq!(frames(&mut world, s), barred());
}

/// The Mangnyang stands right before the wall, which hides nothing. After
/// Hero's first swing it is on the other side: there is no second one.
#[test]
fn a_wall_counts_only_in_between() {
    let (mut world, s, mob) = walled(10.1, 10.0);
    send(&mut world, s, attack(mob));
    steps(&mut world, 1);
    let mut struck = frames(&mut world, s).into_iter();
    assert!(struck.any(|(opcode, body)| opcode == 0xB070 && body[0] == 1));
    world.monster_mut(mob).unwrap().position.x += 0.2;
    steps(&mut world, 40);
    let seen = frames(&mut world, s);
    assert_eq!(seen[seen.len() - 2..], barred());
}

/// The Mangnyang is 5 units away and 140 below him. On the land that is a steep slope,
/// and he swings at it; in a dungeon it is on another floor, and he is refused.
#[test]
fn a_floor_hides_what_is_below_it() {
    let from = hero().position;
    for (region, hidden) in [(REGION, false), (0x8001, true)] {
        let (id, x, z) = (region as i16, from.x + 5.0, from.z);
        let mut refdata = arena(&format!("1933\t{id}\t{x}\t-140.0\t{z}\r\n"));
        let position = Position { region, ..from };
        if hidden {
            let floor = Ground::default().with_floor(position, from.y, 8);
            refdata.ground = floor.with_floor(position, -140.0, 8);
        }
        let hero = Character { position, ..hero() };
        let (mut world, s, _, mob) = against(refdata, hero);
        send(&mut world, s, attack(mob));
        steps(&mut world, 2);
        assert_eq!(
            frames(&mut world, s).ends_with(&barred()),
            hidden,
            "{region}"
        );
    }
}
