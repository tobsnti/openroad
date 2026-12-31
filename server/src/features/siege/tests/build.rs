//! What the guilds build in the fortress of Jangan in the war for it, which the Reds hold.

use packets::agent::prelude::ItemUseRequest;
use packets::agent::siege_request::{SiegeDone, SiegeResponse};

use super::structures::{fortress, inside, structure, BARRICADE, BUILT_POST, POST};
use super::war::war_in;
use super::*;
use crate::features::siege::structures::of;
use crate::features::siege::war::end;
use crate::store::Item;

/// `ITEM_FORT_MANUAL_BATTLECAMP` and `ITEM_FORT_MANUAL_BARRICADE` in the itemdata.
pub(super) const CAMP: u32 = 10590;
pub(super) const BARS: u32 = 10591;

/// The numbers of the places for them, and of the gate.
pub(super) const CAMP_PLACE: u32 = 127;
pub(super) const BARS_PLACE: u32 = 109;
pub(super) const GATE_PLACE: u32 = 88;

/// A return scroll.
pub(super) const SCROLL: u32 = 61;

/// With the scroll and the two items as in the user's data: how far they reach, and whose posts
/// they are for.
pub(super) fn with_items(mut refdata: RefData) -> RefData {
    let kind = [(9, "3"), (10, "3"), (11, "3"), (12, "1")];
    let what = [(1, "61"), (118, "30000"), (123, "RESURRECT")];
    let scroll = row(161, &[&what[..], &kind].concat());
    refdata.add_items(&scroll).unwrap();
    for (id, reach, posts) in [(CAMP, "200", "3"), (BARS, "100", "7")] {
        let id = id.to_string();
        let what = [(1, &*id), (94, reach), (126, posts)];
        let kind = [(9, "3"), (10, "3"), (11, "3"), (12, "8")];
        let item = row(161, &[&what[..], &kind].concat());
        refdata.add_items(&item).unwrap();
    }
    refdata
}

/// What the character is sent who has one such item in slot 13 and uses it so.
pub(super) fn uses(
    world: &mut World,
    who: (SessionId, u32),
    item: u32,
    request: ItemUseRequest,
) -> Vec<(u16, Vec<u8>)> {
    let bag = &mut world.player_mut(who.1).unwrap().character.bag;
    bag.retain(|item| item.slot != 13);
    bag.push(Item::one(13, item));
    frames(world, who.0);
    send(world, who.0, request);
    frames(world, who.0)
}

/// The same with an item for a place.
pub(super) fn builds(
    world: &mut World,
    who: (SessionId, u32),
    item: u32,
    (fortress, place): (u32, u32),
) -> Vec<(u16, Vec<u8>)> {
    let request = ItemUseRequest::WithPlace {
        slot: 13,
        type_id: 0x41EC,
        fortress,
        place,
    };
    uses(world, who, item, request)
}

/// Why the item cannot be used there.
fn refusal(world: &mut World, who: (SessionId, u32), item: u32, at: (u32, u32)) -> u16 {
    let answers = builds(world, who, item, at);
    reason(world, who.1, &answers)
}

/// The code in what the character `uid` was sent, who has the item still.
pub(super) fn reason(world: &World, uid: u32, answers: &[(u16, Vec<u8>)]) -> u16 {
    let bag = &world.player(uid).unwrap().character.bag;
    assert!(bag.iter().any(|kept| kept.slot == 13), "it is used up");
    match answers
        .iter()
        .map(|(_, body)| &body[..])
        .collect::<Vec<_>>()[..]
    {
        [&[2, low, high]] => u16::from_le_bytes([low, high]),
        _ => panic!("no refusal: {answers:?}"),
    }
}

/// What stands at the place: its model, its HP and its guild.
pub(super) fn stands(world: &World, place: u32) -> Option<(u32, u32, u32)> {
    let mut there = of(world, 1).filter(|(.., structure)| structure.place == place);
    let (_, monster, structure) = there.next()?;
    Some((monster.ref_id, monster.hp, structure.guild))
}

#[test]
fn a_guild_that_attacks_has_one_command_post() {
    let (mut world, [_, kiro, zoe, _]) = war_in(with_items(fortress()));
    let blues = world.guild_of(kiro.1).unwrap();
    assert_eq!(stands(&world, CAMP_PLACE), Some((POST, 0, 0)));
    let answers = builds(&mut world, kiro, CAMP, (1, CAMP_PLACE));
    let done = SiegeDone::Upgraded {
        fortress_id: 1,
        place: CAMP_PLACE,
        choice: 0,
    };
    assert_eq!(answers.last(), Some(&wire(SiegeResponse::Done(done))));
    let bag = &world.player(kiro.1).unwrap().character.bag;
    assert!(bag.iter().all(|item| item.slot != 13));
    assert_eq!(
        stands(&world, CAMP_PLACE),
        Some((BUILT_POST, 300_000, blues))
    );
    // The last of the structures that everybody in the fortress is told of.
    let numbers = [CAMP_PLACE, BUILT_POST, 300_000].map(u32::to_le_bytes);
    let post = [&numbers.concat()[..], b"\0\0\x01\x05\0Blues"].concat();
    let [(_, list)] = &told(&mut world, zoe.0)[..] else {
        panic!("one list");
    };
    assert!(list.ends_with(&post), "{list:?}");
    assert_eq!(refusal(&mut world, kiro, CAMP, (1, CAMP_PLACE)), 0x18E8);
    assert_eq!(refusal(&mut world, zoe, CAMP, (1, CAMP_PLACE)), 0x18F1);
    let post = structure(&world, BUILT_POST);
    world.monster_mut(post).unwrap().hp = 0;
    world.structure_struck(zoe.1, post, 1);
    assert_eq!(stands(&world, CAMP_PLACE), Some((POST, 0, 0)));
    builds(&mut world, zoe, CAMP, (1, CAMP_PLACE));
    let greens = world.guild_of(zoe.1).unwrap();
    assert_eq!(
        stands(&world, CAMP_PLACE),
        Some((BUILT_POST, 300_000, greens))
    );
}

#[test]
fn a_guild_that_holds_a_fortress_builds_barricades() {
    let (mut world, [hero, kiro, ..]) = war_in(with_items(fortress()));
    assert_eq!(stands(&world, BARS_PLACE), None);
    let answers = builds(&mut world, hero, BARS, (1, BARS_PLACE));
    let done = SiegeDone::Built {
        fortress_id: 1,
        place: BARS_PLACE,
    };
    assert_eq!(answers.last(), Some(&wire(SiegeResponse::Done(done))));
    let reds = world.guild_of(hero.1).unwrap();
    let whole = Some((BARRICADE, 80_000, reds));
    assert_eq!(stands(&world, BARS_PLACE), whole);
    assert_eq!(refusal(&mut world, hero, BARS, (1, BARS_PLACE)), 0x18F4);
    let bars = structure(&world, BARRICADE);
    world.monster_mut(bars).unwrap().hp = 0;
    world.structure_struck(kiro.1, bars, 1);
    assert_eq!(stands(&world, BARS_PLACE), None);
    builds(&mut world, hero, BARS, (1, BARS_PLACE));
    assert_eq!(stands(&world, BARS_PLACE), whole);
}

#[test]
fn who_cannot_build_is_told_why() {
    let (mut world, [hero, kiro, ..]) = war_in(with_items(fortress()));
    let mut why = |who, item, at| refusal(&mut world, who, item, at);
    assert_eq!(why(kiro, CAMP, (1, 999)), 2);
    assert_eq!(why(kiro, CAMP, (1, GATE_PLACE)), 0x18D6);
    assert_eq!(why(hero, CAMP, (1, CAMP_PLACE)), 0x18E3);
    assert_eq!(why(kiro, BARS, (1, BARS_PLACE)), 0x18E5);
    assert_eq!(why(kiro, CAMP, (6, CAMP_PLACE)), 0x18D7);
    let blues = world.guild_of(kiro.1).unwrap();
    let id = world.player(kiro.1).unwrap().character.id;
    world.set_siege_post(blues, id, 0);
    assert_eq!(refusal(&mut world, kiro, CAMP, (1, CAMP_PLACE)), 0x18E6);
    world.set_siege_post(blues, id, 1);
    let far = inside(954.0 + 201.0);
    world.player_mut(kiro.1).unwrap().character.position = far;
    assert_eq!(refusal(&mut world, kiro, CAMP, (1, CAMP_PLACE)), 0x18D8);
    end(&mut world);
    assert_eq!(refusal(&mut world, hero, BARS, (1, BARS_PLACE)), 0x18E2);
}
