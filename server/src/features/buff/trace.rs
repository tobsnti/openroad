//! Who has marked another ([`Curse::traces`]) hears where that one goes.
//!
//! Idea: the client of the caster takes the first place from what it sees, keeps the last one it
//! heard of and shows it on its maps. So it is told another one each time that who is marked
//! comes into another square, in its sight or not, as a party hears of its members
//! [F OpenVSRO, e404152d5].
//!
//! [`Curse::traces`]: crate::refdata::Curse::traces

use std::collections::BTreeMap;

use packets::agent::ingame::EntityPositionUpdate;
use packets::Packet;

use super::cast::all;
use crate::registrar::Registrar;
use crate::sight::{square, Square};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Traces>();
}

/// The square of whom each trace is on in the last step, by the instance of the trace.
#[derive(Default)]
struct Traces(BTreeMap<u32, Square>);

pub(super) fn step(world: &mut World) {
    let marked = all(world).filter_map(|(uid, b)| {
        b.buff.curse?.traces?;
        let to = b.to?;
        let position = world.player(to)?.character.position;
        Some((world.session_of(uid)?, b.instance, to, position))
    });
    let marked: Vec<_> = marked.collect();
    let squares = marked.iter().map(|&(_, trace, _, at)| (trace, square(at)));
    let was = std::mem::replace(&mut world.state_mut::<Traces>().0, squares.collect());
    for (session, trace, unique_id, at) in marked {
        if was.get(&trace).is_some_and(|was| *was != square(at)) {
            let place = EntityPositionUpdate {
                region: at.region,
                x: at.x,
                y: at.y,
                z: at.z,
                heading: at.heading,
                unique_id,
            };
            world.send(session, Packet::EntityPositionUpdate(place));
        }
    }
}
