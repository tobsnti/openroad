//! The item that says something to everyone in the game (TypeID 3/3/3/5).

use packets::agent::prelude::{ChatUpdate, ItemUseRequest};
use packets::Packet;

use super::{cut, everyone};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.item_with((3, 3, 3, 5), may_say, say);
}

/// What the original answers whom it does not let speak [F OpenVSRO, e404152d5]. It passes an
/// empty line on, which its client never sends; here that costs no item.
const NOT_SAID: u16 = 2;

fn may_say(_: &World, _: u32, _: u32, request: &ItemUseRequest) -> Result<(), u16> {
    match request {
        ItemUseRequest::WithName { name, .. } if !name.is_empty() => Ok(()),
        _ => Err(NOT_SAID),
    }
}

/// The line comes after the answer, for in the original it goes by another server first
/// [F OpenVSRO, e404152d5].
fn say(world: &mut World, uid: u32, _: u32, request: ItemUseRequest) {
    let speaker = world.player(uid);
    let (Some(speaker), ItemUseRequest::WithName { name, .. }) = (speaker, request) else {
        return;
    };
    let line = ChatUpdate::Global {
        sender: speaker.character.name.clone(),
        message: cut(name),
    };
    let hearers = everyone(world);
    world.broadcast(&hearers, Packet::ChatUpdate(line));
}

#[cfg(test)]
mod tests {
    use packets::agent::prelude::ItemUseResponse;

    use super::*;
    use crate::features::testing::{character, frames, opcodes, row, send, shard, wire};
    use crate::refdata::RefData;
    use crate::store::{Character, Item};
    use crate::world::SessionId;

    /// `ITEM_MALL_GLOBAL_CHATTING` in the itemdata.
    const CALL: u32 = 3851;

    /// Ann, who has two of the item, and Bela, too far away to see her.
    fn two() -> (World, [(SessionId, u32); 2]) {
        let id = CALL.to_string();
        let type_ids = [(9, "3"), (10, "3"), (11, "3"), (12, "5")];
        let mut refdata = RefData::default();
        let call = row(161, &[&[(1, &*id)], &type_ids[..]].concat());
        refdata.add_items(&call).unwrap();
        let ann = Character {
            bag: vec![Item {
                count: 2,
                ..Item::one(13, CALL)
            }],
            ..character("Ann", 969.0, 1419.0)
        };
        let cast = vec![ann, character("Bela", 100.0, 100.0)];
        let (world, cast) = shard(refdata, |_| {}, cast);
        (world, [cast[0], cast[1]])
    }

    fn call(words: &str) -> ItemUseRequest {
        ItemUseRequest::WithName {
            slot: 13,
            type_id: 0x29EC,
            name: words.to_owned(),
        }
    }

    #[test]
    fn everyone_in_the_game_reads_the_line() {
        let (mut world, [(ann, _), (bela, _)]) = two();
        send(&mut world, ann, call("Hi"));
        let line = wire(ChatUpdate::Global {
            sender: "Ann".to_owned(),
            message: "Hi".to_owned(),
        });
        assert_eq!(frames(&mut world, bela), [line.clone()]);
        let seen = frames(&mut world, ann);
        assert_eq!(opcodes(&seen), [0xB04C, 0x305C, 0x3026]);
        assert_eq!(seen[2], line);
    }

    #[test]
    fn an_empty_line_costs_no_item() {
        let (mut world, [(ann, uid), (bela, _)]) = two();
        send(&mut world, ann, call(""));
        let refusal = ItemUseResponse::Error { code: NOT_SAID };
        assert_eq!(frames(&mut world, ann), [wire(refusal)]);
        assert_eq!(frames(&mut world, bela), []);
        assert_eq!(world.player(uid).unwrap().character.bag[0].count, 2);
    }
}
