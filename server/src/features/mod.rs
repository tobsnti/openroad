//! What the server can do, one line for each module that registers something
//! (ADR 0016). The world does not know this list: [`World::new`] is here and
//! not with it.

mod academy;
mod alchemy;
pub(crate) mod arena;
pub(crate) mod berserk;
mod boost;
pub(crate) mod buff;
mod capes;
pub(crate) mod chat;
mod collection;
pub(crate) mod combat;
mod consignment;
mod cos;
mod exchange;
pub(crate) mod festival;
mod firework;
pub(crate) mod flag_war;
mod friends;
pub(crate) mod gm;
mod guide;
mod guild;
pub(crate) mod hunt;
pub(crate) mod inventory;
mod jobs;
mod letters;
mod lobby;
mod login;
mod loot;
pub(crate) mod mall;
mod matches;
mod monster;
pub(crate) mod movement;
mod murder;
mod npc;
pub(crate) mod party;
pub(crate) mod penalty;
mod posture;
pub(crate) mod progress;
mod quest;
mod settings;
pub(crate) mod siege;
pub(crate) mod sky;
mod spirit;
mod stall;
#[cfg(test)]
pub(crate) mod testing;
pub(crate) mod travel;

use std::sync::Arc;

use crate::persist::Migrations;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::Store;
use crate::world::World;
use crate::{companion, mount, outfit, question, skill_object, talk, waits};

fn register(r: &mut Registrar) {
    academy::register(r);
    alchemy::register(r);
    arena::register(r);
    berserk::register(r);
    boost::register(r);
    buff::register(r);
    capes::register(r);
    chat::register(r);
    collection::register(r);
    combat::register(r);
    companion::register(r);
    consignment::register(r);
    cos::register(r);
    exchange::register(r);
    festival::register(r);
    firework::register(r);
    flag_war::register(r);
    friends::register(r);
    gm::register(r);
    guide::register(r);
    guild::register(r);
    hunt::register(r);
    inventory::register(r);
    jobs::register(r);
    letters::register(r);
    lobby::register(r);
    login::register(r);
    loot::register(r);
    mall::register(r);
    matches::register(r);
    monster::register(r);
    mount::register(r);
    movement::register(r);
    murder::register(r);
    npc::register(r);
    outfit::register(r);
    party::register(r);
    penalty::register(r);
    posture::register(r);
    progress::register(r);
    quest::register(r);
    question::register(r);
    settings::register(r);
    siege::register(r);
    skill_object::register(r);
    sky::register(r);
    spirit::register(r);
    stall::register(r);
    talk::register(r);
    travel::register(r);
    waits::register(r);
}

/// What makes the modules' own tables, in the order the modules stand above.
pub fn migrations() -> Vec<Migrations> {
    let mut registrar = Registrar::default();
    register(&mut registrar);
    registrar.migrations()
}

impl World {
    /// A world with everything the server can do.
    pub fn new(store: Arc<dyn Store + Send + Sync>, refdata: RefData) -> World {
        World::seeded(store, refdata, fastrand::u64(..))
    }

    /// [`World::new`] whose chance starts from `seed`, so that a run repeats.
    pub fn seeded(store: Arc<dyn Store + Send + Sync>, refdata: RefData, seed: u64) -> World {
        let mut registrar = Registrar::default();
        register(&mut registrar);
        World::with(registrar, store, refdata, seed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemoryStore;

    /// Two modules that claim the same request, or two states of one type,
    /// panic here before a server starts with them.
    #[test]
    fn every_module_registers_without_a_clash() {
        World::new(Arc::new(MemoryStore::default()), RefData::default());
    }
}
