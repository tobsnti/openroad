//! A thief brings no transport into a town, where nobody may attack the two. Neither
//! of them gets from a battlefield, on which enemies may fight, into a region that is none
//! [F OpenVSRO, e404152d5]. A trader and its transport go anywhere.

use std::collections::BTreeMap;
use std::mem;

use bytes::Bytes;
use packets::agent::ingame::NoticeUpdate;
use packets::agent::job::Job;
use packets::Packet;

use super::pets::tell;
use super::transport::{out, owners, rides};
use crate::outfit::worn_suit;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::Stage;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<OnBattlefield>();
    r.timer(Stage::Movement, turn_back);
}

/// 0x300C: the thief has to stay outside with its transport [F OpenVSRO, e404152d5].
const NOT_WITH_A_TRANSPORT: u16 = 0x0C01;

/// Where on a battlefield each of the [`walkers`] was after the last step.
#[derive(Default)]
struct OnBattlefield(BTreeMap<u32, Position>);

/// Who left the battlefield with this step stands where it was before, and the thief is
/// told why. Whoever travels arrives under another unique id, and so in a town too.
fn turn_back(world: &mut World) {
    let before = mem::take(&mut world.state_mut::<OnBattlefield>().0);
    for (thief, uid, mut at) in walkers(world) {
        if !world.refdata().is_battlefield(at.region) {
            let Some(last) = before.get(&uid) else {
                continue;
            };
            at = *last;
            put(world, uid, at);
            let (code, tail) = (NOT_WITH_A_TRANSPORT, Bytes::new());
            let notice = NoticeUpdate::Raw { code, tail };
            tell(world, thief, Packet::NoticeUpdate(notice));
        }
        world.state_mut::<OnBattlefield>().0.insert(uid, at);
    }
}

/// The thieves with a transport, and the transports that they are not on: the thief, the
/// unique id of the one or the other, and where that is.
fn walkers(world: &World) -> Vec<(u32, u32, Position)> {
    let mut walkers = Vec::new();
    for uid in owners(world) {
        let thief = &world.player(uid).expect("an owner is a player").character;
        if worn_suit(world.refdata(), thief) != Some(Job::Thief) {
            continue;
        }
        walkers.push((uid, uid, thief.position));
        if let Some((transport, at)) = out(world, uid).filter(|_| !rides(world, uid)) {
            walkers.push((uid, transport, at));
        }
    }
    walkers
}

/// The character or the transport `uid` stands at `at`. Whoever sees it is told (0xB023).
fn put(world: &mut World, uid: u32, at: Position) {
    let Some(player) = world.player_mut(uid) else {
        return world.bring_companion(uid, at);
    };
    (player.character.position, player.walk) = (at, None);
    sight::update(world, &[uid]);
    world.tell_stop(uid);
}
