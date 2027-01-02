//! The worlds that take nobody without a party: the tombs of the Pharaohs.
//!
//! Idea: a gate leads into such a world, and everybody goes through it alone; nobody is asked.
//! For whoever leads the party a new copy opens, and the others follow into that one. Each
//! time counts as one of those that the world allows a day. Only the way back into the copy that
//! the character was in last does not, as long as that is open. Who leaves the party has no
//! way back, and goes home if it is inside [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use packets::agent::ingame::NoticeUpdate;
use packets::Packet;

use super::copies::open;
use super::entry::{lets_in, Visits};
use super::teleport;
use crate::clock::today;
use crate::layer::Layer;
use crate::persist::Kept;
use crate::registrar::{Group, Registrar};
use crate::store::{Character, Position};
use crate::tick::{self, Stage, STEPS_PER_SECOND};
use crate::world::World;

const TOO_OFTEN: u16 = 0x1C27;
const LEADER_IS_NOT_THERE: u16 = 0x1C28;
const NO_COPY_LEFT: u16 = 0x1C29;
/// The copy of another world that it went into last is open.
const IS_ELSEWHERE: u16 = 0x1C31;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_world_entries.sql")];
    r.persist::<Entries>("world_entries", steps);
    r.state::<Bound>();
    r.timer(Stage::Timers, tend);
    r.on_close(closes);
    r.on_erase(erased);
}

/// The copy that each character went into last, by its id in the store, while that is open.
#[derive(Default)]
struct Bound(BTreeMap<u32, Layer>);

/// By the characters' ids in the store and the worlds.
pub(super) struct Entries(pub(super) Kept<Entered, (u32, u16)>);

#[derive(Clone)]
pub(super) struct Entered {
    /// The last day it went in ([`today`]), and how often on that day. The original counts by
    /// the day of its own time zone.
    pub(super) day: u32,
    pub(super) times: u8,
}

/// Where the character `uid` comes out that a gate takes to the teleport point `point`, which
/// is at `to`. If that is in a world of parties, it is there in a copy of it, or there is a code
/// for what is in the way.
pub(crate) fn way_into(
    world: &mut World,
    uid: u32,
    point: u32,
    to: Position,
) -> Result<Position, u16> {
    let refdata = world.refdata();
    let point = refdata.teleports().info.get(&point);
    let of = point.map(|point| point.world);
    let of = of.filter(|of| refdata.worlds.get(of).is_some_and(|of| of.entry.in_party));
    let Some(of) = of else {
        return Ok(to);
    };
    Ok(to.in_layer(copy(world, uid, of)?))
}

/// The copy of the world `of` that the character `uid` goes into, or the code for what is in the
/// way, which is looked for in the original's order.
fn copy(world: &mut World, uid: u32, of: u16) -> Result<Layer, u16> {
    let row = &world.refdata().worlds[&of];
    let entry = &row.entry;
    lets_in(world, uid, entry)?;
    let player = world.player(uid).expect("who wants to go is in the game");
    let id = player.character.id;
    let last = world.state::<Bound>().0.get(&id).copied();
    let back = last.filter(|last| last.world() == Some(of));
    if entry.no_other_copy && (last != back || visits_another(world, id)) {
        return Err(IS_ELSEWHERE);
    }
    if let Some(back) = back {
        return Ok(back);
    }
    let today = today();
    let entered = world.state::<Entries>().0.get((id, of));
    let entered = entered.filter(|entered| entered.day == today);
    let times = entered.map_or(0, |entered| entered.times);
    if entry.most_a_day.is_some_and(|most| times >= most) {
        return Err(TOO_OFTEN);
    }
    let copy = if leads(world, id) {
        let (lasts, lasts_empty) = (row.lasts, row.lasts_empty);
        let copy = open(world, of, lasts, lasts_empty).ok_or(NO_COPY_LEFT)?;
        tell_others(world, uid, of);
        copy
    } else {
        let leaders = copy_of_leader(world, uid).filter(|copy| copy.world() == Some(of));
        leaders.ok_or(LEADER_IS_NOT_THERE)?
    };
    world.state_mut::<Bound>().0.insert(id, copy);
    let times = times.saturating_add(1);
    let entered = Entered { day: today, times };
    world.state_mut::<Entries>().0.insert((id, of), entered);
    Ok(copy)
}

/// Whether a copy of the worlds with a lock is open that the character with the id `id` was in.
/// Who is bound to a copy went there after it, or would not have come in here.
fn visits_another(world: &World, id: u32) -> bool {
    let mut visits = world.state::<Visits>().0.iter();
    visits.any(|((of, _), visit)| of == id && visit.copy.is_some())
}

fn leads(world: &World, id: u32) -> bool {
    world.member_class(Group::Party, id) == 2
}

/// The layer that the leader of the party of the character `uid` is in, if the leader is in the
/// game.
fn copy_of_leader(world: &World, uid: u32) -> Option<Layer> {
    let party = world.comrades(uid).into_iter();
    let mut party = party.filter_map(|uid| Some(&world.player(uid)?.character));
    let leader = party.find(|c| leads(world, c.id))?;
    Some(leader.position.layer)
}

/// The party of the character `uid` is told that it went into the world `of`.
fn tell_others(world: &mut World, uid: u32, of: u16) {
    let others = world
        .comrades(uid)
        .into_iter()
        .filter(|other| *other != uid);
    let others: Vec<_> = others.filter_map(|other| world.session_of(other)).collect();
    let chosen = NoticeUpdate::WorldChosen { world: of };
    world.broadcast(&others, Packet::NoticeUpdate(chosen));
}

/// Once a second, who is in no party any more is bound to no copy any more, and goes home if it
/// is in that. This waits for who is not in the game or still loads.
fn tend(world: &mut World) {
    if !tick::fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let bound = world.state::<Bound>().0.iter();
    let alone = bound.filter(|(id, _)| world.member_class(Group::Party, **id) == 0);
    let alone = alone.filter_map(|(id, copy)| {
        let (uid, player) = world.player_of(*id)?;
        let c = &player.character;
        let is_inside = c.position.layer == *copy;
        Some((*id, uid, is_inside.then(|| c.lasting_place())))
    });
    for (id, uid, home) in alone.collect::<Vec<_>>() {
        world.state_mut::<Bound>().0.remove(&id);
        if let Some(home) = home {
            teleport::start(world, uid, home);
        }
    }
}

/// The copy `layer` closes. The next one gets its number, but is another.
fn closes(world: &mut World, layer: Layer) {
    let bound = &mut world.state_mut::<Bound>().0;
    bound.retain(|_, copy| *copy != layer);
}

fn erased(world: &mut World, character: &Character) {
    let entries = &mut world.state_mut::<Entries>().0;
    let its = entries.iter().map(|(id, _)| id);
    let its: Vec<(u32, u16)> = its.filter(|(of, _)| *of == character.id).collect();
    for id in its {
        entries.remove(id);
    }
}
