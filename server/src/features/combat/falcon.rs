//! The falcon of an archer ([`Falcon`]): it strikes whom its master fights.
//!
//! Idea: it is a buff, and each attack of its master shows it a target ([`shows`]). For as
//! long as it rests between two blows it strikes that one, and then waits for the next
//! attack. Its blows are no hits of a skill: nobody blocks them, none is critical, and they
//! bring no state [F OpenVSRO, e404152d5].
//!
//! [`Falcon`]: crate::refdata::Falcon

use std::collections::BTreeMap;

use packets::agent::ingame::{FalconStrike, BARS_SOURCE_DAMAGE};
use packets::Packet;

use super::attack::{lost, resolve, seeing_both};
use super::blow::{self, Toll};
use super::{ailment, damage, target};
use crate::features::buff::api as buff;
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::tick::{steps, Stage};
use crate::values;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Falcons>();
    r.timer(Stage::Combat, step);
    r.on_leave(|world, uid| {
        world.state_mut::<Falcons>().0.remove(&uid);
    });
}

/// By the character that called it.
#[derive(Default)]
struct Falcons(BTreeMap<u32, Hunt>);

#[derive(Clone, Copy)]
struct Hunt {
    target: u32,
    /// The step its master attacked that last.
    since: u64,
    /// The step it may strike next.
    ready: u64,
}

/// `uid` attacks `target` from here, and so does its falcon, if it has one.
pub(super) fn shows(world: &mut World, uid: u32, target: u32) {
    if buff::falcon(world, uid).is_none() {
        return;
    }
    let since = world.steps();
    let hunts = &mut world.state_mut::<Falcons>().0;
    let ready = hunts.get(&uid).map_or(since, |hunt| hunt.ready);
    let hunt = Hunt {
        target,
        since,
        ready,
    };
    hunts.insert(uid, hunt);
}

/// Each step: the falcons that are ready strike.
fn step(world: &mut World) {
    let now = world.steps();
    let hunts = world.state::<Falcons>().0.iter();
    let hunts: Vec<_> = hunts.map(|(uid, hunt)| (*uid, *hunt)).collect();
    for (uid, hunt) in hunts {
        let Some((falcon, instance)) = buff::falcon(world, uid) else {
            world.state_mut::<Falcons>().0.remove(&uid);
            continue;
        };
        let every = steps(falcon.every_ms);
        let there = target::aim(world, uid, hunt.target, None).is_some();
        if now < hunt.ready || now > hunt.since + every || !there {
            continue;
        }
        let ready = now + every;
        let hunts = &mut world.state_mut::<Falcons>().0;
        hunts.insert(uid, Hunt { ready, ..hunt });
        strike(world, uid, hunt.target, falcon.power, instance);
    }
}

/// The falcon that the buff `instance` of `uid` called strikes `target` with `power`, which
/// the mastery of its master's weapon grows. What it deals counts for its master.
fn strike(world: &mut World, uid: u32, target: u32, power: u32, instance: u32) {
    let own = resolve(world, uid, None).and_then(|basic| basic.masteries);
    let master = &world.player(uid).expect("it has a falcon").character;
    let growth = own.map_or(1.0, |pair| values::growth(&master.masteries, pair));
    let power = values::grown(power as f32, growth);
    let guard = target::guard(world, target, &AttackSkill::default());
    let dealt = damage::fixed(power, &guard, world.chance()).max(1);
    let hp = target::hp(world, target);
    let dealt = dealt.min(*hp);
    *hp -= dealt;
    let kills = if *hp == 0 { FalconStrike::KILLS } else { 0 };
    let told = FalconStrike {
        instance,
        target: world.mover(target),
        damage: dealt.min(0x7FFF) as u16 | kills,
    };
    let both = seeing_both(world, uid, Some(target));
    world.broadcast(&both, Packet::FalconStrike(told));
    ailment::rouse(world, target, 1, false);
    let toll = Toll::plain(dealt);
    if world.monster(target).is_some() {
        return lost(world, uid, target, &toll, BARS_SOURCE_DAMAGE);
    }
    blow::hurt(world, target, 0, toll, uid);
}
