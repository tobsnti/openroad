//! Into the saddle and out of it. Who is given a mount, and when it loses it,
//! is up to the features that use this.

use bytes::{BufMut, BytesMut};
use packets::agent::ingame::{EntityBarsUpdate, BARS_FLAG_BAD_STATUS, BARS_FLAG_HP, BARS_FLAG_MP};
use packets::agent::pet::{
    PetData, PetPlayerMounted, PetUpdate, PetUpdatePayload, PET_UPDATE_UNSUMMONED,
};
use packets::Packet;

use super::motion::{gait, tell};
use super::walking::{halt, update_speeds};
use crate::mount::Mount;
use crate::sight;
use crate::world::World;

/// The character `uid` stops and is in the saddle of a new mount of the model
/// `ref_id`, which has `hp` HP. Its own client alone is told them (0x30C8)
/// [V capture, peer vSRO].
pub(crate) fn mount(world: &mut World, uid: u32, ref_id: u32, hp: u32) {
    let model = world.refdata().mount(ref_id);
    let max_hp = model.expect("what is ridden has a mount's model").max_hp;
    let unique_id = world.next_uid();
    // Behind the HP stands the MP by the original's code [F OpenVSRO, 3fd41c714].
    // The captured horse has 983 in both, the HP of its model, which has no MP
    // [V capture, peer vSRO]. That it is the model's HP for a hurt one too is
    // [U]. Then comes the size of its bag.
    let mut tail = BytesMut::new();
    tail.put_u32_le(hp);
    tail.put_u32_le(max_hp);
    tail.put_u8(0);
    let data = PetData {
        unique_id,
        ref_obj_id: ref_id,
        tail: tail.freeze(),
    };
    let mount = Mount {
        uid: unique_id,
        ref_id,
        hp,
    };
    get_on(world, uid, mount, Some(data));
}

/// The character `uid` stops and is in the saddle of `mount`. Whoever sees it is shown
/// the mount (0x3015), unless they know it already, and told its gait (0x30BF), its
/// speeds (0x30D0) and its rider (0xB0CB). Its own client is sent the `data` of a new
/// one between them, in the order of the capture [V capture, peer vSRO].
pub(crate) fn get_on(world: &mut World, uid: u32, mount: Mount, data: Option<PetData>) {
    halt(world, uid);
    let session = world.player(uid).expect("who rides is a player").session;
    world.set_mount(uid, Some(mount));
    sight::mount_came(world, uid);
    tell(world, mount.uid, gait(world, uid));
    if let Some(data) = data {
        world.send(session, Packet::PetData(data));
    }
    update_speeds(world, uid);
    let observers = world.observers(uid);
    world.broadcast(&observers, seated(uid, true, mount.uid));
}

/// The character `uid` leaves the saddle, and its mount is gone. Whoever sees it
/// is told its own speeds, that the mount left and that it does not ride any
/// more, in the order of the capture [V capture, peer vSRO]. Whether it rode.
pub(crate) fn dismount(world: &mut World, uid: u32) -> bool {
    let Some(mount) = leave_saddle(world, uid) else {
        return false;
    };
    let session = world.player(uid).expect("who rides is a player").session;
    for observer in world.observers(mount.uid) {
        world.hide(observer, mount.uid);
    }
    let gone = PetUpdate {
        unique_id: mount.uid,
        update_type: PET_UPDATE_UNSUMMONED,
        payload: PetUpdatePayload::Unsummoned,
    };
    world.send(session, Packet::PetUpdate(gone));
    let observers = world.observers(uid);
    world.broadcast(&observers, seated(uid, false, mount.uid));
    true
}

/// The character `uid` leaves the saddle of a mount that stays where it is. From here
/// on that one is in the world only if its feature puts it there
/// ([`World::unsaddle`]).
pub(crate) fn get_off(world: &mut World, uid: u32) -> Option<Mount> {
    let mount = leave_saddle(world, uid)?;
    let observers = world.observers(uid);
    world.broadcast(&observers, seated(uid, false, mount.uid));
    Some(mount)
}

/// What the character `uid` rode: it stops, and has its own speeds again.
fn leave_saddle(world: &mut World, uid: u32) -> Option<Mount> {
    let mount = world.mount(uid)?;
    halt(world, uid);
    world.set_mount(uid, None);
    update_speeds(world, uid);
    Some(mount)
}

/// The client of the rider `uid`, and no other, is told what HP its mount has
/// left, with MP 0 and no bad state (0x3057) [F OpenVSRO, 3fd41c714]. `source` is
/// what changed them.
pub(crate) fn tell_mount_hp(world: &mut World, uid: u32, source: u16) {
    let session = world.player(uid).expect("who rides is a player").session;
    let mount = world.mount(uid).expect("who rides has a mount");
    let bars = EntityBarsUpdate {
        unique_id: mount.uid,
        source,
        flag: BARS_FLAG_HP | BARS_FLAG_MP | BARS_FLAG_BAD_STATUS,
        hp: Some(mount.hp),
        mp: Some(0),
        unknown16: None,
        bad_status: Some(0),
        bad_status_levels: Vec::new(),
    };
    world.send(session, Packet::EntityBarsUpdate(bars));
}

/// 0xB0CB: the character `uid` is on `mount` now, or off it.
fn seated(uid: u32, is_mounting: bool, mount: u32) -> Packet {
    Packet::PetPlayerMounted(PetPlayerMounted {
        result: 1,
        player_unique_id: Some(uid),
        is_mounting: Some(is_mounting),
        riding_unique_id: Some(mount),
        error_code: None,
    })
}
