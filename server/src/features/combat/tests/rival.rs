//! Characters in the suits of the jobs: a thief against who is none.

use packets::agent::entity_spawn::SpawnKind;
use packets::agent::job::{Job, JobProgress};

use super::foes::{crowd, refused, OF_17};
use super::kill::levels;
use crate::companion::entity;
use crate::features::jobs::{earned, has_job, trades_safely};
use crate::features::testing::fight::attack;
use crate::features::testing::scene::TRADE_GOOD;
use crate::features::testing::transport::{
    add_trade_good, add_transport, call_transport, transport_is_out, SUITS,
};
use crate::features::testing::{frames, send, steps};
use crate::outfit::SUIT_SLOT;
use crate::store::Item;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

const NEW: JobProgress = JobProgress {
    level: 1,
    experience: 0,
};

/// Characters 5 units apart in `suits` and in no cape, who may fight.
fn suited(suits: &[u32]) -> (World, Vec<(SessionId, u32)>) {
    let mut refdata = levels();
    refdata.add_levels(OF_17).unwrap();
    add_transport(&mut refdata, "1");
    add_trade_good(&mut refdata);
    let (mut world, cast) = crowd(refdata, &[], &vec![0; suits.len()]);
    for (&(_, uid), suit) in cast.iter().zip(suits) {
        let worn = &mut world.player_mut(uid).unwrap().character.equipment;
        worn.push(Item::one(SUIT_SLOT, *suit));
    }
    (world, cast)
}

/// A thief of level 16 kills a trader of level 17, and a trader of level 17 a thief of level
/// 16: each time 6 times the 376 EXP of a monster of level 16 are lost, and 3 times won.
#[test]
fn who_kills_a_foe_of_its_job_gains_by_it() {
    let [trader, thief, _] = SUITS;
    for (suits, levels) in [([thief, trader], [16, 17]), ([trader, thief], [17, 16])] {
        let (mut world, cast) = suited(&suits);
        for ((_, uid), level) in cast.iter().zip(levels) {
            let c = &mut world.player_mut(*uid).unwrap().character;
            (c.level, c.max_level, c.exp) = (level, level, 10_000);
        }
        let [(winner, a), (loser, b)] = cast[..] else {
            panic!("two characters");
        };
        world.player_mut(b).unwrap().character.hp = 1;
        send(&mut world, winner, attack(b));
        world.step();
        assert!(frames(&mut world, loser).contains(&(0x3011, vec![1])));
        let exp = |uid| world.player(uid).unwrap().character.exp;
        assert_eq!([exp(a), exp(b)], [10_000 + 3 * 376, 10_000 - 6 * 376]);
    }
}

/// The record of a transport names the job of its owner while that one wears the suit, and
/// else none [F OpenVSRO, e404152d5].
#[test]
fn a_transport_shows_the_suit_of_its_owner() {
    let (mut world, cast) = suited(&SUITS[..1]);
    let transport = transport_is_out(&mut world, cast[0], Vec::new());
    for job in [1, 4] {
        let shown = world.companion(transport).unwrap();
        let SpawnKind::Cos { owner_bytes, .. } = entity(transport, shown, &world).kind else {
            panic!("a transport is a COS");
        };
        assert_eq!(owner_bytes, Some((job, Some(0), None)));
        let c = &mut world.player_mut(cast[0].1).unwrap().character;
        c.equipment.retain(|worn| worn.slot != SUIT_SLOT);
    }
}

/// The transport of a trader is struck for it by a thief, until it is dead, but not by its
/// owner, nor by a hunter below level 20, for which the trader is no foe.
#[test]
fn a_foe_strikes_the_transport_of_a_trader() {
    let [trader, thief, hunter] = SUITS;
    let (mut world, cast) = suited(&[trader, thief, hunter]);
    let transport = transport_is_out(&mut world, cast[0], Vec::new());
    let [trader, thief, hunter] = [0, 1, 2].map(|at| cast[at].0);
    for (friend, code) in [(trader, 0x3006), (hunter, 0x3016)] {
        assert_eq!(refused(&mut world, friend, attack(transport)), Some(code));
    }
    let hp = world.companion(transport).unwrap().hp;
    assert_eq!(refused(&mut world, thief, attack(transport)), None);
    assert!(world.companion(transport).unwrap().hp < hp);
    world.companion_mut(transport).unwrap().hp = 1;
    steps(&mut world, 3 * STEPS_PER_SECOND);
    let dead = world.companion(transport).is_none_or(|pet| pet.hp == 0);
    assert!(dead);
}

/// From level 20 on, where anybody may be struck, a hunter still leaves a trader alone
/// [F OpenVSRO, e404152d5].
#[test]
fn a_hunter_never_strikes_a_trader() {
    let [trader, _, hunter] = SUITS;
    let (mut world, cast) = suited(&[hunter, trader]);
    for (_, uid) in &cast {
        world.player_mut(*uid).unwrap().character.level = 20;
    }
    let strikes = attack(cast[1].1);
    assert_eq!(refused(&mut world, cast[0].0, strikes), Some(0x3006));
}

/// A thief learns for its job by the blow that kills the transport of a trader, on its own legs
/// or under that one: 75 at the level of both, which is worth so much.
#[test]
fn a_thief_learns_by_the_transport_it_kills() {
    let [trader, thief, _] = SUITS;
    for is_ridden in [false, true] {
        let (mut world, cast) = suited(&[trader, thief]);
        let [owner, (session, uid)] = cast[..] else {
            panic!("two characters");
        };
        let target = if is_ridden {
            call_transport(&mut world, owner);
            world.mount_mut(owner.1).unwrap().hp = 1;
            owner.1
        } else {
            let transport = transport_is_out(&mut world, owner, Vec::new());
            world.companion_mut(transport).unwrap().hp = 1;
            transport
        };
        world.act(|world| has_job(world, uid, Job::Thief, NEW));
        assert_eq!(refused(&mut world, session, attack(target)), None);
        assert_eq!(earned(&world, uid), 75);
    }
}

/// No thief strikes a trader on a safe trade or its transport, nor does that one strike a
/// thief. A hunter still does [F OpenVSRO, e404152d5].
#[test]
fn a_thief_leaves_a_safe_trade_alone() {
    let (mut world, cast) = suited(&SUITS);
    let goods = vec![Item::new(0, TRADE_GOOD, 1)];
    let transport = transport_is_out(&mut world, cast[0], goods);
    let [(trader, uid), (thief, foe), (hunter, _)] = cast[..] else {
        panic!("three characters");
    };
    world.act(|world| {
        has_job(world, uid, Job::Trader, NEW);
        trades_safely(world, uid);
    });
    for target in [uid, transport] {
        assert_eq!(refused(&mut world, thief, attack(target)), Some(0x3024));
    }
    assert_eq!(refused(&mut world, trader, attack(foe)), Some(0x3006));
    assert_eq!(refused(&mut world, hunter, attack(foe)), None);
}
