//! Robbers: when they come and for whom, and when they leave.

use packets::agent::entity_spawn::SpawnKind;
use packets::agent::ingame::{BODY_STATE_GM_INVINCIBLE, BODY_STATE_NONE};

use super::super::fight::nearer;
use super::hero;
use crate::features::testing::fight::{
    add_robbers, armed, attack, lair, HUNTER, THIEF, THIEF_OF_EUROPE,
};
use crate::features::testing::scene::TRADE_GOOD;
use crate::features::testing::transport::{
    add_special_good, add_trade_good, add_transport, transport_is_out, SPECIAL_GOOD, SUITS,
};
use crate::features::testing::{character, record, send, shard, steps, REGION};
use crate::outfit::SUIT_SLOT;
use crate::store::Item;
use crate::tick::STEPS_PER_SECOND;
use crate::walk::distance;
use crate::world::{SessionId, World};

/// Rows of `refregion.txt` behind the id: a field of China, a town there, a field of
/// Europe.
const FIELD: &str = "\t0\t0\tCHINA\tx\t1\t1\t-1\n";
const TOWN: &str = "\t0\t0\tCHINA\tx\t0\t1\t-1\n";
const ABROAD: &str = "\t0\t0\tEu\tx\t1\t1\t-1\n";

/// Hero with a sword in the suit `suit`, his transport beside him with `pieces` of goods,
/// and Ada in no suit, where the row `land` is. Nobody strikes any of them if they are
/// `spared`.
fn caravan(
    suit: u32,
    pieces: u16,
    land: &str,
    spared: bool,
) -> (World, [(SessionId, u32); 2], u32) {
    caravan_of(TRADE_GOOD, suit, pieces, land, spared)
}

/// [`caravan`] with `good` for the goods.
fn caravan_of(
    good: u32,
    suit: u32,
    pieces: u16,
    land: &str,
    spared: bool,
) -> (World, [(SessionId, u32); 2], u32) {
    let mut refdata = lair("", "0");
    add_robbers(&mut refdata);
    add_transport(&mut refdata, "99");
    add_trade_good(&mut refdata);
    add_special_good(&mut refdata);
    refdata.add_regions(&format!("{REGION}{land}")).unwrap();
    let mut trader = armed(hero());
    trader.equipment.push(Item::one(SUIT_SLOT, suit));
    let body: fn(&World, u32) -> u8 = if spared {
        |_, _| BODY_STATE_GM_INVINCIBLE
    } else {
        |_, _| BODY_STATE_NONE
    };
    let cast = vec![trader, character("Ada", 972.0, 1419.0)];
    let (mut world, who) = shard(refdata, |r| r.dimension("body", body), cast);
    let goods = (pieces > 0).then(|| Item::new(0, good, pieces));
    let transport = transport_is_out(&mut world, who[0], goods.into_iter().collect());
    (world, [who[0], who[1]], transport)
}

/// After how many seconds the first robbers come, and who; nobody within two minutes.
fn first_robbers(world: &mut World) -> (u64, Vec<u32>) {
    let mut seconds = 0;
    while world.monsters().next().is_none() && seconds <= 120 {
        steps(world, STEPS_PER_SECOND);
        seconds += 1;
    }
    (seconds, world.monsters().map(|(uid, _)| uid).collect())
}

/// Thieves come for a trader and hunters for a thief, those of its land, one to two minutes
/// after there are goods on its transport, and look as the byte in their record says. None
/// come in a town.
#[test]
fn robbers_come_for_goods() {
    let [trader, thief, _] = SUITS;
    let cases = [
        (trader, 30, FIELD, Some(THIEF)),
        (thief, 30, FIELD, Some(HUNTER)),
        (trader, 30, ABROAD, Some(THIEF_OF_EUROPE)),
        (trader, 30, TOWN, None),
        (trader, 0, FIELD, None),
    ];
    for (suit, pieces, land, model) in cases {
        let (mut world, [(session, _), _], transport) = caravan(suit, pieces, land, true);
        let (seconds, robbers) = first_robbers(&mut world);
        assert_eq!(robbers.is_empty(), model.is_none());
        let at = world.companion(transport).unwrap().position;
        for uid in &robbers {
            let robber = world.monster(*uid).unwrap();
            assert_eq!(Some(robber.ref_id), model);
            assert!(seconds >= 60 && distance(robber.position, at) < 175.0);
        }
        if let Some(uid) = robbers.last() {
            let looks = SpawnKind::Monster {
                extra: Some(*uid as u8),
            };
            assert_eq!(record(&mut world, session, *uid).kind, looks);
        }
    }
}

/// 200 pieces count 696 here, for which two come more than for 30. By chance it is one
/// more, or twice as many.
#[test]
fn more_goods_bring_more_robbers() {
    for (pieces, numbers) in [(30, [1, 2, 2, 4]), (200, [3, 4, 6, 8])] {
        let (mut world, _, _) = caravan(SUITS[0], pieces, FIELD, true);
        let (_, robbers) = first_robbers(&mut world);
        assert!(numbers.contains(&robbers.len()));
    }
}

/// Special goods bring more robbers than as many others. The dice are the same in both worlds,
/// so it is the 55 % more that makes the difference [F OpenVSRO, e404152d5].
#[test]
fn special_goods_bring_more_robbers() {
    let robbers = |good| {
        let (mut world, _, _) = caravan_of(good, SUITS[0], 200, FIELD, true);
        first_robbers(&mut world).1.len()
    };
    assert!(robbers(SPECIAL_GOOD) > robbers(TRADE_GOOD));
}

/// One that strikes nobody is gone after 20 s, even while Hero fights it. Else it stays,
/// goes for him and his transport, and leaves Ada alone, who stands between them.
#[test]
fn a_robber_leaves_unless_it_strikes() {
    const PLENTY: u32 = 1_000_000;

    for spared in [true, false] {
        let (mut world, [(session, uid), (_, ada)], transport) =
            caravan(SUITS[0], 30, FIELD, spared);
        world.companion_mut(transport).unwrap().hp = PLENTY;
        let (_, robbers) = first_robbers(&mut world);
        let robber = robbers[0];
        world.monster_mut(robber).unwrap().hp = PLENTY;
        send(&mut world, session, attack(robber));
        steps(&mut world, 19 * STEPS_PER_SECOND);
        assert!(world.monster(robber).unwrap().hp < PLENTY);
        steps(&mut world, 3 * STEPS_PER_SECOND);
        assert_eq!(world.monster(robber).is_none(), spared);
        let hp = |uid: u32| world.player(uid).unwrap().character.hp;
        let has_all = world.companion(transport).unwrap().hp == PLENTY && hp(uid) == 239;
        assert_eq!((has_all, hp(ada)), (spared, 239));
    }
}

/// Hero's transport stands 100 units east of him: a robber changes from the one to the
/// other where that is 15 nearer.
#[test]
fn a_robber_goes_for_the_nearer_of_an_owner_and_its_transport() {
    let (mut world, [(_, hero), _], transport) = caravan(SUITS[0], 30, FIELD, false);
    world.companion_mut(transport).unwrap().position.x = 1069.0;
    let mut at = world.player(hero).unwrap().character.position;
    let cases = [
        (1060.0, hero, transport),
        (1060.0, transport, transport),
        (980.0, transport, hero),
        (1026.0, hero, hero),
        (1027.0, hero, transport),
        (1012.0, transport, transport),
    ];
    for (x, foe, goes_for) in cases {
        at.x = x;
        assert_eq!(nearer(&world, 0, at, foe), goes_for);
    }
}
