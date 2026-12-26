//! What everyone in the game is told of a unique monster (0x300C): that it came
//! up, and who killed it [F OpenVSRO, e404152d5].

use packets::agent::ingame::NoticeUpdate;
use packets::Packet;

use crate::features::combat::api as combat;
use crate::monster::Monster;
use crate::registrar::Registrar;
use crate::world::{SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.on_appear(appeared);
}

/// Monster `uid` came up.
fn appeared(world: &mut World, uid: u32) {
    if let Some(monster) = unique(world, uid) {
        let ref_id = monster.ref_id;
        tell(world, NoticeUpdate::UniqueAppeared { ref_id });
    }
}

/// Monster `uid` died. The name is that of the character its loot falls for,
/// who need not have struck last; without one nobody is told.
pub(super) fn killed(world: &mut World, uid: u32) {
    let Some(monster) = unique(world, uid) else {
        return;
    };
    let ref_id = monster.ref_id;
    let groups = combat::groups(world, &monster.hurt_by);
    if let Some(killer) = groups.first().and_then(|group| world.player(group.best)) {
        let player = killer.character.name.clone();
        tell(world, NoticeUpdate::UniqueKilled { ref_id, player });
    }
}

fn unique(world: &World, uid: u32) -> Option<&Monster> {
    world.monster(uid).filter(|m| m.data.is_unique())
}

fn tell(world: &mut World, notice: NoticeUpdate) {
    let everyone: Vec<SessionId> = world.players().map(|(_, p)| p.session).collect();
    world.broadcast(&everyone, Packet::NoticeUpdate(notice));
}
