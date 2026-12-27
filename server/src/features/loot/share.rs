//! Who gets what a character picks up: itself alone, or those it shares it with
//! ([`World::sharers`]).

use packets::agent::party::PartyDistribution;
use packets::Packet;

use crate::registrar::Registrar;
use crate::store::{Item, Position};
use crate::walk::distance;
use crate::world::{SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Turns>();
    r.on_leave(gone);
}

/// The characters that share, by their unique ids. Of those that share an item
/// the first here gets it, and is the last from then on. Who comes to share is
/// the last, too, and so is who comes back from a teleport.
#[derive(Default)]
struct Turns(Vec<u32>);

/// A character leaves the world.
fn gone(world: &mut World, uid: u32) {
    let turns = &mut world.state_mut::<Turns>().0;
    turns.retain(|&turn| turn != uid);
}

/// How far one is at most from who picks something up to share it
/// [F OpenVSRO, 3fd41c714].
const REACH: f32 = 1000.0;

/// Whether the character `other` is in [`REACH`] of `at`. Height counts
/// [F OpenVSRO, 3fd41c714].
fn is_near(world: &World, at: Position, other: u32) -> bool {
    let player = world.player(other).expect("who shares is in the game");
    let there = player.character.position;
    distance(at, there).hypot(there.y - at.y) <= REACH
}

/// Who gets what is picked up at `at` by the character `uid` or for it: itself, or
/// the next in turn of those it shares it with. Who is dead or not near is passed
/// over and has its next turn after the others. A turn is over even if the item then
/// stays where it is [F OpenVSRO, e404152d5].
pub(super) fn receiver(world: &mut World, uid: u32, at: Position) -> u32 {
    let sharers = world.sharers(uid);
    if sharers.len() == 1 {
        return uid;
    }
    let turns = &world.state::<Turns>().0;
    let known = turns.iter().filter(|turn| sharers.contains(turn));
    let new = sharers.iter().filter(|sharer| !turns.contains(sharer));
    let mut order: Vec<u32> = known.chain(new).copied().collect();
    let gets = |&sharer: &u32| {
        let lives = world.player(sharer).is_some_and(|player| !player.dead);
        lives && is_near(world, at, sharer)
    };
    let Some(next) = order.iter().position(gets) else {
        return uid;
    };
    let receiver = order[next];
    order.rotate_left(next + 1);
    let turns = &mut world.state_mut::<Turns>().0;
    turns.retain(|turn| !order.contains(turn));
    turns.extend(order);
    receiver
}

/// What of `amount` gold goes to whom where the character `uid` is the
/// [`receiver`]: an equal part to each that shares it and is near, dead or
/// alive, and what is left over to `uid` [F OpenVSRO, e404152d5].
pub(super) fn gold_shares(world: &World, uid: u32, amount: u32) -> Vec<(u32, u32)> {
    let player = world.player(uid).expect("who gets gold is a player");
    let at = player.character.position;
    let mut near = world.sharers(uid);
    near.retain(|&sharer| is_near(world, at, sharer));
    let count = near.len() as u32;
    let share = |sharer| match sharer == uid {
        true => amount / count + amount % count,
        false => amount / count,
    };
    let shares = near.into_iter().map(|sharer| (sharer, share(sharer)));
    shares.filter(|(_, share)| *share > 0).collect()
}

/// The character `uid` got `item`, and the others that share it are told
/// (0x3068) [F OpenVSRO, 3fd41c714].
pub(super) fn tell_others(world: &mut World, uid: u32, item: &Item) {
    let others = world.sharers(uid).into_iter().filter(|&other| other != uid);
    let others = others.filter_map(|other| world.session_of(other));
    let others: Vec<SessionId> = others.collect();
    let jid = world.jid(uid).expect("who gets an item is in the game");
    let items = world.refdata().items();
    let got = PartyDistribution::new(jid, item.ref_id, item.count, items);
    let got = got.expect("every item of the itemdata has a class");
    world.broadcast(&others, Packet::PartyDistribution(got));
}
