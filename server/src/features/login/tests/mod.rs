mod join;
mod logout;
mod ticket;

use bytes::Bytes;
use packets::agent::prelude::LobbyCharacter;
use packets::Packet;

use crate::features::testing::character;
use crate::store::Character;

/// Hero is stored with more HP and MP than the 346 its STR and INT of 29 make
/// at level 10.
fn hero() -> Character {
    Character {
        max_level: 12,
        strength: 29,
        intellect: 29,
        hp: 489,
        mp: 489,
        // The seven Chinese masteries, as every captured record lists them.
        masteries: [257, 258, 259, 273, 274, 275, 276]
            .map(|id| (id, 0))
            .to_vec(),
        skills: vec![3],
        ..character("Hero", 969.0, 1419.0)
    }
}

/// The characters the lobby's answer (0xB007) in `seen` lists.
fn listed(seen: &[(u16, Vec<u8>)]) -> Vec<LobbyCharacter> {
    let (opcode, body) = seen.iter().find(|f| f.0 == 0xB007).expect("a list");
    let answer = Packet::deserialize(*opcode, Bytes::copy_from_slice(body));
    let Ok(Packet::CharacterSelectionActionResponse(answer)) = answer else {
        panic!("0xB007 does not decode");
    };
    answer.characters.expect("a list on success").characters
}
