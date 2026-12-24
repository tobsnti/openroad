//! What the server can do, one line for each module that registers something
//! (ADR 0016). The world does not know this list: [`World::new`] is here and
//! not with it.

mod inventory;
mod login;
mod party;
#[cfg(test)]
pub(crate) mod testing;

use std::sync::Arc;

use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::Store;
use crate::world::World;
use crate::{
    chat, combat, consignment, death, join, lobby, movement, npc, progress, question, scroll, shop,
    skills, storage, teleport,
};

fn register(r: &mut Registrar) {
    chat::register(r);
    combat::register(r);
    consignment::register(r);
    death::register(r);
    inventory::register(r);
    join::register(r);
    lobby::register(r);
    login::register(r);
    movement::register(r);
    npc::register(r);
    party::register(r);
    progress::register(r);
    question::register(r);
    scroll::register(r);
    shop::register(r);
    skills::register(r);
    storage::register(r);
    teleport::register(r);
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
