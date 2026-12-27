//! What becomes of what one of a party picks up, in-process.

use bytes::Bytes;
use packets::agent::ingame::{CharacterPointsUpdate, PartyInviteRequest};
use packets::agent::inventory::PlayerPickupAnimation;
use packets::agent::party::{PartyLeave, PartySetup};

use super::{bag, goods, hero, FOR_A_QUEST, POTION, RARE_BLADE};
use crate::features::combat::api::kill;
use crate::features::loot::share::receiver;
use crate::features::testing::gold::{add_piles, drop_pile, fall, pickup};
use crate::features::testing::{
    character, found_party, frames, item_log, send, shard, steps, teleport, unnumbered, wire,
};
use crate::persist::rows::Value;
use crate::placed::{Dropped, Owner};
use crate::registrar::Registrar;
use crate::store::Item;
use crate::world::{SessionId, World};

/// Hero, Kiro and Rin, 6 and 11 units east of her, in a party with `setup` that
/// Hero leads. They have no gold, and each needs what is for a quest.
fn three(setup: u8) -> (World, [(SessionId, u32); 3]) {
    let mut refdata = goods();
    add_piles(&mut refdata);
    let kiro = character("Kiro", 975.0, 1419.0);
    let rin = character("Rin", 980.0, 1419.0);
    let needs = |r: &mut Registrar| r.wants(|_, _, _| true);
    let (mut world, cast) = shard(refdata, needs, vec![hero(), kiro, rin]);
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

/// Kiro picks up gold three times. Rin, 1048 units away from Hero, does not see
/// it and is too far for a part. Kiro and Hero get 50 of 101; the odd one goes
/// first to Hero, who leads, then to Kiro. The single piece is all Hero's again. The
/// clients are told the gold of their own character and to show what came in
/// (0x304E `01 <u64> 01`), and not even Kiro's is sent a 0xB034.
#[test]
fn a_party_divides_the_gold_one_of_it_picks_up() {
    let (mut world, mut cast) = three(PartySetup::ITEM_SHARED);
    cast[2].1 = teleport(&mut world, cast[2].0, 1900.0, 1900.0);
    let bend = wire(PlayerPickupAnimation {
        unique_id: cast[1].1,
        rotation: 0,
    });
    let picks = [
        (101, Some(51), Some(50)),
        (101, Some(101), Some(101)),
        (1, Some(102), None),
    ];
    for (amount, hero, kiro) in picks {
        let pile = drop_pile(&mut world, amount, 980.0, 1419.0);
        let told = picks_up(&mut world, cast, 1, pile);
        let sees = |total: Option<u64>| {
            let gold = total.map(|amount| CharacterPointsUpdate::Gold { amount, display: 1 });
            let gold = gold.map(wire).into_iter();
            let goes = (0x3016, pile.to_le_bytes().to_vec());
            gold.chain([goes, bend.clone()]).collect::<Vec<_>>()
        };
        let mut kiro = sees(kiro);
        kiro.push((0xB074, vec![2, 0]));
        assert_eq!(told, [sees(hero), kiro, vec![]]);
    }
    assert_eq!(gold(&world, cast), [102, 101, 0]);
}

/// Hero, whose turn it is first, is dead. Of the 101 gold that Rin picks up she
/// gets a third all the same, but the two left over go to Kiro, the next after
/// her, and then to Rin.
#[test]
fn a_dead_member_is_passed_over_and_gets_its_part() {
    let (mut world, cast) = three(PartySetup::ITEM_SHARED);
    assert!(kill(&mut world, cast[0].1));
    for total in [[33, 35, 33], [66, 68, 68]] {
        let pile = drop_pile(&mut world, 101, 985.0, 1419.0);
        picks_up(&mut world, cast, 2, pile);
        assert_eq!(gold(&world, cast), total);
    }
}

/// Each has its own part of the gold in the item log, as what it picked up (30).
#[test]
fn the_item_log_has_the_part_of_each() {
    let (mut world, cast) = three(PartySetup::ITEM_SHARED);
    let pile = drop_pile(&mut world, 30_001, 980.0, 1419.0);
    picks_up(&mut world, cast, 1, pile);
    let line = |character: u32, amount: u64| -> Vec<Value> {
        let who = [30_u8.into(), character.into(), 0_u32.into()];
        let what = [0_u64.into(), 0_u32.into(), amount.into()];
        [who, what].concat()
    };
    let lines = [line(1, 10_001), line(2, 10_000), line(3, 10_000)];
    assert_eq!(item_log(world), lines);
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
    assert_eq!(picked_up(PartySetup::ITEM_SHARED), [17, 15, 15]);
    assert_eq!(picked_up(PartySetup::EXP_SHARED), [0, 0, 0]);
}

/// What is for a quest is not shared [F OpenVSRO, e404152d5]. Kiro is refused
/// what is kept for Hero, and gets what is kept for him, though it is her turn.
#[test]
fn an_item_for_a_quest_is_only_for_whom_it_is_kept() {
    let (mut world, cast) = three(PartySetup::ITEM_SHARED);
    for (jid, held) in [(1, vec![]), (2, vec![Item::one(13, FOR_A_QUEST)])] {
        let found = Dropped::Item(Item::one(0, FOR_A_QUEST));
        let item = fall(&mut world, found, 980.0, 1419.0);
        let until = u64::MAX;
        world.ground_item_mut(item).unwrap().owner = Some(Owner { jid, until });
        picks_up(&mut world, cast, 1, item);
        assert_eq!(world.ground_item(item).is_some(), held.is_empty());
        assert_eq!(unnumbered(&bag(&world, cast[1].1)), held);
    }
    assert!(bag(&world, cast[0].1).is_empty());
}

/// [`picks_up`] of `found`, which falls 5 units east of Kiro, by him: its uid,
/// and what each client is told of who got it.
fn kiro_finds(
    world: &mut World,
    cast: [(SessionId, u32); 3],
    found: Item,
) -> (u32, [Vec<(u16, Vec<u8>)>; 3]) {
    let item = fall(world, Dropped::Item(found), 980.0, 1419.0);
    let told = picks_up(world, cast, 1, item).map(|mut told| {
        told.retain(|(opcode, _)| [0xB034, 0x3068].contains(opcode));
        told
    });
    (item, told)
}

/// Kiro picks up ten potions and then a blade. The potions go to Hero, who
/// leads, and the blade to Kiro, who is next. The client of who got it is told
/// the item, and the others who got what and how many: 0x3068 names the JID.
#[test]
fn the_items_one_of_a_party_picks_up_go_round() {
    let (mut world, cast) = three(PartySetup::ITEM_SHARED);
    let (_, told) = kiro_finds(&mut world, cast, Item::new(0, POTION, 10));
    let got = vec![(0xB034, vec![1, 6, 13, 0, 0, 0, 0, 4, 0, 0, 0, 10, 0])];
    let heard = vec![(0x3068, vec![1, 0, 0, 0, 4, 0, 0, 0, 10, 0])];
    assert_eq!(told, [got, heard.clone(), heard]);

    let (_, told) = kiro_finds(&mut world, cast, Item::one(0, RARE_BLADE));
    let mut got = vec![1, 6, 13, 0, 0, 0, 0, 0xD4, 0x0F, 0, 0, 0];
    got.extend([0; 8]);
    got.extend([79, 0, 0, 0, 0, 1, 0, 2, 0]);
    let got = vec![(0xB034, got)];
    let heard = vec![(0x3068, vec![2, 0, 0, 0, 0xD4, 0x0F, 0, 0, 1])];
    assert_eq!(told, [heard.clone(), got, heard]);
    let held = cast.map(|(_, uid)| bag(&world, uid));
    let held = held.map(|bag| bag.iter().map(|item| item.ref_id).collect::<Vec<_>>());
    assert_eq!(held, [vec![POTION], vec![RARE_BLADE], vec![]]);
}

/// Hero, whose turn it is, has no room for the blade. Her client is told so
/// (0x1807), and Kiro's that a member of his party has none (0x18DA). The blade
/// stays, and the next time it is Kiro's turn.
#[test]
fn an_item_stays_where_the_next_in_turn_has_no_room() {
    let (mut world, cast) = three(PartySetup::ITEM_SHARED);
    let hero = &mut world.player_mut(cast[0].1).unwrap().character;
    hero.inventory_size = 13;
    let (blade, told) = kiro_finds(&mut world, cast, Item::one(0, RARE_BLADE));
    let full = |code| vec![(0xB034, vec![2, code, 0x18])];
    assert_eq!(told, [full(0x07), full(0xDA), vec![]]);
    assert!(world.ground_item(blade).is_some());
    picks_up(&mut world, cast, 1, blade);
    assert_eq!(bag(&world, cast[1].1).len(), 1);
}

/// What Rin picks up goes to Hero, who leads, first and then on by the places in
/// the party. Kiro, who left it, has no turn any more, though he stands by. Low,
/// who came after that, has the last, and so has Hero once she teleported.
#[test]
fn the_turns_go_round_among_those_that_share() {
    let others = [("Kiro", 975.0), ("Rin", 980.0), ("Low", 985.0)];
    let others = others.map(|(name, x)| character(name, x, 1419.0));
    let cast = [vec![hero()], others.to_vec()].concat();
    let (mut world, cast) = shard(goods(), |_| {}, cast);
    found_party(&mut world, &cast[..3], PartySetup::ITEM_SHARED);
    let [(leads, hero), (kiro, _), (_, rin), (joins, low)] = cast[..] else {
        panic!("four came in");
    };
    let next = |world: &mut World| {
        let at = world.player(rin).unwrap().character.position;
        receiver(world, rin, at)
    };
    assert_eq!(next(&mut world), hero);

    send(&mut world, kiro, PartyLeave);
    send(&mut world, leads, PartyInviteRequest { unique_id: low });
    world.receive(joins, 0x3080, Bytes::from_static(&[1, 1]));
    assert_eq!([(); 4].map(|()| next(&mut world)), [rin, hero, low, rin]);

    let hero = teleport(&mut world, leads, 970.0, 1419.0);
    assert_eq!([(); 3].map(|()| next(&mut world)), [low, rin, hero]);
}
