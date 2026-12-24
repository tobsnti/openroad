//! A click on an NPC in-process: its selection, a talk and its end.

use packets::agent::prelude::{CloseTalkRequest, SelectEntityRequest, TalkRequest};
use packets::Packet;

use super::FORTRESS;
use crate::features::testing::{character, frames, model_row, send, shard};
use crate::refdata::RefData;

/// The smith of Jangan by the hero, a warehouse one region east, and an NPC
/// two regions east, out of its sight (`npcpos.txt`).
const NPCPOS: &str = "2003\t25000\t332.73001\t0.0\t1406.7\r\n\
                      2013\t25001\t980.79999\t-32.43\t989.13\r\n\
                      2028\t25002\t100.0\t0.0\t100.0\r\n";

/// The characterdata row of an NPC model with its fortress (column 55).
fn npc_row(id: u32, fortress: &str) -> String {
    let row = model_row(id, [1, 2, 2], [0, 0]);
    let mut row: Vec<&str> = row.split('\t').collect();
    row[55] = fortress;
    row.join("\t")
}

/// The smith (a Jangan fortress NPC) and the warehouse, selected, talked to
/// and closed: the selection carries the options and, for the smith only,
/// the fortress's two bytes; a talk about an option the NPC does not offer,
/// or about an id the client was not shown, is refused.
#[test]
fn an_npc_is_selected_talked_to_and_closed() {
    let mut refdata = RefData::default();
    for (id, fortress) in [(2003, "FORTRESS_JANGAN"), (2013, "xxx"), (2028, "xxx")] {
        refdata.add_characters(&npc_row(id, fortress));
    }
    refdata.add_fortresses(FORTRESS).unwrap();
    refdata.add_npcs(NPCPOS).unwrap();
    let hero = character("Hero", 969.0, 1419.0);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, _) = cast[0];
    let uid = |ref_id| world.npcs().find(|(_, n)| n.ref_id == ref_id).unwrap().0;
    let [smith, warehouse, far] = [2003, 2013, 2028].map(uid);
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
    assert_eq!(ask(talk(smith, 1)), [(0xB046, vec![0x01, 0x01])]);
    assert_eq!(ask(talk(smith, 3)), [refused()]);
    assert_eq!(ask(talk(far, 1)), [refused()]);
    let close = CloseTalkRequest { unique_id: smith };
    assert_eq!(ask(close.into()), [(0xB04B, vec![0x01])]);
}
