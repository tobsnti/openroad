//! What the client of a character leaves with the server (0x7158): what lies on
//! its quickslots, and when its automatic potions drink. It is sent both again
//! with the character's record (0x3013). The server only keeps them: the slots
//! and the potions are the client's own doing [F OpenVSRO, e404152d5].
//!
//! Idea: a mark tells the client whether anything was left. With another one
//! than it wants, 0 for a new character, the original client lays out the bar
//! by itself and sends its own mark, which voids what was kept
//! [V capture, peer vSRO] [F OpenVSRO, e404152d5].

mod tables;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use packets::agent::character_data::{
    ClientSettingsSave, Hotkey, ParsedCharacterInfo, PlayerExtras,
};

use crate::persist::Kept;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_settings.sql")];
    r.persist::<Settings>("settings", steps);
    r.handle(keep, Phases::GAME);
    r.record(
        |record| extras(record).map(|e| &mut e.settings_mark),
        |world, c| of(world, c.id).mark,
    );
    r.record(
        |record| extras(record).map(|e| &mut e.hotkeys),
        |world, c| of(world, c.id).slots(),
    );
    r.record(
        |record| extras(record).map(|e| &mut e.auto_hp),
        |world, c| of(world, c.id).potions.0,
    );
    r.record(
        |record| extras(record).map(|e| &mut e.auto_mp),
        |world, c| of(world, c.id).potions.1,
    );
    r.record(
        |record| extras(record).map(|e| &mut e.auto_universal),
        |world, c| of(world, c.id).potions.2,
    );
    r.record(
        |record| extras(record).map(|e| &mut e.auto_potion_delay),
        |world, c| of(world, c.id).delay,
    );
    r.on_erase(|world, character| {
        world.state_mut::<Settings>().0.remove(character.id);
    });
}

/// How many quickslots there are [F OpenVSRO, e404152d5].
const SLOTS: u8 = 51;

/// By the characters' ids in the store.
struct Settings(Kept<Left>);

/// What one client left, by the words it sent.
#[derive(Clone, Default)]
struct Left {
    mark: u8,
    /// Kind and data of the slots that hold something.
    slots: BTreeMap<u8, (u8, u32)>,
    /// For HP, for MP and against ailments.
    potions: (u16, u16, u16),
    delay: u8,
}

impl Left {
    fn slots(&self) -> Vec<Hotkey> {
        let slots = self.slots.iter();
        let hotkey = |(&slot, &(kind, data))| Hotkey { slot, kind, data };
        slots.map(hotkey).collect()
    }
}

/// 0x7158, which nothing answers. A slot there is not is left alone, as in the
/// original.
fn keep(world: &mut World, session: SessionId, saved: ClientSettingsSave) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let id = world.player(uid).ok_or(Reason::NotHandled)?.character.id;
    let mut left = of(world, id);
    match saved {
        ClientSettingsSave::Reset { mark } => {
            left = Left {
                mark,
                ..Left::default()
            }
        }
        ClientSettingsSave::Hotkey {
            slot,
            content_kind,
            data,
        } if slot < SLOTS => {
            match (content_kind, data) {
                (0, 0) => left.slots.remove(&slot),
                held => left.slots.insert(slot, held),
            };
        }
        ClientSettingsSave::Hotkey { .. } => return Ok(()),
        ClientSettingsSave::AutoPotion {
            hp,
            mp,
            universal,
            delay,
        } => {
            left.potions = (hp, mp, universal);
            left.delay = delay;
        }
    }
    world.state_mut::<Settings>().0.insert(id, left);
    Ok(())
}

/// What the client of the character with the id `character` in the store left.
fn of(world: &World, character: u32) -> Left {
    let left = world.state::<Settings>().0.get(character);
    left.cloned().unwrap_or_default()
}

fn extras(record: &mut ParsedCharacterInfo) -> Option<&mut PlayerExtras> {
    record.extras.as_mut()
}
