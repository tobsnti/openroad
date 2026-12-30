//! Who is hidden, a rogue in stealth or whom a wizard made invisible, and who sees them.
//!
//! Idea: the hidden stay in the sight of all, who are told the state of their body, and it is
//! the client that leaves them out. What the server sees to is that nobody finds them or aims
//! at them who does not see them [F OpenVSRO, e404152d5].

use packets::agent::ingame::{
    CloseTalkResponse, EntityStateUpdate, BODY_STATE_BERSERK, BODY_STATE_GM_INVISIBLE,
    BODY_STATE_INVISIBLE, BODY_STATE_NONE, BODY_STATE_STEALTH, STATE_KIND_BODY,
};
use packets::Packet;
use sro_textdata::skilldata::Veil;

use super::cast::{end, on, HELD};
use crate::refdata::Buff;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.dimension("body", body);
    r.monster_look(|world, uid, shown| {
        if let Some(state) = &mut shown.state {
            state.body_state = body(world, uid);
        }
    });
}

/// Why nobody hides who is berserk [F OpenVSRO, e404152d5].
const RAGES: u16 = 0x3031;

fn veil(world: &World, uid: u32) -> Option<Veil> {
    on(world, uid).find_map(|b| b.buff.hides)
}

fn body(world: &World, uid: u32) -> u8 {
    match veil(world, uid) {
        Some(Veil { kinds: 1, .. }) => BODY_STATE_STEALTH,
        Some(_) => BODY_STATE_INVISIBLE,
        None => BODY_STATE_NONE,
    }
}

/// Why `uid` may not cast `buff` now, if that hides and its body does not let it.
pub(super) fn refusal(world: &World, uid: u32, buff: &Buff) -> Option<u16> {
    buff.hides?;
    match world.body_state(uid) {
        BODY_STATE_BERSERK => Some(RAGES),
        BODY_STATE_GM_INVISIBLE => Some(HELD),
        _ => None,
    }
}

/// Whether `seer`, a character, a companion or a monster, sees `seen` well enough to aim at
/// it: unless that is hidden from it. What is on the hidden may show it to all, and what is
/// on the seer lets that one see; some monsters see all [F OpenVSRO, e404152d5].
pub(crate) fn sees(world: &World, seer: u32, seen: u32) -> bool {
    let Some(veil) = veil(world, seen) else {
        return true;
    };
    let shown = on(world, seen).filter_map(|b| b.buff.reveals);
    let mut through = shown.chain(on(world, seer).filter_map(|b| b.buff.sees));
    let by_nature = || {
        let monster = world.monster(seer);
        monster.is_some_and(|monster| monster.tactics.sees_hidden)
    };
    through.any(|through| through.covers(veil)) || by_nature()
}

/// Whether the character `seer` finds the character `seen`, to select it or to help it: it
/// [`sees`] it, or is of its party [F OpenVSRO, e404152d5].
pub(crate) fn finds(world: &World, seer: u32, seen: u32) -> bool {
    sees(world, seer, seen) || world.comrades(seer).contains(&seen)
}

/// Whether `uid` is hidden, from whomever.
pub(crate) fn hides(world: &World, uid: u32) -> bool {
    veil(world, uid).is_some()
}

/// `uid` hides now: who sees it is told, and who has it selected has it no longer, told as if
/// that had closed a menu (0xB04B) [F OpenVSRO, e404152d5].
pub(super) fn begins(world: &mut World, uid: u32) {
    tell(world, uid);
    for session in world.selecting(uid) {
        world.deselect(session);
        let closed = Packet::CloseTalkResponse(CloseTalkResponse::Success);
        world.send(session, closed);
    }
}

/// Who sees `uid` is told the state of its body.
pub(super) fn tell(world: &mut World, uid: u32) {
    let state = EntityStateUpdate {
        unique_id: uid,
        kind: STATE_KIND_BODY,
        value: world.body_state(uid),
        unk_u8_00: None,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::EntityStateUpdate(state));
}

/// `uid` strikes or casts, or sends its pet to, which ends what [`Buff::ends_by_acts`].
pub(crate) fn acts(world: &mut World, uid: u32) {
    end(world, uid, |b| b.buff.ends_by_acts);
}

/// `uid` hides no longer.
pub(crate) fn unveil(world: &mut World, uid: u32) {
    end(world, uid, |b| b.buff.hides.is_some());
}
