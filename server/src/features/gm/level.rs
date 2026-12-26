//! How far each account may go, and how far a command wants one to be
//! [F OpenVSRO, e404152d5].

use packets::agent::ingame::BODY_STATE_NONE;

use super::body;
use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Levels>("gm", &[include_str!("migrations/0001_levels.sql")]);
    r.gm_level(|world, account| {
        let level = world.state::<Levels>().0.get(account.0);
        level.map_or(0, |level| level.0)
    });
}

/// By the accounts' ids. A player's has no entry.
pub(super) struct Levels(pub Kept<Level>);

#[derive(Clone)]
pub(super) struct Level(pub u8);

/// The highest level. The original has a command of its own for none above 5.
const HIGHEST: u8 = 6;

/// The account of the character `uid`, which is in the game, gets `level`, 0
/// for a player's. Its body is a game master's from the next world on, and a
/// player's at once. Whether there is such a character and such a level.
pub fn set(world: &mut World, uid: u32, level: u8) -> bool {
    let (Some(account), 0..=HIGHEST) = (world.jid(uid), level) else {
        return false;
    };
    let state = match level {
        0 => BODY_STATE_NONE,
        _ => body::of(world, uid),
    };
    body::put(world, uid, state);
    let levels = &mut world.state_mut::<Levels>().0;
    match level {
        0 => {
            levels.remove(account);
        }
        _ => levels.insert(account, Level(level)),
    }
    true
}

/// The least level that may give `command`, one that this server does not carry
/// out among them; `None` for a number that is no command.
pub(super) fn least(command: u16) -> Option<u8> {
    match command {
        2 | 8 | 14..=16 | 19 | 38 | 48 | 50 | 55 => Some(1),
        1 | 3..=6 | 9 | 10 | 13 | 17 | 18 | 20..=22 | 25 | 26 | 42 | 43 => Some(2),
        11 => Some(3),
        7 | 12 | 27..=33 => Some(5),
        _ => None,
    }
}
