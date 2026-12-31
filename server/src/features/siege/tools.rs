//! What is used on a target in a war: the tools with which the guild of a fortress repairs its
//! structures (TypeID 3/3/1/10), and the bombs that throw back whom they hit (3/3/6/2). The
//! checks, their order and their codes are the original's [F OpenVSRO, e404152d5].
//!
//! Idea: such an item casts its skill. That of a bomb is a hit like any other ([`hurl`]). That of
//! a tool gives a structure HP a few times. A structure has no other skill running, so this
//! module keeps these itself.

use std::collections::BTreeMap;

use packets::agent::ingame::{BuffAdd, BuffRemove};
use packets::Packet;

use super::guards::{has_right, is_time, NO_MODEL};
use super::war::is_holders;
use super::{holder, kin};
use crate::features::combat::api::{barred, hurl, mend, sees, stands};
use crate::registrar::Registrar;
use crate::tick::{steps, Stage};
use crate::walk::distance;
use crate::world::World;

/// The 0x3057 source of the HP that a skill gives [F OpenVSRO, e404152d5].
const SOURCE_HEAL: u16 = 0x40;

const UNKNOWN: u16 = 3;
const RIDES: u16 = 0x183E;
const NOT_IN_A_FORTRESS: u16 = 0x18E1;
const NOT_OURS: u16 = 0x18E5;
const TOO_FAR: u16 = 0x18EA;
const OURS: u16 = 0x18EC;
const WRONG_TARGET: u16 = 0x18ED;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Repairs>();
    let may_repair = |world: &World, uid, item, on| chosen(world, uid, item, on).map(|_| ());
    r.item_on((3, 3, 1, 10), may_repair, |world, uid, item, on| {
        if let Ok(repair) = chosen(world, uid, item, on) {
            begin(world, repair);
        }
    });
    let may_throw = |world: &World, uid, item, on| thrown(world, uid, item, on).map(|_| ());
    r.item_on((3, 3, 6, 2), may_throw, |world, uid, item, on| {
        if let Ok(skill) = thrown(world, uid, item, on) {
            hurl(world, uid, skill, on);
        }
    });
    r.timer(Stage::World, tick);
}

/// The repairs that run, by the instances that the clients know their skills by.
#[derive(Default)]
struct Repairs(BTreeMap<u32, Repair>);

#[derive(Clone, Copy)]
struct Repair {
    /// The unique id of the structure.
    on: u32,
    skill: u32,
    /// The HP that it gives at once and again after each of `every` steps, but not when it ends.
    hp: u32,
    every: u64,
    since: u64,
    lasts: u64,
}

/// What `item` of the character `uid` does for the structure `on`. Another repair of the same
/// character cannot run yet, for these items wait far longer for each other than one takes.
fn chosen(world: &World, uid: u32, item: u32, on: u32) -> Result<Repair, u16> {
    let refdata = world.refdata();
    let row = refdata.item(item).ok_or(NO_MODEL)?;
    is_time(world, row)?;
    let player = world.player(uid).ok_or(UNKNOWN)?;
    let Some(structure) = world.monster(on) else {
        let is_there = world.knows(player.session, on);
        return Err(if is_there { WRONG_TARGET } else { UNKNOWN });
    };
    let most = structure.data.max_hp;
    let place = structure.structure.ok_or(WRONG_TARGET)?.place;
    if !(1..most).contains(&structure.hp) {
        return Err(WRONG_TARGET);
    }
    let here = player.character.position;
    let fortress = refdata.fortress_at(here.region).ok_or(NOT_IN_A_FORTRESS)?;
    if holder(world, fortress).is_some() && !is_holders(world, uid, fortress) {
        return Err(NOT_OURS);
    }
    has_right(world, uid, row)?;
    let edge = refdata.beside_structure(place, here);
    if !sees(world, uid, edge.unwrap_or(structure.position)) {
        return Err(WRONG_TARGET);
    }
    if distance(here, structure.position) > row.attack_reach().unwrap_or(0.0) {
        return Err(TOO_FAR);
    }
    let skill = refdata.skill_of_item(item).ok_or(NO_MODEL)?;
    let its = refdata.skill(skill).ok_or(NO_MODEL)?;
    let ms = |key| its.param_after(key).and_then(|ms| u32::try_from(ms).ok());
    let percent = its.param("heal").and_then(|heal| heal.get(1).copied());
    let hp = u64::from(most) * percent.unwrap_or(0).unsigned_abs() / 100;
    Ok(Repair {
        on,
        skill,
        hp: u32::try_from(hp).unwrap_or(most),
        every: steps(ms("puls").ok_or(NO_MODEL)?).max(1),
        since: world.steps(),
        lasts: steps(ms("dura").ok_or(NO_MODEL)?),
    })
}

/// The skill with which the bomb `item` of the character `uid` hits `on`. How far that is, and
/// whether it may be struck, the original looks at only when the bomb is gone; here who throws
/// one in vain keeps it.
fn thrown(world: &World, uid: u32, item: u32, on: u32) -> Result<u32, u16> {
    let refdata = world.refdata();
    let row = refdata.item(item).ok_or(NO_MODEL)?;
    is_time(world, row)?;
    let player = world.player(uid).ok_or(UNKNOWN)?;
    if !world.knows(player.session, on) {
        return Err(UNKNOWN);
    }
    let (there, _) = stands(world, uid, on).ok_or(WRONG_TARGET)?;
    let monster = world.monster(on);
    let untouched = monster.is_some_and(|its| its.takes_no_skill());
    if untouched || !sees(world, uid, there) {
        return Err(WRONG_TARGET);
    }
    if world.rides(uid) {
        return Err(RIDES);
    }
    let its = match monster {
        Some(monster) => monster.guard.map(|guard| guard.guild),
        None => world.guild_of(world.master(on)),
    };
    let own = world.guild_of(uid);
    if own.zip(its).is_some_and(|(own, its)| kin(world, own, its)) {
        return Err(OURS);
    }
    let here = player.character.position;
    refdata.fortress_at(here.region).ok_or(NOT_IN_A_FORTRESS)?;
    if distance(here, there) > row.attack_reach().unwrap_or(0.0) {
        return Err(TOO_FAR);
    }
    match barred(world, uid, Some(on)) {
        Some(code) => Err(code),
        None => refdata.skill_of_item(item).ok_or(NO_MODEL),
    }
}

fn begin(world: &mut World, repair: Repair) {
    let instance = world.next_action();
    let begun = BuffAdd {
        unique_id: repair.on,
        ref_skill_id: repair.skill,
        buff_instance_id: instance,
        skill_fields: Default::default(),
    };
    let observers = world.observers(repair.on);
    world.broadcast(&observers, Packet::BuffAdd(begun));
    world.state_mut::<Repairs>().0.insert(instance, repair);
    mend(world, repair.on, repair.hp, SOURCE_HEAL);
}

fn tick(world: &mut World) {
    let now = world.steps();
    for (instance, repair) in world.state::<Repairs>().0.clone() {
        let ran = now - repair.since;
        let stands = world.monster(repair.on).is_some_and(|its| its.hp > 0);
        if !stands || ran >= repair.lasts {
            world.state_mut::<Repairs>().0.remove(&instance);
            let over = BuffRemove {
                buff_instance_ids: vec![instance],
            };
            let observers = world.observers(repair.on);
            world.broadcast(&observers, Packet::BuffRemove(over));
        } else if ran > 0 && ran.is_multiple_of(repair.every) {
            mend(world, repair.on, repair.hp, SOURCE_HEAL);
        }
    }
}
