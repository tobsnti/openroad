//! A monster that a quest has a character catch: from then on it is a companion that goes after
//! its owner at a pace of its own, and does nothing else.
//!
//! Idea: which monster, with what and for how long is the quest's, which calls [`catch`] and
//! [`part_with`], and is told when it lost one otherwise ([`Registrar::on_captive_lost`]). A
//! captive is a companion in the world and nothing else keeps it, so who goes to another place
//! or leaves loses it without a word, and may catch another [F OpenVSRO, e404152d5:
//! CGObjPC_COSManager::RemoveAll].

use packets::agent::pet::MonsterCaught;
use packets::Packet;

use super::pets::{tell_gone, vanish};
use crate::companion::{Companion, Task};
use crate::features::combat::api as combat;
use crate::features::monster::api as monsters;
use crate::registrar::{CaptiveLost, Registrar};
use crate::store::Position;
use crate::walk::distance;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.on_death(|world, death| lose_all(world, death.uid));
    r.on_leave(leaves);
}

/// What became of a throw at a monster ([`catch`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Catch {
    /// The monster is gone, and its captive goes after the character.
    Caught,
    /// The throw missed, and the monster is as it was.
    Escaped,
    /// The character has nothing selected.
    NoTarget,
    /// What it has selected is out of reach.
    TooFar,
    /// It is not the monster that was asked for.
    OtherMonster,
    /// The character leads such a captive already.
    HasOne,
}

/// The character `uid` throws something at what it has selected, to catch a monster of the
/// model `monster`, which becomes a companion of the model `captive` where it stands. That is
/// no death: nobody gains by it, and it leaves nothing. One whose captive the user's data lack
/// escapes [F OpenVSRO, e404152d5: CQNO_EU_EASTEU_5::CheckRaise, CGObjMob::REH_OnTrapped].
pub(crate) fn catch(world: &mut World, uid: u32, monster: u32, captive: u32) -> Catch {
    const REACH: f32 = 300.0;

    if leads(world, uid, captive) {
        return Catch::HasOne;
    }
    let session = world.session_of(uid);
    let selected = session.and_then(|session| {
        let selected = world.selected(session)?;
        world.knows(session, selected).then_some(selected)
    });
    let Some((target, player)) = selected.zip(world.player(uid)) else {
        return Catch::NoTarget;
    };
    let here = player.character.position;
    if combat::stands(world, target).is_some_and(|(there, _)| distance(here, there) > REACH) {
        return Catch::TooFar;
    }
    let prey = world.monster(target);
    let Some(prey) = prey.filter(|prey| prey.ref_id == monster && prey.hp > 0) else {
        return Catch::OtherMonster;
    };
    let ground = &world.refdata().ground;
    let place = ground.place(prey.walk, prey.position);
    let level = player.character.level;
    let model = world.refdata().companion(captive);
    let dice = world.chance().i32(0..=100);
    let Some((kind, data)) = model.filter(|(_, data)| holds(dice, level, data.level)) else {
        return Catch::Escaped;
    };
    let caught = MonsterCaught {
        skill_object: 0,
        monster: target,
    };
    world.broadcast(&world.observers(target), Packet::MonsterCaught(caught));
    monsters::clear_away(world, target);
    world.add_companion(Companion {
        owner: uid,
        summoner: 0,
        ref_id: captive,
        kind,
        data,
        name: String::new(),
        hp: data.max_hp,
        hgp: 0,
        spared_until: 0,
        hurt_by: 0,
        position: Position {
            heading: 0,
            ..place
        },
        walk: None,
        speed: data.run_speed,
        task: Task::Follows,
        rests_until: 0,
    });
    Catch::Caught
}

/// Whether a throw of a character of `level` catches a monster whose captive is of the level
/// `prey`. Half of them do, of a `dice` of 0 to 100, and 3 more for each level that the
/// character is above it.
fn holds(dice: i32, level: u8, prey: u8) -> bool {
    dice < 50 + 3 * i32::from(level.saturating_sub(prey))
}

/// Whether the character `uid` leads a captive of the model `captive`.
pub(crate) fn leads(world: &World, uid: u32, captive: u32) -> bool {
    led(world, uid).iter().any(|(_, model)| *model == captive)
}

/// The character `uid` lets the captive of the model `captive` go, if it leads one.
pub(crate) fn part_with(world: &mut World, uid: u32, captive: u32) {
    let all = led(world, uid).into_iter();
    for (led, _) in all.filter(|(_, model)| *model == captive) {
        go(world, uid, led);
    }
}

/// What the character `uid` leads: the unique ids and the models.
fn led(world: &World, uid: u32) -> Vec<(u32, u32)> {
    let all = world.companions_of(uid);
    let led = all.filter(|(_, companion)| companion.kind.is_of_a_quest());
    led.map(|(led, companion)| (led, companion.ref_id))
        .collect()
}

/// The owner of the captive `led` is told that it has it no more (0x30C9), and it is gone.
fn go(world: &mut World, owner: u32, led: u32) {
    tell_gone(world, owner, led);
    vanish(world, led);
}

/// The captive `led` lost its last HP. No body of it stays [F OpenVSRO, e404152d5:
/// CGObjCOS_Captured::DieDefault].
pub(super) fn dies(world: &mut World, led: u32) {
    let captive = world.companion(led).expect("just listed");
    let (owner, model) = (captive.owner, captive.ref_id);
    go(world, owner, led);
    world.captive_lost(owner, model, CaptiveLost::Died);
}

/// The character `uid` died, and what it leads goes.
fn lose_all(world: &mut World, uid: u32) {
    for (led, model) in led(world, uid) {
        go(world, uid, led);
        world.captive_lost(uid, model, CaptiveLost::OwnerDied);
    }
}

fn leaves(world: &mut World, uid: u32) {
    for (led, _) in led(world, uid) {
        vanish(world, led);
    }
}

#[cfg(test)]
mod tests {
    use super::holds;

    #[test]
    fn half_of_the_throws_hold_and_more_for_who_is_above_its_prey() {
        let of_101 = |level| (0..=100).filter(|dice| holds(*dice, level, 12)).count();
        assert_eq!([1, 12, 13, 28, 29].map(of_101), [50, 50, 53, 98, 101]);
    }
}
