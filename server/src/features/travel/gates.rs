//! The gates one walks through: into a dungeon, out of it, and from floor to
//! floor. The client asks for nothing: who walks into the zone of a gate is
//! moved by the server [F OpenVSRO, e404152d5].

use bytes::Bytes;
use packets::agent::ingame::{NoticeUpdate, TeleportResponse};
use packets::Packet;

use super::teleport::{link, start};
use crate::registrar::Registrar;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.on_zone(enter);
}

/// What the client is told with 0x300C when a gate does not take a rider
/// [F OpenVSRO, e404152d5].
const RIDING: u16 = 0x0C04;

/// The character `uid` came into `zone`. If that is a gate, its link takes the
/// character on at once, for nothing. Who rides or is out of its levels is
/// refused and walks on [F OpenVSRO, e404152d5].
///
/// A gate has the name of a teleport point, in small letters, and one link
/// leads from there: so it is with all 68 in the user's data.
fn enter(world: &mut World, uid: u32, zone: &str) {
    let table = world.refdata().teleports();
    let mut points = table.info.iter();
    let gate = points.find(|(_, point)| point.codename.eq_ignore_ascii_case(zone));
    let links = gate.and_then(|(gate, _)| Some((*gate, table.links.get(gate)?.first()?)));
    let Some((gate, leads)) = links else {
        return;
    };
    let player = world.player(uid).expect("who walks is a player");
    let session = player.session;
    let refused = if world.rides(uid) {
        let (code, tail) = (RIDING, Bytes::new());
        Packet::NoticeUpdate(NoticeUpdate::Raw { code, tail })
    } else {
        let transport = world.cargo(uid).map(|cargo| cargo.in_reach);
        let (to, c) = (leads.destination, &player.character);
        match link(table, gate, to, c, transport, None) {
            Ok((to, _)) => {
                start(world, uid, to);
                return;
            }
            Err(code) => Packet::TeleportResponse(TeleportResponse::Status { code }),
        }
    };
    world.send(session, refused);
}
