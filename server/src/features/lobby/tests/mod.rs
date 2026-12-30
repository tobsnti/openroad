//! A lobby and what one can start with. The requests are the client's bytes.

mod creating;
mod deleting;
mod join;
mod looks;

use bytes::Bytes;
use packets::agent::prelude::{CharacterCreate, CharacterSelectionActionRequest, LobbyCharacter};

use crate::features::testing::{
    self, character, choosing, empty_shard, frames, on_store, row, wire, EUROPEAN, MODEL,
};
use crate::refdata::RefData;
use crate::world::{SessionId, World};

const CHEST: u32 = 3637;
const LEGS: u32 = 3638;
const BOOTS: u32 = 3639;
const SWORD: u32 = 3632;
const SPEAR: u32 = 3634;
const BOW: u32 = 3636;
const ARROWS: u32 = 3655;
const SHIELD: u32 = 10886;
const LIGHT_LEGS: u32 = 3644;
const CHEST_FOR_MEN: u32 = 3650;
const EUROPEAN_SWORD: u32 = 10000;
const EUROPEAN_SHIELD: u32 = 10896;
const CROSSBOW: u32 = 10891;
const BOLTS: u32 = 10885;
/// The sword two captured requests asked for in vain.
const SOLD_SWORD: u32 = 71;

/// An item, its code name, its TypeIDs 2 to 4, and its race, its sex and
/// whether it takes both hands.
const ITEMS: [(u32, &str, [&str; 3], [&str; 3]); 15] = [
    (CHEST, "CHEST_DEF", ["1", "3", "3"], ["0", "2", "0"]),
    (LEGS, "LEGS_DEF", ["1", "3", "4"], ["0", "2", "0"]),
    (BOOTS, "BOOTS_DEF", ["1", "3", "6"], ["0", "2", "0"]),
    (SWORD, "SWORD_DEF", ["1", "6", "2"], ["0", "2", "0"]),
    (SPEAR, "SPEAR_DEF", ["1", "6", "4"], ["0", "2", "1"]),
    (BOW, "BOW_DEF", ["1", "6", "6"], ["0", "2", "1"]),
    (
        ARROWS,
        "ITEM_ETC_AMMO_ARROW_01_DEF",
        ["3", "4", "1"],
        ["3", "2", "0"],
    ),
    (
        SHIELD,
        "ITEM_CH_SHIELD_01_A_DEF",
        ["1", "4", "1"],
        ["0", "2", "0"],
    ),
    (LIGHT_LEGS, "LIGHT_DEF", ["1", "2", "4"], ["0", "2", "0"]),
    (CHEST_FOR_MEN, "MEN_DEF", ["1", "3", "3"], ["0", "1", "0"]),
    (EUROPEAN_SWORD, "EU_DEF", ["1", "6", "2"], ["1", "2", "0"]),
    (
        EUROPEAN_SHIELD,
        "ITEM_EU_SHIELD_01_A_DEF",
        ["1", "4", "2"],
        ["1", "2", "0"],
    ),
    (CROSSBOW, "CROSSBOW_DEF", ["1", "6", "12"], ["1", "2", "1"]),
    (
        BOLTS,
        "ITEM_ETC_AMMO_BOLT_01_DEF",
        ["3", "4", "2"],
        ["3", "2", "0"],
    ),
    (SOLD_SWORD, "SWORD", ["1", "6", "2"], ["0", "2", "0"]),
];

fn refdata() -> RefData {
    let mut refdata = RefData::default();
    for (id, code, [two, three, four], [race, sex, two_handed]) in ITEMS {
        let id = id.to_string();
        let columns = [
            (1, id.as_str()),
            (2, code),
            (9, "3"),
            (10, two),
            (11, three),
            (12, four),
            (14, race),
            (58, sex),
            (93, two_handed),
        ];
        refdata.add_items(&row(161, &columns)).unwrap();
    }
    refdata
}

/// The next server, which finds what `world` stored.
fn later(world: &mut World) -> World {
    on_store(world.take_store(), refdata(), |_| {})
}

/// Hero and Kiro, each in an account of its own.
fn world() -> World {
    let cast = ["Hero", "Kiro"].map(|name| character(name, 969.0, 1419.0));
    empty_shard(refdata(), |_| {}, cast.to_vec())
}

/// [`world`], with the account of Hero in the lobby.
fn lobby() -> (World, SessionId) {
    let mut world = world();
    let session = choosing(&mut world, "Hero");
    frames(&mut world, session);
    (world, session)
}

/// The answer (0xB007) to `body` in a 0x7007.
fn ask(world: &mut World, session: SessionId, body: &[u8]) -> Vec<u8> {
    world.receive(session, 0x7007, Bytes::copy_from_slice(body));
    let seen = frames(world, session);
    let [(0xB007, answer)] = &seen[..] else {
        panic!("{seen:02X?}");
    };
    answer.clone()
}

/// The body of a request that names a character.
fn named(action: u8, name: &str) -> Vec<u8> {
    let length = u16::try_from(name.len()).unwrap().to_le_bytes();
    [&[action], &length[..], name.as_bytes()].concat()
}

fn wish(name: &str) -> CharacterCreate {
    CharacterCreate {
        name: name.to_owned(),
        ref_obj_id: MODEL,
        scale: 0x22,
        chest: CHEST,
        pants: LEGS,
        boots: BOOTS,
        weapon: SWORD,
    }
}

/// What the lobby answers to a wish for a character.
fn create(world: &mut World, session: SessionId, wish: CharacterCreate) -> Vec<u8> {
    let (_, body) = wire(CharacterSelectionActionRequest {
        action: packets::agent::prelude::CharacterSelectionAction::Create,
        name: None,
        create: Some(wish),
    });
    ask(world, session, &body)
}

fn listed(world: &mut World, session: SessionId) -> Vec<LobbyCharacter> {
    let answer = ask(world, session, &[2]);
    testing::listed(&[(0xB007, answer)])
}
