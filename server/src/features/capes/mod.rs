//! Free battle (0x7516): a character puts on one of five capes, and who wears one
//! is an enemy of who wears another [F OpenVSRO, e404152d5].
//!
//! Idea: a cape goes on, off or makes way for another in ten seconds, in which the
//! character keeps still ([`outfit`]). What it wears is kept by its id in the store,
//! for that outlasts its death and a teleport, which gives it a new unique id. It is
//! not stored: who logs out comes back without a cape, and in a fight it may not.

pub(crate) mod api;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use packets::agent::cape::{cape_error, Cape, CapeRequest, CapeResponse};
use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::ingame::{CharacterDied, LOGOUT_ERROR_IN_BATTLE};
use packets::Packet;

use crate::features::combat::api::{casts, fights};
use crate::outfit;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Capes>();
    r.handle(request, Phases::GAME);
    r.on_leave(leaves);
    r.look(look);
    r.record(
        |record| Some(&mut record.stats.as_mut()?.free_pvp),
        |world, c| byte(worn(world, c.id)),
    );
    r.foes(CharacterDied::FREE_BATTLE, foes);
    r.bars_attack(|world, by, target| {
        let [own, other] = [by, target].map(|uid| worn(world, id(world, uid)));
        let together = own.is_some() && own == other && !foes(world, by, target);
        together.then_some(SAME_CAPE)
    });
    r.bars_logout(|world, uid| {
        let caped = worn(world, id(world, uid)).is_some();
        (caped && fights(world, uid)).then_some(LOGOUT_ERROR_IN_BATTLE)
    });
}

/// Who wears the same cape is not attacked [F OpenVSRO, e404152d5].
const SAME_CAPE: u16 = 0x3020;

/// The capes the characters wear, by their ids in the store.
#[derive(Default)]
struct Capes(BTreeMap<u32, Cape>);

fn worn(world: &World, character: u32) -> Option<Cape> {
    world.state::<Capes>().0.get(&character).copied()
}

/// Whether the character `uid` is in free battle.
pub(crate) fn is_caped(world: &World, uid: u32) -> bool {
    worn(world, id(world, uid)).is_some()
}

fn byte(cape: Option<Cape>) -> u8 {
    cape.map_or(0, |cape| cape as u8)
}

/// The id in the store of the character `uid`.
fn id(world: &World, uid: u32) -> u32 {
    let player = world.player(uid);
    player.expect("who has a cape is a player").character.id
}

/// 0x7516: the character changes to the cape its client asks for, or gives up the
/// change it is at.
fn request(world: &mut World, session: SessionId, request: CapeRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let CapeRequest { cape } = request;
    let worn = worn(world, id(world, uid));
    let changes = outfit::changes(world, uid);
    if cape == 0 && changes {
        outfit::break_off(world, uid);
        return Ok(());
    }
    let to = Cape::from_wire(cape);
    let known = cape == byte(to);
    let possible = known && to != worn && !changes;
    let player = world.player(uid);
    let in_suit = player.is_some_and(|player| outfit::in_suit(&player.character));
    if possible && !in_suit && keeps_still(world, uid) {
        let done = move |world: &mut World, uid| put_on(world, uid, to);
        outfit::begin(world, uid, outfit::CAPE, done);
        return Ok(());
    }
    let code = match (worn, cape) {
        _ if possible && in_suit => cape_error::JOB_STATE,
        (Some(_), 0) => cape_error::OFF,
        (None, 1..) => cape_error::ON,
        _ => cape_error::CHANGE_TEAM,
    };
    let refused = CapeResponse::Refused { code };
    world.send(session, Packet::CapeResponse(refused));
    Ok(())
}

/// Whether the character `uid` neither walks, fights, casts, rides nor trades.
fn keeps_still(world: &World, uid: u32) -> bool {
    /// It trades or is at a stall, has one, or looks for one.
    const TRADES: [u8; 3] = [2, 4, 7];
    let player = world.player(uid);
    player.is_some_and(|player| player.walk.is_none())
        && !fights(world, uid)
        && !casts(world, uid)
        && !world.rides(uid)
        && !TRADES.contains(&world.occupation(uid))
}

/// The character `uid` wears `cape` from now on, or none.
fn put_on(world: &mut World, uid: u32, cape: Option<Cape>) {
    let id = id(world, uid);
    let capes = &mut world.state_mut::<Capes>().0;
    match cape {
        Some(cape) => capes.insert(id, cape),
        None => capes.remove(&id),
    };
    let worn = CapeResponse::Worn {
        unique_id: uid,
        cape: byte(cape),
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::CapeResponse(worn));
}

/// Who only goes to another place keeps its cape.
fn leaves(world: &mut World, uid: u32) {
    if world.session_of(uid).is_none() {
        let id = id(world, uid);
        world.state_mut::<Capes>().0.remove(&id);
    }
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let SpawnKind::Player { bytes, .. } = &mut shown.kind else {
        return;
    };
    bytes.pvp_cape = byte(worn(world, id(world, uid)));
}

/// Whoever wears a cape is an enemy of all in another one, and in yellow also of the
/// others in yellow.
fn foes(world: &World, a: u32, b: u32) -> bool {
    let cape = |uid| {
        let player = world.player(uid)?;
        worn(world, player.character.id)
    };
    match (cape(a), cape(b)) {
        (Some(a), Some(b)) => a != b || a == Cape::Yellow,
        _ => false,
    }
}
