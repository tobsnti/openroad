//! What a character rides: an entity of its own for the clients, with a unique
//! id, a model and HP. It is there only under its rider and always where that
//! one is, so it has no place and no walk.
//!
//! Idea: who calls a mount is up to a feature. But the sight shows it, and every
//! frame about its rider's way names it, so what is ridden is kept here.

use std::collections::BTreeMap;

use crate::registrar::Registrar;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Mounts>();
}

/// The mount of each rider, by the rider's unique id.
#[derive(Default)]
struct Mounts(BTreeMap<u32, Mount>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mount {
    pub uid: u32,
    pub ref_id: u32,
    pub hp: u32,
}

impl World {
    /// What the character `uid` rides.
    pub(crate) fn mount(&self, uid: u32) -> Option<Mount> {
        self.state::<Mounts>().0.get(&uid).copied()
    }

    pub(crate) fn mount_mut(&mut self, uid: u32) -> Option<&mut Mount> {
        self.state_mut::<Mounts>().0.get_mut(&uid)
    }

    /// From here on the character `uid` rides `mount`, or nothing. For
    /// `features/movement`, which tells everyone.
    pub(crate) fn set_mount(&mut self, uid: u32, mount: Option<Mount>) {
        let mounts = &mut self.state_mut::<Mounts>().0;
        match mount {
            Some(mount) => mounts.insert(uid, mount),
            None => mounts.remove(&uid),
        };
    }

    /// Whether the character `uid` is in the saddle.
    pub(crate) fn rides(&self, uid: u32) -> bool {
        self.mount(uid).is_some()
    }

    /// Who rides the mount `uid`, and the mount.
    pub(crate) fn ridden(&self, uid: u32) -> Option<(u32, Mount)> {
        let mut mounts = self.state::<Mounts>().0.iter();
        let ridden = mounts.find(|(_, mount)| mount.uid == uid);
        ridden.map(|(rider, mount)| (*rider, *mount))
    }

    /// Whom the entity `uid` stands for: the rider of a mount, or itself.
    pub(crate) fn rider(&self, uid: u32) -> u32 {
        self.ridden(uid).map_or(uid, |(rider, _)| rider)
    }

    /// The entity that walks when the character `uid` gets about: its mount, or
    /// itself. The frames about its way and its speed name this one
    /// [V capture, peer vSRO].
    pub(crate) fn mover(&self, uid: u32) -> u32 {
        self.mount(uid).map_or(uid, |mount| mount.uid)
    }
}
