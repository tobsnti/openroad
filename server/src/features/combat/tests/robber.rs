//! Robbers: who may strike them, and what it costs to be killed by one.

use super::super::death::cause;
use super::super::penalty::lose;
use super::hero;
use crate::features::testing::fight::{add_robbers, armed, attack, lair, HUNTER, MANGNYANG, THIEF};
use crate::features::testing::transport::{add_transport, SUITS};
use crate::features::testing::{frames, send, shard, steps};
use crate::outfit::SUIT_SLOT;
use crate::store::{Character, Item};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// `hero` in the suit `suit` if any beside a Mangnyang, a thief and a hunter: its session
/// and uid, and theirs.
fn among(hero: Character, suit: Option<u32>) -> (World, (SessionId, u32), [u32; 3]) {
    let mut refdata = lair(MANGNYANG, "0");
    add_robbers(&mut refdata);
    add_transport(&mut refdata, "1");
    let rows = "16\t127840\t1\t0\t0\t10\r\n17\t161798\t1\t0\t0\t20";
    refdata.add_levels(rows).unwrap();
    for model in [THIEF, HUNTER] {
        let row = format!("{model}\t25000\t975.0\t0.0\t1419.0\r\n");
        refdata.add_npcs(&row).unwrap();
    }
    let mut hero = armed(hero);
    hero.equipment
        .extend(suit.map(|suit| Item::one(SUIT_SLOT, suit)));
    let (world, who) = shard(refdata, |_| {}, vec![hero]);
    let of = |model| {
        let mut monsters = world.monsters();
        monsters.find(|(_, m)| m.ref_id == model).unwrap().0
    };
    let monsters = [1933, THIEF, HUNTER].map(of);
    (world, who[0], monsters)
}

/// Traders and hunters strike a thief, thieves a hunter, and who wears no suit neither.
#[test]
fn only_its_foes_strike_a_robber() {
    let [trader, thief, hunter] = SUITS.map(Some);
    let suits = [
        (None, [false, false]),
        (trader, [true, false]),
        (thief, [false, true]),
        (hunter, [true, false]),
    ];
    for (suit, may) in suits {
        let (mut world, (session, _), [_, robbers @ ..]) = among(hero(), suit);
        for (robber, may) in robbers.into_iter().zip(may) {
            let hp = world.monster(robber).unwrap().hp;
            send(&mut world, session, attack(robber));
            steps(&mut world, 3 * STEPS_PER_SECOND);
            let refused = (0xB070, vec![2, 0x06, 0x30]);
            assert_eq!(frames(&mut world, session).contains(&refused), !may);
            assert_eq!(world.monster(robber).unwrap().hp < hp, may);
        }
    }
}

/// At level 17, where a monster gives 20 EXP, any takes 2,000 EXP from a trader, but a thief
/// of level 16, where one gives 10, no more than 60. From who is no foe of its the thief takes
/// half of what the others do.
#[test]
fn a_thief_among_the_monsters_takes_little_exp() {
    for (suit, left) in [
        (Some(SUITS[0]), [3_000, 4_940, 3_000]),
        (None, [3_000, 4_000, 3_000]),
    ] {
        let hero = Character {
            level: 17,
            max_level: 17,
            exp: 5_000,
            ..hero()
        };
        let (mut world, (_, uid), monsters) = among(hero, suit);
        for (by, left) in monsters.into_iter().zip(left) {
            world.player_mut(uid).unwrap().character.exp = 5_000;
            let cause = cause(&world, uid, by);
            lose(&mut world, uid, by, cause);
            assert_eq!(world.player(uid).unwrap().character.exp, left);
        }
    }
}
