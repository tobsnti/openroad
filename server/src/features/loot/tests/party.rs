//! What becomes of what one of a party picks up, in-process.

use packets::agent::party::PartySetup;

use super::{goods, hero};
use crate::features::testing::gold::{add_piles, drop_pile, pickup};
use crate::features::testing::{character, found_party, frames, send, shard, steps};
use crate::placed::Owner;
use crate::world::{SessionId, World};

/// Hero, Kiro and Rin, 6 and 11 units east of her, in a party with `setup` that
/// Hero leads. They have no gold.
fn three(setup: u8) -> (World, [(SessionId, u32); 3]) {
    let mut refdata = goods();
    add_piles(&mut refdata);
    let kiro = character("Kiro", 975.0, 1419.0);
    let rin = character("Rin", 980.0, 1419.0);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero(), kiro, rin]);
    found_party(&mut world, &cast, setup);
    (world, cast.try_into().expect("three came in"))
}

/// The client of `picker` asks for `item`, which lies in its reach; what the
/// clients of all three are sent in the step after.
fn picks_up(
    world: &mut World,
    cast: [(SessionId, u32); 3],
    picker: usize,
    item: u32,
) -> [Vec<(u16, Vec<u8>)>; 3] {
    steps(world, 1);
    send(world, cast[picker].0, pickup(item));
    for (session, _) in cast {
        frames(world, session);
    }
    steps(world, 1);
    cast.map(|(session, _)| frames(world, session))
}

fn gold(world: &World, cast: [(SessionId, u32); 3]) -> [u64; 3] {
    cast.map(|(_, uid)| world.player(uid).unwrap().character.gold)
}

/// Gold that is kept for Hero is anybody's of her party where that shares its
/// items. Where it shares only the EXP, Kiro is refused.
#[test]
fn what_is_kept_for_a_member_is_not_kept_from_a_party_that_shares_it() {
    let picked_up = |setup| {
        let (mut world, cast) = three(setup);
        let pile = drop_pile(&mut world, 47, 980.0, 1419.0);
        let until = u64::MAX;
        world.ground_item_mut(pile).unwrap().owner = Some(Owner { jid: 1, until });
        picks_up(&mut world, cast, 1, pile);
        gold(&world, cast)
    };
    assert_eq!(picked_up(PartySetup::ITEM_SHARED), [0, 47, 0]);
    assert_eq!(picked_up(PartySetup::EXP_SHARED), [0, 0, 0]);
}
