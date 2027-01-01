//! What the manager of a fortress has for the guild that holds it: the greeting that its master
//! writes on the fortress, for everybody to read on the map of the world (0x705E 25 and 26), and
//! what the points of the guild went for (27).
//!
//! The checks, their order and their codes are the original's [F OpenVSRO, e404152d5].

use packets::agent::siege_request::SiegeDone;

use super::applications::row;
use super::taxes::may;
use super::war::is_holders;
use crate::persist::Kept;
use crate::placed::MANAGER;
use crate::registrar::Registrar;
use crate::talk::counter;
use crate::world::World;

/// In letters.
const LONGEST: usize = 120;

const NO_SUCH_FORTRESS: u16 = 3;
const OTHER_GUILD: u16 = 0x2806;
const TOO_LONG: u16 = 0x283F;
const FORBIDDEN: u16 = 0x284C;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0009_greetings.sql")];
    r.persist::<Greetings>("siege_greetings", steps);
}

/// By the fortresses' ids. One that greets with nothing may have no entry.
pub(super) struct Greetings(pub(super) Kept<Greeting>);

#[derive(Clone, Default)]
pub(super) struct Greeting {
    pub(super) text: String,
    /// Whether whoever runs the server lets no guild write on this fortress.
    pub(super) is_forbidden: bool,
}

fn kept(world: &World, fortress: u32) -> Greeting {
    let greeting = world.state::<Greetings>().0.get(fortress);
    greeting.cloned().unwrap_or_default()
}

fn keep(world: &mut World, fortress: u32, greeting: Greeting) {
    let greetings = &mut world.state_mut::<Greetings>().0;
    greetings.insert(fortress, greeting);
}

pub(super) fn of(world: &World, fortress: u32) -> String {
    kept(world, fortress).text
}

/// The fortress has fallen: its greeting goes with the guild that wrote it.
pub(super) fn wipe(world: &mut World, fortress: u32) {
    let text = String::new();
    let greeting = kept(world, fortress);
    keep(world, fortress, Greeting { text, ..greeting });
}

/// No guild can write on the fortress from now on, whose greeting is gone, or each can again: the
/// admin command `greeting`. Whether there is such a fortress.
pub fn forbid_greeting(world: &mut World, fortress: u32, is_forbidden: bool) -> bool {
    if row(world, fortress).is_none() {
        return false;
    }
    if is_forbidden {
        wipe(world, fortress);
    }
    let greeting = kept(world, fortress);
    keep(
        world,
        fortress,
        Greeting {
            is_forbidden,
            ..greeting
        },
    );
    true
}

pub(super) fn show(world: &World, uid: u32, npc: u32, fortress_id: u32) -> Result<SiegeDone, u16> {
    holders_ask(world, uid, npc, fortress_id)?;
    let text = of(world, fortress_id);
    Ok(SiegeDone::Greeting { fortress_id, text })
}

pub(super) fn points(
    world: &World,
    uid: u32,
    npc: u32,
    fortress_id: u32,
) -> Result<SiegeDone, u16> {
    holders_ask(world, uid, npc, fortress_id)?;
    let rows = world.guild_of(uid).map(|own| world.spent_guild_points(own));
    let rows = rows.unwrap_or_default();
    Ok(SiegeDone::PointHistory { rows })
}

/// The manager speaks with the union of the guild too, but both are the business of any member of
/// the guild itself alone.
fn holders_ask(world: &World, uid: u32, npc: u32, fortress: u32) -> Result<(), u16> {
    counter(world, uid, npc, MANAGER)?;
    row(world, fortress).ok_or(NO_SUCH_FORTRESS)?;
    let of_holders = is_holders(world, uid, fortress);
    of_holders.then_some(()).ok_or(OTHER_GUILD)
}

/// Whether the fortress greets with something else from now on. Else nobody is answered.
pub(super) fn write(
    world: &mut World,
    uid: u32,
    npc: u32,
    fortress: u32,
    text: String,
) -> Result<bool, u16> {
    counter(world, uid, npc, MANAGER)?;
    row(world, fortress).ok_or(NO_SUCH_FORTRESS)?;
    may(world, uid, fortress)?;
    let before = kept(world, fortress);
    if before.is_forbidden {
        return Err(FORBIDDEN);
    }
    if text.chars().count() > LONGEST {
        return Err(TOO_LONG);
    }
    let is_new = before.text != text;
    if is_new {
        keep(world, fortress, Greeting { text, ..before });
    }
    Ok(is_new)
}
