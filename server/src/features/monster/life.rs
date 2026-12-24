//! The end of a monster and its return.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use crate::monster::Monster;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::Stage;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Dead>();
    r.on_kill(|world, _, uid| fell(world, uid));
    r.timer(Stage::World, tend);
}

/// What is to be done about the dead, by the step to do it in.
#[derive(Default)]
struct Dead {
    /// The bodies to take away.
    bodies: BTreeMap<u64, Vec<u32>>,
    /// Who is to come back: the model and the row.
    returning: BTreeMap<u64, Vec<(u32, Position)>>,
}

/// A dead monster's body lies 5 s, then it is taken away (0x3016), as on the
/// vSRO server (4.89 to 5.67 s after the killing swing, median 5.008, for 173
/// of 173 kills) [V capture, peer vSRO].
const BODY_STEPS: u64 = 150;

/// The monster of the row comes back 14 to 17 s after the death, under a new
/// uid, standing at the row (decision 0020, E3) [S: the middle half of 20
/// natural returns in the captures, median 16 s; 38 that seemed to be returns
/// were GM spawns].
const RETURN_STEPS: RangeInclusive<u64> = 420..=510;

/// Monster `uid` died this step: its body is taken away, and its row's
/// monster comes back, each at its time.
fn fell(world: &mut World, uid: u32) {
    let now = world.steps();
    let Some(&Monster { ref_id, home, .. }) = world.monster(uid) else {
        return;
    };
    let back = now + world.chance().u64(RETURN_STEPS);
    let dead = world.state_mut::<Dead>();
    dead.bodies.entry(now + BODY_STEPS).or_default().push(uid);
    dead.returning.entry(back).or_default().push((ref_id, home));
}

/// Each step: the bodies whose time is up are taken away from the clients that
/// know them, and the monsters whose time is up come back.
fn tend(world: &mut World) {
    let now = world.steps();
    let dead = world.state_mut::<Dead>();
    let bodies = dead.bodies.remove(&now).unwrap_or_default();
    let returning = dead.returning.remove(&now).unwrap_or_default();
    for uid in bodies {
        for session in world.observers(uid) {
            world.hide(session, uid);
        }
        world.remove_monster(uid);
    }
    for (ref_id, home) in returning {
        if let Some(uid) = world.place_monster(ref_id, home) {
            sight::monster_returned(world, uid);
        }
    }
}
