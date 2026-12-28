//! What everyone in the game is told of a unique monster (0x300C): that it came
//! up, and who killed it [F OpenVSRO, e404152d5].

use packets::agent::ingame::NoticeUpdate;
use packets::Packet;

use crate::features::combat::api as combat;
use crate::monster::Monster;
use crate::registrar::Registrar;
use crate::sight::shown_name;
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
/// who need not have struck last, as the others read it over its head: in the suit
/// of a job its alias [F OpenVSRO, e404152d5]. Nobody is told if there is no such
/// character, or if it is a game master.
pub(super) fn killed(world: &mut World, uid: u32) {
    let Some(monster) = unique(world, uid) else {
        return;
    };
    let ref_id = monster.ref_id;
    let groups = combat::groups(world, &monster.hurt_by);
    let best = groups.first().map(|group| group.best);
    let named = best.filter(|best| !world.is_gm(*best));
    if let Some(killer) = named {
        let player = shown_name(world, killer);
        tell(world, NoticeUpdate::UniqueKilled { ref_id, player });
    }
}

/// Monster `uid`, if it is a unique one and not in a world that is quiet about them.
fn unique(world: &World, uid: u32) -> Option<&Monster> {
    let monster = world.monster(uid).filter(|m| m.data.is_unique())?;
    let of = world.refdata().world_of(monster.position.layer);
    (!of.is_some_and(|of| of.quiet)).then_some(monster)
}

fn tell(world: &mut World, notice: NoticeUpdate) {
    let everyone: Vec<SessionId> = world.players().map(|(_, p)| p.session).collect();
    world.broadcast(&everyone, Packet::NoticeUpdate(notice));
}
