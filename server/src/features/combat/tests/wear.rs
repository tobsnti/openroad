//! A fight wears the weapon down until it breaks, and the armour too.

use super::{against, hero, TIGER};
use crate::features::combat::blow::strike;
use crate::features::combat::wear::{self, Hits};
use crate::features::testing::fight::{arena, attack, sword};
use crate::features::testing::{frames, opcodes, send, steps};
use crate::refdata::{AttackSkill, Cast};
use crate::store::Item;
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

fn hits(struck: u32, blocked: u32) -> Hits {
    Hits { struck, blocked }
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
        wear::weapon(&mut world, uid, hits(0, 2));
    }
    assert_eq!(worn(&world, uid), 0);
    for _ in 0..1000 {
        wear::weapon(&mut world, uid, hits(2, 0));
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

/// The slots of the armour and the shield.
const ARMOUR: [u8; 7] = [0, 1, 2, 3, 4, 5, 7];

/// Hero beside the Tiger Woman, with something of 1000 durability in each slot
/// of [`ARMOUR`]; what it is does not matter.
fn in_armour() -> (World, SessionId, u32, u32) {
    let (mut world, s, uid, tiger) = with_a_sword(1000);
    let hero = &mut world.player_mut(uid).unwrap().character;
    let sword = hero.equipment[0].ref_id;
    hero.equipment = ARMOUR.map(|slot| Item::one(slot, sword)).into();
    (world, s, uid, tiger)
}

/// 1000 blows of one hit take 132 points, give or take three times the 11 they
/// scatter, and some off each piece. 50 hits take one for sure, and so show whom
/// they ask first: nobody loses it where that slot is empty. 50 blocked ones take
/// it off the shield.
#[test]
fn a_blow_costs_one_piece_a_point_and_a_block_the_shield_another() {
    let (mut world, _, uid, _) = in_armour();
    let taken = |world: &World| -> Vec<u32> {
        let worn = &world.player(uid).unwrap().character.equipment;
        worn.iter().map(|item| item.wear).collect()
    };
    for _ in 0..1000 {
        wear::armour(&mut world, uid, hits(1, 0));
    }
    let before = taken(&world);
    let lost: u32 = before.iter().sum();
    assert!((99..=165).contains(&lost), "{before:?}");
    assert!(!before.contains(&0), "{before:?}");

    wear::armour(&mut world, uid, hits(50, 50));
    let mut after = before;
    after[0] += 1;
    after[6] += 1;
    assert_eq!(taken(&world), after);
    let hero = &mut world.player_mut(uid).unwrap().character;
    hero.equipment.remove(0);
    wear::armour(&mut world, uid, hits(50, 0));
    assert_eq!(taken(&world), after[1..]);
}

/// The loss is told between the hits and what they leave of the HP, whether
/// they come with the blow or land later (3 of 3) [V capture, peer vSRO].
#[test]
fn what_the_armour_loses_is_told_before_the_hp() {
    for casting_ms in [0, 100] {
        let (mut world, s, uid, tiger) = in_armour();
        let skill = AttackSkill {
            hits: 50,
            cast: Cast {
                casting_ms,
                ..Cast::default()
            },
            ..AttackSkill::default()
        };
        strike(&mut world, tiger, uid, skill);
        steps(&mut world, 4);
        let seen = opcodes(&frames(&mut world, s));
        let blow: &[u16] = match casting_ms {
            0 => &[0xB070],
            _ => &[0xB070, 0xB071],
        };
        assert_eq!(seen, [blow, &[0x30BF, 0x3052, 0x3057]].concat());
    }
}
