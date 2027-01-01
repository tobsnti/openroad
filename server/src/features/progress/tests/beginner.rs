//! The marks of a beginner and of a helper: who has one, who sees it, and how long it lasts.

use packets::agent::entity_spawn::SpawnKind;
use packets::agent::name_flags::{NameFlagsRequest, NameFlagsUpdate};

use super::{entered, grant};
use crate::features::testing::client::erase;
use crate::features::testing::{
    character, enter, frames, loading, on_store, own_record, send, wire,
};
use crate::refdata::RefData;
use crate::sight;
use crate::store::Character;
use crate::world::{SessionId, World};

fn at_level(level: u8) -> (World, SessionId, u32) {
    let hero = Character {
        level,
        max_level: level,
        ..character("Hero", 969.0, 1419.0)
    };
    entered(hero, "19\t228490\t47", &[])
}

/// The client of `session` wants the marks `name_flags`; what it hears of its own.
fn wish(world: &mut World, session: SessionId, name_flags: u8) -> Vec<(u16, Vec<u8>)> {
    send(world, session, NameFlagsRequest { name_flags });
    told(world, session)
}

fn told(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = frames(world, session);
    frames.retain(|(opcode, _)| *opcode == 0xB402);
    frames
}

fn has(unique_id: u32, name_flags: u8) -> Vec<(u16, Vec<u8>)> {
    vec![wire(NameFlagsUpdate {
        unique_id,
        name_flags,
    })]
}

#[test]
fn a_character_is_a_beginner_up_to_level_19() {
    let (mut world, hero, uid) = at_level(19);
    assert_eq!(wish(&mut world, hero, 1), has(uid, 1));
    assert_eq!(wish(&mut world, hero, 1), []);
    assert_eq!(wish(&mut world, hero, 0), has(uid, 0));
    assert_eq!(wish(&mut world, hero, 1), has(uid, 1));
    grant(&mut world, uid, 228_490);
    assert_eq!(told(&mut world, hero), has(uid, 0));
    assert_eq!(wish(&mut world, hero, 1), []);
}

/// Anyone can have it, a beginner along with the sprout. Whoever asks for both and is no beginner
/// gets neither.
/// Witness: [F OpenVSRO, e404152d5] alone.
#[test]
fn a_character_of_any_level_is_a_helper() {
    let (mut world, hero, uid) = at_level(19);
    assert_eq!(wish(&mut world, hero, 3), has(uid, 3));
    grant(&mut world, uid, 228_490);
    assert_eq!(told(&mut world, hero), has(uid, 2));
    assert_eq!(wish(&mut world, hero, 0), has(uid, 0));
    assert_eq!(wish(&mut world, hero, 3), []);
    assert_eq!(wish(&mut world, hero, 2), has(uid, 2));
}

/// Hero comes back with its mark after the server ended and another one started. His own record
/// has it, and that for who sees him. Once he is erased, the store would refuse a row that is
/// left.
#[test]
fn the_mark_is_in_the_records_and_outlives_the_server() {
    let (mut world, hero, _) = at_level(1);
    wish(&mut world, hero, 3);
    let mut world = on_store(world.take_store(), RefData::default(), |_| {});
    let hero = loading(&mut world, "Hero");
    let sent = frames(&mut world, hero);
    assert_eq!(own_record(&world, &sent).stats.unwrap().name_flags, 3);
    world.disconnect(hero);
    let (hero, uid) = enter(&mut world, "Hero");
    let shown = sight::character(&world, uid, world.player(uid).unwrap());
    let SpawnKind::Player { bytes, .. } = shown.kind else {
        panic!("a character is shown as a player");
    };
    assert_eq!(bytes.name_flags, 3);
    erase(&mut world, hero, uid);
}
