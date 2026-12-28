//! What a killed monster drops lands around it, for who did the most to kill it.
//! What the modules let fall besides that is for whom they say.

use super::roll::roll;
use crate::boosts::Value;
use crate::features::combat::api as combat;
use crate::placed::{lay, Dropped};
use crate::registrar::Registrar;
use crate::tick::Stage;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Fallen>();
    r.on_kill(|world, killer, uid| world.state_mut::<Fallen>().0.push((killer, uid)));
    r.timer(Stage::World, step);
}

/// The monsters that died and have not dropped anything yet, each behind the
/// character whose last hit killed it.
#[derive(Default)]
struct Fallen(Vec<(u32, u32)>);

/// Each step: what the monsters drop that died in it. This stage follows the
/// fight's, so a client is told of its EXP first, as by the vSRO server (in 24
/// of the 24 pairs of frames that came a millisecond apart)
/// [V capture, peer vSRO].
fn step(world: &mut World) {
    for (killer, uid) in std::mem::take(&mut world.state_mut::<Fallen>().0) {
        drop_loot(world, uid);
        drop_more(world, killer, uid);
    }
}

/// The dead monster `uid` drops its loot. It falls for who did the most damage
/// in the group that did the most, not for who struck last
/// [F OpenVSRO, 3fd41c714].
fn drop_loot(world: &mut World, uid: u32) {
    let Some(monster) = world.monster(uid) else {
        return;
    };
    let (ref_id, data, at) = (monster.ref_id, monster.data, monster.position);
    let groups = combat::groups(world, &monster.hurt_by);
    let Some(killer) = groups.first().map(|group| group.best) else {
        return;
    };
    let (Some(jid), Some(player)) = (world.jid(killer), world.player(killer)) else {
        return;
    };
    let level = player.character.max_level;
    let boosts = world.boosts(killer);
    for mut what in roll(world, ref_id, &data, level) {
        // The pile looks like one of what the monster had [F OpenVSRO, e404152d5].
        if let Dropped::Gold { amount, .. } = &mut what {
            *amount = boosts.on(Value::Gold, *amount as f32) as u32;
        }
        lay(world, what, uid, at, Some(jid));
    }
}

/// The dead monster `uid`, which the character `killer` killed, drops what the
/// modules say, which is not loot ([`World::more_drops`]).
fn drop_more(world: &mut World, killer: u32, uid: u32) {
    let Some(at) = world.monster(uid).map(|monster| monster.position) else {
        return;
    };
    for (owner, item) in world.more_drops(killer, uid) {
        let jid = world.jid(owner);
        lay(world, Dropped::Item(item), uid, at, jid);
    }
}
