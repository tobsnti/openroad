//! What a killed monster drops lands around it, for who did the most to kill it.

use super::ground::lay;
use super::roll::roll;
use crate::features::combat::api as combat;
use crate::placed::Dropped;
use crate::registrar::Registrar;
use crate::tick::Stage;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Fallen>();
    r.on_kill(|world, _, uid| world.state_mut::<Fallen>().0.push(uid));
    r.timer(Stage::World, step);
}

/// The monsters that died and have not dropped anything yet.
#[derive(Default)]
struct Fallen(Vec<u32>);

/// Each step: what the monsters drop that died in it. This stage follows the
/// fight's, so a client is told of its EXP first, as by the vSRO server (in 24
/// of the 24 pairs of frames that came a millisecond apart)
/// [V capture, peer vSRO].
fn step(world: &mut World) {
    for uid in std::mem::take(&mut world.state_mut::<Fallen>().0) {
        drop_loot(world, uid);
    }
}

/// The dead monster `uid` drops its piles of gold. They fall for who did the
/// most damage in the group that did the most, not for who struck last
/// [F OpenVSRO, 3fd41c714].
fn drop_loot(world: &mut World, uid: u32) {
    let Some(monster) = world.monster(uid) else {
        return;
    };
    let (ref_id, at) = (monster.ref_id, monster.position);
    let groups = combat::groups(world, &monster.hurt_by);
    let Some(jid) = groups.first().and_then(|group| world.jid(group.best)) else {
        return;
    };
    let Some(data) = world.refdata().monster(ref_id) else {
        return;
    };
    for amount in roll(world, &data) {
        if let Some(ref_id) = world.refdata().gold_pile(amount) {
            lay(world, Dropped::Gold { ref_id, amount }, uid, at, Some(jid));
        }
    }
}
