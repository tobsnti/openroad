//! Murder: from level 20 on a character may strike others that are no foes of its, by cape or by
//! job. For that everybody may strike it for a while, and if it kills one that did nothing, it is
//! a murderer until its penalty points are gone [F OpenVSRO, e404152d5].
//!
//! Idea: the [`Mark`] everybody sees of a character is not kept. It follows from what the
//! character has done ([`crimes`], for good) and whom it struck lately ([`quarrels`], as long as
//! it is in the game), and whatever changes one of the two goes through [`marked`].
//!
//! What a murderer suffers is asked where it happens, by [`World::guilt`]: its death costs more
//! EXP and more of its things, the guards of the towns strike it, and no mount, return scroll,
//! gate building or stall is for it.
//!
//! **Stated deviation:** a quarrel ends when one of the two goes through a gate, in the original
//! it goes on there.

mod crimes;
mod quarrels;
mod tables;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

use packets::agent::entity_spawn::SpawnKind;
use packets::agent::ingame::{CharacterDied, EntityStateUpdate, STATE_KIND_MURDER};
use packets::agent::murder::Mark;
use packets::agent::pet::PetStateUpdate;
use packets::Packet;

use crate::clock::unix_now;
use crate::registrar::{Assault, Death, Guilt, Registrar};
use crate::store::Character;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    crimes::register(r);
    quarrels::register(r);
    r.guilt(guilt);
    r.assault(assault);
    r.on_death(died);
    r.on_kill(killed);
    r.look(|world, uid, shown| {
        if let SpawnKind::Player { bytes, .. } = &mut shown.kind {
            bytes.mark = world.guilt(uid).mark as u8;
        }
    });
    r.record(
        |record| Some(&mut record.extras.as_mut()?.pvp_state),
        |world, character| match crimes::of(world, character.id).points {
            0 => Mark::None as u8,
            _ => Mark::Murderer as u8,
        },
    );
}

/// From this level on a character may strike who is no foe, and be struck so.
const GROWN: u8 = 20;

// Why it may not [F OpenVSRO, e404152d5].
const TOO_LOW: u16 = 0x3016;
const OTHER_TOO_LOW: u16 = 0x3017;
const TOO_MANY_POINTS: u16 = 0x3015;
const TOO_MANY_TODAY: u16 = 0x3014;

fn character(world: &World, uid: u32) -> &Character {
    let player = world.player(uid);
    &player.expect("it is in the world").character
}

fn guilt(world: &World, uid: u32) -> Guilt {
    let Some(player) = world.player(uid) else {
        return Guilt::default();
    };
    let points = crimes::of(world, player.character.id).points;
    let mark = match points {
        1.. => Mark::Murderer,
        0 if quarrels::has(world, uid) => Mark::Assaulter,
        0 => Mark::None,
    };
    Guilt { mark, points }
}

/// Whether the character `target` of `level` brought it on itself to be killed by the character
/// `by`.
fn provoked(world: &World, by: u32, target: u32, level: u8) -> bool {
    let outlaw = quarrels::has(world, target) || world.is_murderer(target);
    outlaw && character(world, by).level.min(level) >= GROWN
}

/// An assaulter has to be aimed at by who has a clean slate itself.
fn assault(world: &World, by: u32, target: u32) -> Assault {
    let [level, other_level] = [by, target].map(|uid| character(world, uid).level);
    if provoked(world, by, target, other_level) || quarrels::with(world, by, target) {
        let marks = [by, target].map(|uid| world.guilt(uid).mark);
        return match marks {
            [Mark::None, Mark::Assaulter] => Assault::Aimed,
            _ => Assault::Open,
        };
    }
    let crimes = crimes::of(world, character(world, by).id);
    if level < GROWN {
        Assault::Barred(TOO_LOW)
    } else if other_level < GROWN {
        Assault::Barred(OTHER_TOO_LOW)
    } else if crimes.points >= crimes::MOST_POINTS {
        Assault::Barred(TOO_MANY_POINTS)
    } else if crimes.today >= crimes::MOST_MURDERS {
        Assault::Barred(TOO_MANY_TODAY)
    } else {
        Assault::Aimed
    }
}

/// Makes `change`. If the character `uid` has another mark then, whoever sees it is told so, and
/// whoever sees one of its companions, of that (0x30CA).
fn marked(world: &mut World, uid: u32, change: impl FnOnce(&mut World)) {
    let before = world.guilt(uid).mark;
    change(world);
    let mark = world.guilt(uid).mark;
    if mark == before {
        return;
    }
    let state = EntityStateUpdate {
        unique_id: uid,
        kind: STATE_KIND_MURDER,
        value: mark as u8,
        unk_u8_00: None,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::EntityStateUpdate(state));
    let companions = world.companions_of(uid).map(|(uid, _)| uid);
    for unique_id in companions.collect::<Vec<_>>() {
        let state = PetStateUpdate {
            unique_id,
            mask: 2,
            state_bit0: None,
            state_bit1: Some(mark as u8),
        };
        let observers = world.observers(unique_id);
        world.broadcast(&observers, Packet::PetStateUpdate(state));
    }
}

/// The death of a character atones for some of what it did. Who killed it is a murderer if it
/// is a character and no foe, unless the dead brought it on itself or it is dead too.
fn died(world: &mut World, death: Death) {
    let Death {
        uid,
        by,
        cause,
        level,
    } = death;
    let atoned = match cause {
        CharacterDied::MONSTER => 600,
        CharacterDied::CHARACTER => 200,
        _ => return,
    };
    let lives = world.player(by).is_some_and(|by| !by.dead);
    if cause == CharacterDied::CHARACTER && lives && !provoked(world, by, uid, level) {
        let now = unix_now();
        let below = character(world, by).level.saturating_sub(level);
        crimes::settle(world, by, |crimes| crimes.murdered(below, now));
    }
    crimes::atones(world, uid, atoned);
}

/// A murderer works off its penalty points by the monsters it kills, the more the higher their
/// level is above its own.
fn killed(world: &mut World, killer: u32, monster: u32) {
    if !world.is_murderer(killer) {
        return;
    }
    let level = world
        .monster(monster)
        .map_or(0, |monster| monster.data.level);
    let above = i32::from(level) - i32::from(character(world, killer).level);
    let worked_off = match above {
        4.. => 10,
        1..=3 => 7,
        -3..=0 => 5,
        -6..=-4 => 3,
        _ => 1,
    };
    crimes::settle(world, killer, |crimes| crimes::Crimes {
        points: crimes.points.saturating_sub(worked_off),
        ..crimes
    });
}
