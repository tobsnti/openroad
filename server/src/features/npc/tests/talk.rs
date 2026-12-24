//! A click on an NPC in-process: its selection, a talk and its end.

use packets::agent::prelude::{CloseTalkRequest, SelectEntityRequest, TalkRequest};
use packets::Packet;

use super::{npc, npc_row, FORTRESS};
use crate::features::npc::talk::talks_about;
use crate::features::testing::{character, frames, send, shard, teleport};
use crate::refdata::RefData;

/// The smith of Jangan by the hero, a warehouse one region east, and an NPC
/// two regions east, out of its sight (`npcpos.txt`).
const NPCPOS: &str = "2003\t25000\t332.73001\t0.0\t1406.7\r\n\
                      2013\t25001\t980.79999\t-32.43\t989.13\r\n\
                      2028\t25002\t100.0\t0.0\t100.0\r\n";

/// The smith (a Jangan fortress NPC) and the warehouse, selected, talked to
/// and closed: the selection carries the options and, for the smith only,
/// the fortress's two bytes; a talk about an option the NPC does not offer,
/// or about an id the client was not shown, is refused.
#[test]
fn an_npc_is_selected_talked_to_and_closed() {
    let mut refdata = RefData::default();
    for (id, fortress) in [(2003, "FORTRESS_JANGAN"), (2013, "xxx"), (2028, "xxx")] {
        refdata.add_characters(&npc_row(id, "0", fortress)).unwrap();
    }
    refdata.add_fortresses(FORTRESS).unwrap();
    refdata.add_npcs(NPCPOS).unwrap();
    let hero = character("Hero", 969.0, 1419.0);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, _) = cast[0];
    let [smith, warehouse, far] = [2003, 2013, 2028].map(|ref_id| npc(&world, ref_id));
    let mut ask = |packet: Packet| {
        send(&mut world, s, packet);
        frames(&mut world, s)
    };
    let select = |unique_id| SelectEntityRequest { unique_id }.into();
    let talk = |unique_id, talk_flag| {
        TalkRequest {
            unique_id,
            talk_flag,
        }
        .into()
    };
    let selected = |uid: u32, tail: &[u8]| (0xB045, [&[1], &uid.to_le_bytes()[..], tail].concat());
    assert_eq!(
        ask(select(smith)),
        [selected(smith, &[0, 4, 1, 2, 4, 0x20, 0, 0, 0])]
    );
    assert_eq!(
        ask(select(warehouse)),
        [selected(warehouse, &[0, 2, 1, 3, 0])]
    );
    let refused = || (0xB046, vec![0x02, 0x00, 0x00]);
    assert_eq!(ask(talk(smith, 3)), [refused()]);
    assert_eq!(ask(talk(far, 1)), [refused()]);
    assert_eq!(ask(talk(smith, 1)), [(0xB046, vec![0x01, 0x01])]);
    let close = CloseTalkRequest { unique_id: smith };
    assert_eq!(ask(close.into()), [(0xB04B, vec![0x01])]);
}

/// A talk lasts until its client closes it, or until the character leaves for
/// another place.
#[test]
fn a_talk_ends_with_its_close_or_a_teleport() {
    let mut refdata = RefData::default();
    refdata.add_characters(&npc_row(2003, "0", "xxx")).unwrap();
    refdata.add_npcs(NPCPOS).unwrap();
    let hero = character("Hero", 969.0, 1419.0);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, uid) = cast[0];
    let smith = npc(&world, 2003);
    let talk = TalkRequest {
        unique_id: smith,
        talk_flag: 1,
    };
    send(&mut world, s, talk.clone());
    assert!(talks_about(&world, uid, smith, 1));
    assert!(!talks_about(&world, uid, smith, 2));
    send(&mut world, s, CloseTalkRequest { unique_id: smith });
    assert!(!talks_about(&world, uid, smith, 1));
    send(&mut world, s, talk);
    let again = teleport(&mut world, s, 969.0, 1419.0);
    assert!(!talks_about(&world, uid, smith, 1));
    assert!(!talks_about(&world, again, smith, 1));
}
