//! What a bard plays: songs and dances ([`Music`]), auras that run on the MP of their
//! bard ([`Upkeep`](crate::refdata::Upkeep)) and may break when he is hit. How an aura
//! goes on to the party is in [`super::cast`]. All of it [F OpenVSRO, e404152d5].

use super::cast::{all, end, on, Active};
use crate::casting;
use crate::refdata::{Buff, Music};
use crate::tick::steps;
use crate::world::World;

/// Why who has no song on them does not dance.
const NO_SONG: u16 = 0x3032;

/// Whether a song runs on `uid`, their own or another's.
fn hears(world: &World, uid: u32) -> bool {
    on(world, uid).any(|b| b.buff.music == Some(Music::Song))
}

/// Why `uid` may not play `buff` now, if it may not.
pub(super) fn refusal(world: &World, uid: u32, buff: &Buff) -> Option<u16> {
    let silent = buff.music == Some(Music::Dance) && !hears(world, uid);
    silent.then_some(NO_SONG)
}

/// `uid` begins `buff`: a song ends the one they play, and a dance that too and the one
/// they dance. So it takes two bards for both.
pub(super) fn begins(world: &mut World, uid: u32, buff: &Buff) {
    let Some(music) = buff.music else {
        return;
    };
    let ends = |old: Music| old == Music::Song || music == Music::Dance;
    end(world, uid, |b| {
        b.of.is_none() && b.buff.music.is_some_and(ends)
    });
}

/// Each step: what runs on the MP of its caster takes them once more than its time has
/// passed, or ends if they are too few, and a dance ends without a song.
pub(super) fn step(world: &mut World) {
    let own = all(world).filter(|(_, b)| b.of.is_none() && b.buff.upkeep.is_some());
    let own: Vec<(u32, Active)> = own.map(|(uid, b)| (uid, *b)).collect();
    let now = world.steps();
    for (uid, b) in own {
        let due = |every_ms| now > b.since && (now - b.since).is_multiple_of(steps(every_ms) + 1);
        let costs = b.buff.upkeep.filter(|upkeep| due(upkeep.every_ms));
        let costs = costs.map_or(0, |upkeep| upkeep.mp);
        let has = world.player(uid).expect("it has it").character.mp;
        if has < costs || refusal(world, uid, &b.buff).is_some() {
            end(world, uid, |other| other.instance == b.instance);
        } else {
            casting::spend(world, uid, costs);
        }
    }
}

/// `hits` struck the character `uid`: each may end what it plays ([`Buff::breaks`]).
pub(crate) fn struck(world: &mut World, uid: u32, hits: u32) {
    let own = on(world, uid).filter(|b| b.of.is_none() && b.buff.breaks > 0);
    let own: Vec<Active> = own.copied().collect();
    for b in own {
        if (0..hits).any(|_| world.chance().u32(0..100) < b.buff.breaks) {
            end(world, uid, |other| other.instance == b.instance);
        }
    }
}
