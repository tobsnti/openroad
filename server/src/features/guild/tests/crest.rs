//! Who gives a guild or a union a crest, and whose clients get the picture.

use packets::agent::guild_union::UnionLeaveRequest;

use super::union::union_of;
use super::*;
use crate::features::testing::scene::item;
use crate::features::testing::{arrive, depart, enter, frames, row, teleport};

/// `ITEM_ETC_GUILD_CREST_USER` and `_DELETE`, and the same two for a union.
const REGISTER: u32 = 9268;
const DELETE: u32 = 9269;
const UNION_REGISTER: u32 = 9270;
const UNION_DELETE: u32 = 9271;

pub(super) fn add_items(refdata: &mut RefData) {
    let rows = [
        (REGISTER, "1", "1"),
        (DELETE, "1", "2"),
        (UNION_REGISTER, "2", "1"),
        (UNION_DELETE, "2", "2"),
    ];
    for (id, of, what) in rows {
        let id = id.to_string();
        let kind = [(1, &*id), (9, "3"), (10, "3"), (11, "12"), (12, "2")];
        let row = row(161, &[&kind[..], &[(118, of), (120, what)]].concat());
        refdata.add_items(&row).unwrap();
    }
}

/// Where a character has the item `ref_id`.
fn slot(ref_id: u32) -> u8 {
    20 + (ref_id - REGISTER) as u8
}

/// Everybody has five of each item, and the first `guilds` guilds are at level 5.
fn equip(world: &mut World, cast: &[(SessionId, u32)], guilds: u32) {
    for (_, uid) in cast {
        let bag = &mut world.player_mut(*uid).unwrap().character.bag;
        bag.extend((REGISTER..=UNION_DELETE).map(|id| item(slot(id), id, 5)));
    }
    for number in 1..=guilds {
        roster::guild_mut(world, number).level = 5;
    }
}

/// [`two`] at level 5.
fn with_items() -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast, _) = two();
    equip(&mut world, &cast, 1);
    (world, cast)
}

/// `session` uses the item `ref_id`. One that registers a crest comes with a picture that
/// is all `place`.
fn use_item(world: &mut World, session: SessionId, ref_id: u32, place: u8) {
    let registers = [REGISTER, UNION_REGISTER].contains(&ref_id);
    let picture = vec![place; if registers { 256 } else { 0 }];
    let request = [&[slot(ref_id), 0x6C, 0x16][..], &picture].concat();
    world.receive(session, 0x704C, request.into());
}

/// What `session` was told of its items and of crests.
fn heard(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = frames(world, session);
    frames.retain(|(opcode, _)| [0x3257, 0xB04C].contains(opcode));
    frames
}

/// 0xB04C: `left` of the item `ref_id` are left.
fn used(ref_id: u32, left: u8) -> (u16, Vec<u8>) {
    (0xB04C, vec![1, slot(ref_id), left, 0, 0x6C, 0x16])
}

/// 0x3257: the crest of guild 1 (3), or of its union (4), is all `place`.
fn looks(kind: u8, place: u8) -> (u16, Vec<u8>) {
    let head = [kind, 1, 0, 0, 0];
    (0x3257, [&head[..], &[place; 256]].concat())
}

/// 0x3257: the crest of guild 1 has this revision now.
fn has(revision: u8) -> (u16, Vec<u8>) {
    let head = [&[1, 1, 0, 0, 0][..], &text("OpenRoad")].concat();
    (0x3257, [&head[..], &[revision, 0, 0, 0]].concat())
}

/// Rin is in no guild and sees none of its members.
#[test]
fn a_new_crest_is_shown_to_everybody() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = with_items();
    teleport(&mut world, rin, 300.0, 1419.0);
    use_item(&mut world, hero, REGISTER, 9);
    let to_hero = [used(REGISTER, 4), looks(3, 9), has(1)];
    assert_eq!(heard(&mut world, hero), to_hero);
    assert_eq!(heard(&mut world, kiro), to_hero[1..]);
    assert_eq!(heard(&mut world, rin), to_hero[1..2]);
}

/// Rin is in no guild. The guild is at level 3, then at 4.
#[test]
fn who_may_not_change_the_crest_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = with_items();
    let refuses = |world: &mut World, session, ref_id, code| {
        use_item(world, session, ref_id, 9);
        assert_eq!(heard(world, session), [(0xB04C, refusal(code))]);
    };
    refuses(&mut world, rin, REGISTER, 0x18BA);
    roster::guild_mut(&mut world, 1).level = 3;
    refuses(&mut world, hero, REGISTER, 0x18BB);
    roster::guild_mut(&mut world, 1).level = 4;
    refuses(&mut world, kiro, REGISTER, 0x18BC);
    refuses(&mut world, hero, DELETE, 2);
    let without_a_picture = [slot(REGISTER), 0x6C, 0x16];
    world.receive(hero, 0x704C, without_a_picture.to_vec().into());
    assert_eq!(heard(&mut world, hero), [(0xB04C, refusal(2))]);

    use_item(&mut world, hero, REGISTER, 9);
    drop_frames(&mut world, &[(hero, 0)]);
    refuses(&mut world, hero, REGISTER, 2);
}

/// Rin is in no guild, but sees its members. With the same revision a client would not
/// see that the crest is another.
#[test]
fn the_next_crest_has_another_revision() {
    let (mut world, cast) = with_items();
    let [(hero, _), _, (rin, _)] = cast;
    use_item(&mut world, hero, REGISTER, 9);
    drop_frames(&mut world, &cast);
    use_item(&mut world, hero, DELETE, 0);
    assert_eq!(heard(&mut world, hero), [used(DELETE, 4), has(0)]);
    assert_eq!(heard(&mut world, rin), [has(0)]);

    let mut world = restart(world);
    let (hero, _) = enter(&mut world, "Hero");
    use_item(&mut world, hero, REGISTER, 8);
    let shown = [used(REGISTER, 3), looks(3, 8), has(2)];
    assert_eq!(heard(&mut world, hero), shown);
}

#[test]
fn a_crest_outlives_the_server() {
    let (mut world, [(hero, _), ..]) = with_items();
    use_item(&mut world, hero, REGISTER, 9);

    let mut world = restart(world);
    let (kiro, _) = enter(&mut world, "Kiro");
    assert_eq!(heard(&mut world, kiro), [looks(3, 9)]);
    assert_eq!(roster::guild(&world, 1).crest.revision(), 1);
}

/// While the client of Kiro loads a place, the guild gets another crest.
#[test]
fn a_client_gets_each_picture_once() {
    let (mut world, cast) = with_items();
    let [(hero, _), (kiro, _), _] = cast;
    use_item(&mut world, hero, REGISTER, 9);
    drop_frames(&mut world, &cast);
    let kiro_uid = teleport(&mut world, kiro, 975.0, 1419.0);
    assert_eq!(heard(&mut world, kiro), []);

    depart(&mut world, kiro_uid);
    use_item(&mut world, hero, DELETE, 0);
    use_item(&mut world, hero, REGISTER, 8);
    assert_eq!(heard(&mut world, kiro), []);
    arrive(&mut world, kiro);
    assert_eq!(heard(&mut world, kiro), [looks(3, 8)]);
}

/// Rin's guild is in no union, and Kiro's is not the master guild of its own.
#[test]
fn the_master_guild_gives_its_union_a_crest() {
    let (mut world, cast, _) = union_of(2);
    let [(hero, _), (kiro, _), (rin, _)] = cast;
    equip(&mut world, &cast, 3);
    for (session, code) in [(rin, 0x18BD), (kiro, 0x18BC)] {
        use_item(&mut world, session, UNION_REGISTER, 9);
        let refused = (0xB04C, refusal(code));
        assert_eq!(heard(&mut world, session), [refused]);
    }
    roster::guild_mut(&mut world, 1).level = 4;
    use_item(&mut world, hero, UNION_REGISTER, 9);
    let refused = (0xB04C, refusal(0x18BB));
    assert_eq!(heard(&mut world, hero), [refused]);

    roster::guild_mut(&mut world, 1).level = 5;
    use_item(&mut world, hero, UNION_REGISTER, 9);
    let head = [2, 1, 0, 0, 0, 2];
    let names = [text("OpenRoad"), text("Wolves")].concat();
    let has = (0x3257, [&head[..], &names, &[1, 0, 0, 0]].concat());
    let to_hero = [used(UNION_REGISTER, 4), looks(4, 9), has];
    assert_eq!(heard(&mut world, hero), to_hero);
    for session in [kiro, rin] {
        assert_eq!(heard(&mut world, session), to_hero[1..]);
    }

    // The union ends, and its crest does.
    send(&mut world, kiro, UnionLeaveRequest);
    let crest = &roster::guild(&world, 1).union_crest;
    assert_eq!((crest.revision(), crest.last), (0, 1));
}
