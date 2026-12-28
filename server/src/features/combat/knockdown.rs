//! Hits that knock down (`'ko'`). Who is hit so slides away from the attacker and lies on the
//! ground for a while. It does nothing then, and no attack hits it. The hit alone tells
//! where it slid to, and each client lets it get up by itself [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use super::ailment::hold;
use super::damage::Fall;
use super::target;
use crate::features::movement::api::{motion, Motion};
use crate::registrar::Registrar;
use crate::sight;
use crate::tick::steps;
use crate::walk::in_world;
use crate::world::World;

/// The motion of who lies, by its number in the dimension `movement` of
/// `server/data/msgfilter.tsv`.
const MOTION_LYING: u8 = 8;

/// How far a hit throws whom it knocks down, in world units [F OpenVSRO, e404152d5].
const FAR: f32 = 20.0;

/// The most that the chance to knock down comes to, in percent [F OpenVSRO, e404152d5].
const MOST: i64 = 75;

/// How much longer one lies than its model takes to recover and the skill lasts, in ms
/// [F OpenVSRO, e404152d5].
const LONGER_MS: u32 = 500;

/// The step until which each monster or character lies.
#[derive(Default)]
struct Lying(BTreeMap<u32, u64>);

pub(super) fn register(r: &mut Registrar) {
    r.state::<Lying>();
    r.dimension(
        "movement",
        |world, uid| {
            if lies(world, uid) {
                MOTION_LYING
            } else {
                0
            }
        },
    );
    r.on_leave(rise);
}

/// Whether `uid` lies on the ground.
pub(super) fn lies(world: &World, uid: u32) -> bool {
    let until = world.state::<Lying>().0.get(&uid);
    until.is_some_and(|until| world.steps() < *until)
}

/// What `uid` takes of a hit with `skill`, in percent, if that reaches it: who lies is
/// reached only by one with `'da'`, which says how much, and one with `'reqc'` 1 reaches
/// nobody else [F OpenVSRO, e404152d5].
pub(super) fn taken(world: &World, uid: u32, skill: Option<u32>) -> Option<u32> {
    let row = skill.and_then(|skill| world.refdata().skill(skill));
    let first = |key| row.and_then(|row| row.param_after(key));
    if lies(world, uid) {
        return u32::try_from(first("da")?).ok();
    }
    let wants_lying = first("reqc").is_some_and(|wants| wants & 1 != 0);
    (!wants_lying).then_some(100)
}

/// `uid` lies no more: it died or left.
pub(super) fn rise(world: &mut World, uid: u32) {
    world.state_mut::<Lying>().0.remove(&uid);
}

/// How a hit of the character `by` with `skill` may knock `uid` down: nobody in the saddle or
/// sitting, and no model without `Knockdown`. The first argument of `'ko'` is the level at
/// which the chance is the second, in percent. The original slides through walls; here
/// one ends the way.
pub(super) fn fall(world: &World, by: u32, uid: u32, skill: u32) -> Option<Fall> {
    let refdata = world.refdata();
    let &[level, percent] = refdata.skill(skill)?.param("ko")? else {
        return None;
    };
    let (model, at) = match world.monster(uid) {
        Some(monster) => {
            let at = refdata.ground.place(monster.walk, monster.position);
            (monster.ref_id, at)
        }
        None => {
            let sits = matches!(motion(world, uid), Motion::Sits | Motion::Changes);
            let player = world.player(uid).filter(|_| !sits && !world.rides(uid))?;
            let c = &player.character;
            let at = refdata.ground.place(player.walk, c.position);
            (c.ref_id, at)
        }
    };
    let recovers_ms = refdata.row(model)?.knockdown_recover_ms()?;
    let its_level = i64::from(target::level(world, uid));
    let chance = 2 * level * percent / (its_level + level).max(1);
    let (from, here) = (world.player(by)?.character.position, in_world(at));
    let from = in_world(from);
    let away = (here.z - from.z).atan2(here.x - from.x);
    let to = refdata.ground.beside(at, away, FAR);
    Some(Fall {
        chance: chance.clamp(0, MOST) as i32,
        to: to.unwrap_or_else(|before_wall| before_wall),
        recovers_ms,
    })
}

/// A hit of a skill that lasts `duration_ms` knocked `uid` down. A character breaks off
/// what it does. The original only takes the target from whoever attacks one that lies; that
/// a monster does nothing then is [S].
pub(super) fn fell(world: &mut World, uid: u32, fall: Fall, duration_ms: u32) {
    let now = world.steps();
    let until = now + steps(fall.recovers_ms + duration_ms + LONGER_MS);
    hold(world, uid, until);
    sight::put(world, uid, fall.to);
    let lying = &mut world.state_mut::<Lying>().0;
    lying.retain(|_, until| *until > now);
    lying.insert(uid, until);
}
