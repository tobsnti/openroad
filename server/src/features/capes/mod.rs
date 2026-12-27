//! Free battle (0x7516): a character puts on one of five capes, and who wears one
//! is an enemy of who wears another [F OpenVSRO, e404152d5].
//!
//! Idea: a cape goes on, off or makes way for another in ten seconds, in which the
//! character keeps still; if it stirs, the change is off ([`Registrar::on_stir`]).
//! What a character wears and changes to is kept by its id in the store, for both
//! outlast its death and a teleport, which gives it a new unique id. Neither is
//! stored: who logs out comes back without a cape, and in a fight it may not.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use packets::agent::cape::{
    cape_error, Cape, CapeRequest, CapeResponse, OutfitChangeBegin, OutfitChangeCancel,
    OUTFIT_CAPE, OUTFIT_KIND_CAPE,
};
use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::ingame::LOGOUT_ERROR_IN_BATTLE;
use packets::Packet;

use crate::features::combat::api::{casts, fights};
use crate::registrar::{Phases, Registrar};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Capes>();
    r.handle(request, Phases::GAME);
    r.on_stir(break_off);
    r.timer(Stage::Timers, finish);
    r.on_leave(leaves);
    r.look(look);
    r.record(
        |record| Some(&mut record.stats.as_mut()?.free_pvp),
        |world, c| byte(of(world, c.id).worn),
    );
    r.foes(foes);
    r.bars_logout(|world, uid| {
        let caped = of(world, id(world, uid)).worn.is_some();
        (caped && fights(world, uid)).then_some(LOGOUT_ERROR_IN_BATTLE)
    });
}

/// How long a change takes, in seconds.
const CHANGE: u8 = 10;

/// What the characters wear, by their ids in the store.
#[derive(Default)]
struct Capes(BTreeMap<u32, Outfit>);

#[derive(Clone, Copy, Default)]
struct Outfit {
    worn: Option<Cape>,
    change: Option<Change>,
}

#[derive(Clone, Copy)]
struct Change {
    to: Option<Cape>,
    /// The step it is over.
    ends: u64,
}

fn of(world: &World, character: u32) -> Outfit {
    let outfit = world.state::<Capes>().0.get(&character);
    outfit.copied().unwrap_or_default()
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
    let Outfit { worn, change } = of(world, id(world, uid));
    if cape == 0 && change.is_some() {
        break_off(world, uid);
        return Ok(());
    }
    let to = Cape::from_wire(cape);
    let known = cape == byte(to);
    if known && to != worn && change.is_none() && keeps_still(world, uid) {
        begin(world, uid, to);
        return Ok(());
    }
    let code = match (worn, cape) {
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

/// The character `uid` changes to the cape `to`. Whoever sees it is told how long
/// that takes, but not to which.
fn begin(world: &mut World, uid: u32, to: Option<Cape>) {
    let ends = world.steps() + u64::from(CHANGE) * STEPS_PER_SECOND;
    let id = id(world, uid);
    let outfit = world.state_mut::<Capes>().0.entry(id).or_default();
    outfit.change = Some(Change { to, ends });
    let begins = OutfitChangeBegin {
        unique_id: uid,
        kind: OUTFIT_KIND_CAPE,
        outfit: OUTFIT_CAPE,
        seconds: CHANGE,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::OutfitChangeBegin(begins));
}

/// The change of the character `uid` is off, if it is at one.
fn break_off(world: &mut World, uid: u32) {
    let id = id(world, uid);
    let outfit = world.state_mut::<Capes>().0.get_mut(&id);
    if outfit.and_then(|outfit| outfit.change.take()).is_none() {
        return;
    }
    let cancel = OutfitChangeCancel {
        unique_id: uid,
        kind: OUTFIT_KIND_CAPE,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::OutfitChangeCancel(cancel));
}

/// The changes whose time has come end. Who is on the way to another place by then
/// has its cape when it is there.
fn finish(world: &mut World) {
    let now = world.steps();
    let over = |outfit: Outfit| outfit.change.filter(|change| change.ends <= now);
    if !world
        .state::<Capes>()
        .0
        .values()
        .any(|o| over(*o).is_some())
    {
        return;
    }
    let players = world.players().map(|(uid, p)| (uid, p.character.id));
    let ended = players.filter_map(|(uid, id)| Some((uid, id, over(of(world, id))?)));
    for (unique_id, id, Change { to, .. }) in ended.collect::<Vec<_>>() {
        let outfit = Outfit {
            worn: to,
            change: None,
        };
        world.state_mut::<Capes>().0.insert(id, outfit);
        let cape = byte(to);
        let observers = world.observers(unique_id);
        let worn = CapeResponse::Worn { unique_id, cape };
        world.broadcast(&observers, Packet::CapeResponse(worn));
    }
}

/// Who only goes to another place keeps its cape and the change it is at.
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
    let Outfit { worn, change } = of(world, id(world, uid));
    let left = change.map_or(0, |change| change.ends.saturating_sub(world.steps()));
    bytes.pvp_cape = byte(worn);
    bytes.outfit_seconds = (left / STEPS_PER_SECOND) as u8;
}

/// Whoever wears a cape is an enemy of all in another one, and in yellow also of the
/// others in yellow.
fn foes(world: &World, a: u32, b: u32) -> bool {
    let cape = |uid| {
        let player = world.player(uid)?;
        of(world, player.character.id).worn
    };
    match (cape(a), cape(b)) {
        (Some(a), Some(b)) => a != b || a == Cape::Yellow,
        _ => false,
    }
}
