//! The link that gives its caster a part of the hits of whom it is on.

use super::others::{cast, of};
use crate::features::testing::fight::{arena, armed, learn_for, learn_one, refused, MANGNYANG};
use crate::features::testing::{character, send, shard, steps};
use crate::store::Character;
use crate::world::{SessionId, World};

/// SKILL_EU_BARD_BATTLAA_MPSTEAL_A_01, here with the sword, for no MP and for at most 100.
const SWITCH: &str = "30198 853 1 2 0 1500 1500 0 0 lnks 15 700 0 0 lks2 dura 20000 \
    lkdh 0 50 100 getv BDMD";

/// Whom it goes to: within 150 units, by its row to foes as to friends.
const WHOM: [(usize, &str); 6] = [
    (21, "150"),
    (22, "1"),
    (27, "1"),
    (28, "1"),
    (29, "1"),
    (30, "1"),
];

/// Attacks that take 130 and 300, whatever the defense.
const NOISES: [&str; 2] = [
    "1 1 1 2 0 100 0 0 0 pdmg 130",
    "3 3 1 2 0 100 0 0 0 pdmg 300",
];

/// Hero, who learned [`NOISES`], and two bards, who learned [`SWITCH`] and have 10 MP, beside a
/// Mangnyang: the world, their sessions and uids, and hers.
fn band() -> (World, [(SessionId, u32); 3], u32) {
    let mut refdata = arena(MANGNYANG);
    let switch = learn_for(&mut refdata, SWITCH, &WHOM);
    let noises = NOISES.map(|noise| learn_one(&mut refdata, noise, true));
    let bard = |name, x| Character {
        skills: vec![switch],
        mp: 10,
        ..armed(character(name, x, 1419.0))
    };
    let hero = Character {
        skills: noises.to_vec(),
        ..armed(character("Hero", 969.0, 1419.0))
    };
    let all = vec![hero, bard("First", 989.0), bard("Second", 999.0)];
    let (world, all) = shard(refdata, |_| {}, all);
    let mangnyang = world.monsters().next().unwrap().0;
    (world, all.try_into().expect("three characters"), mangnyang)
}

/// The MP that the bards get when Hero, whom the first `ties` of them tied to themselves,
/// strikes one who has `hp` with the skill `noise`.
fn fed(ties: usize, noise: u32, hp: u32) -> [u32; 2] {
    let (mut world, [hero, bards @ ..], mangnyang) = band();
    for (bard, _) in &bards[..ties] {
        send(&mut world, *bard, cast(30198, hero.1));
    }
    steps(&mut world, 3);
    world.monster_mut(mangnyang).unwrap().hp = hp;
    send(&mut world, hero.0, cast(noise, mangnyang));
    steps(&mut world, 5);
    bards.map(|(_, uid)| of(&mut world, uid).mp - 10)
}

/// A bard gets half of what whom it tied to itself takes off an enemy as MP, but no more than
/// its skill says, and two get a quarter each. A hit that kills takes what was left
/// [F OpenVSRO, e404152d5].
#[test]
fn a_bard_gets_mp_of_the_hits_of_whom_it_tied() {
    assert_eq!(fed(0, 1, 9000), [0, 0]);
    assert_eq!(fed(1, 1, 9000), [65, 0]);
    assert_eq!(fed(1, 3, 9000), [100, 0]);
    assert_eq!(fed(1, 1, 41), [20, 0]);
    assert_eq!(fed(2, 1, 9000), [32, 32]);
}

/// It goes to who is no foe, but not to a monster nor its caster (0x3006), to as many as the
/// bard likes, to each once (0x300C), and also to who has that of another bard
/// [F OpenVSRO, e404152d5].
#[test]
fn a_bard_ties_as_many_as_it_likes() {
    let (mut world, [hero, first, second], mangnyang) = band();
    for (bard, target, code) in [
        (first, mangnyang, Some(0x3006)),
        (first, first.1, Some(0x3006)),
        (first, hero.1, None),
        (first, hero.1, Some(0x300C)),
        (first, second.1, None),
        (second, hero.1, None),
    ] {
        let refused = refused(&mut world, bard.0, cast(30198, target));
        assert_eq!(refused, code, "{target}");
        steps(&mut world, 60);
    }
}
