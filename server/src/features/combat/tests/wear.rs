//! A fight wears the weapon down until it breaks.

use super::{against, hero, TIGER};
use crate::features::combat::wear;
use crate::features::testing::fight::{arena, attack, sword};
use crate::features::testing::{frames, send, steps};
use crate::world::{SessionId, World};

/// Hero beside the Tiger Woman, whom he does not kill, with a sword of 1000
/// durability of which `left` is left: his session, his uid and hers.
fn with_a_sword(left: u32) -> (World, SessionId, u32, u32) {
    let mut refdata = arena(TIGER);
    refdata.add_items(&sword("1000")).unwrap();
    let (mut world, s, uid, tiger) = against(refdata, hero());
    let hero = &mut world.player_mut(uid).unwrap().character;
    hero.equipment[0].wear = 1000 - left;
    (world, s, uid, tiger)
}

fn worn(world: &World, uid: u32) -> u32 {
    world.player(uid).unwrap().character.equipment[0].wear
}

/// 1000 swings of two hits, 4 % each, take 40 points, give or take three times
/// the 6 they scatter. A swing that was blocked whole takes none.
#[test]
fn a_hit_in_fifty_costs_the_weapon_a_point() {
    let (mut world, _, uid, _) = with_a_sword(1000);
    for _ in 0..1000 {
        wear::weapon(&mut world, uid, 0);
    }
    assert_eq!(worn(&world, uid), 0);
    for _ in 0..1000 {
        wear::weapon(&mut world, uid, 2);
    }
    let lost = worn(&world, uid);
    assert!((22..=58).contains(&lost), "{lost}");
}

/// The last two points of the sword. Each loss is told after its swing (0x3052);
/// with the last one go the sword's values, told before it (0x303D), and the
/// attack, for 0x300F [V capture, peer vSRO: 2026-08-19T13:38:53 and 13:54:14].
/// Another attack is taken and refused as it starts, as 234 of 234 were.
#[test]
fn a_weapon_that_breaks_ends_the_attack_and_the_next_one() {
    let (mut world, s, uid, tiger) = with_a_sword(2);
    send(&mut world, s, attack(tiger));
    let mut seen = Vec::new();
    // Both are gone after 50 swings of 39 steps, on average.
    for _ in 0..500 * 39 {
        steps(&mut world, 1);
        seen.extend(frames(&mut world, s));
        if seen.ends_with(&[(0xB074, vec![2, 0])]) {
            break;
        }
    }
    let swing = |frame: &(u16, Vec<u8>)| frame.0 == 0xB070 && frame.1[0] == 1;
    let of_the_sword = |frame: &(u16, Vec<u8>)| matches!(frame.0, 0x3052 | 0x303D);
    let first = seen.iter().position(of_the_sword).expect("it loses one");
    assert_eq!(seen[first], (0x3052, vec![6, 1, 0, 0, 0]));
    assert!(swing(&seen[first - 1]));
    let [.., last_swing, values, loss, refused, ended] = &seen[..] else {
        panic!("{seen:x?}");
    };
    assert!(swing(last_swing) && values.0 == 0x303D);
    assert_eq!(*loss, (0x3052, vec![6, 0, 0, 0, 0]));
    let broken = (0xB070, vec![2, 0x0F, 0x30]);
    assert_eq!((refused, ended), (&broken, &(0xB074, vec![2, 0])));
    assert_eq!(worn(&world, uid), 1000);

    send(&mut world, s, attack(tiger));
    steps(&mut world, 1);
    let mut answers = frames(&mut world, s);
    answers.retain(|(opcode, _)| matches!(opcode, 0xB070 | 0xB074));
    let taken = (0xB074, vec![1, 1]);
    assert_eq!(answers, [taken, broken, (0xB074, vec![2, 0])]);
}
