//! The blessings of the fortress of Jangan. The Reds hold it, and Hero is their master. The Blues
//! of Zoe are in their union, the Greens of Nemo are not, and Ada has no guild.

use packets::agent::ingame::ObjectActionUpdate;
use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeResponse};

use super::applications::{answered, asks, refused};
use super::cave::{cast_in, donates, points, Who};
use super::*;
use crate::features::testing::fight::learn;
use crate::features::testing::steps;
use crate::tick::STEPS_PER_SECOND;

/// More damage by weapons, and more by magic. Their numbers are those of the user's `skilldata`,
/// but they run for 10 s and come again after 20 s, not after 30 minutes and an hour.
const STRONGER: u32 = 32088;
const WISER: u32 = 32089;
const SKILLS: &str = "32088 935 1 1 0 0 20000 1118 0 cbuf dura 10000 dru 11 0\n\
                      32089 936 1 1 0 0 20000 1374 0 cbuf dura 10000 dru 0 11";

/// Of the rows of the user's `refsiegeblessbuff.txt`, the two of these skills in Jangan, and one of
/// the bandits' fortress.
const BLESSINGS: &str = "1\t1\t1\t32088\t700000\t1800\r\n\
                         1\t2\t1\t32089\t700000\t1800\r\n\
                         1\t4\t6\t32090\t700000\t1800\r\n";

fn refdata() -> RefData {
    let mut refdata = super::refdata();
    learn(&mut refdata, SKILLS);
    refdata.add_fortress_blessings(BLESSINGS).unwrap();
    refdata
}

/// Everybody has the gold for three. The Reds have the points for one, and the Blues have none.
fn cast() -> (World, [Who; 5]) {
    let (mut world, cast) = cast_in(refdata());
    for (_, uid) in cast {
        world.player_mut(uid).unwrap().character.gold = 2_100_000;
    }
    (world, cast)
}

/// `who` asks for the blessing `blessing` of the fortress of Jangan; what its client is told of it.
fn buys(world: &mut World, who: Who, blessing: u32) -> Vec<(u16, Vec<u8>)> {
    let fortress_id = 1;
    let ask = SiegeAsk::BuyBlessing {
        fortress_id,
        blessing,
    };
    let mut told = asks(world, who.0, MANAGER, ask);
    told.retain(|(opcode, body)| match opcode {
        0xB05E => true,
        0xB070 => body[0] == 2,
        _ => false,
    });
    told
}

fn bought() -> [(u16, Vec<u8>); 1] {
    [answered(SiegeResponse::Done(SiegeDone::BlessingBought))]
}

/// What the client of who has one already is told.
fn held() -> [(u16, Vec<u8>); 1] {
    let error = 0x300C;
    let refused = ObjectActionUpdate::Failure { error };
    [wire(Packet::ObjectActionUpdate(refused))]
}

fn gold(world: &World, uid: u32) -> u64 {
    world.player(uid).unwrap().character.gold
}

/// Zoe pays with points of her own guild, not with those of the one that holds the fortress.
#[test]
fn the_guild_of_a_fortress_and_its_union_buy_its_blessings() {
    let (mut world, [hero, _, zoe, ..]) = cast();
    donates(&mut world, zoe);
    assert_eq!(buys(&mut world, hero, 1), bought());
    assert!(world.has_buff(hero.1, STRONGER));
    assert_eq!(buys(&mut world, zoe, 2), bought());
    assert!(world.has_buff(zoe.1, WISER));
    for uid in [hero.1, zoe.1] {
        assert_eq!(gold(&world, uid), 1_400_000);
        assert_eq!(points(&world, uid), 1_200);
    }
}

#[test]
fn nobody_has_two_blessings_nor_the_same_again_so_soon() {
    let (mut world, [hero, ..]) = cast();
    donates(&mut world, hero);
    let passes = |world: &mut World| steps(world, 11 * STEPS_PER_SECOND);
    assert_eq!(buys(&mut world, hero, 1), bought());
    for blessing in [1, 2] {
        assert_eq!(buys(&mut world, hero, blessing), held());
    }
    passes(&mut world);
    assert_eq!(buys(&mut world, hero, 1), refused(28, 0x284A));
    assert_eq!(gold(&world, hero.1), 1_400_000);
    assert_eq!(buys(&mut world, hero, 2), bought());
    passes(&mut world);
    assert_eq!(buys(&mut world, hero, 1), bought());
}

/// Each step clears away what the one before was refused for, in the original's order
/// [F OpenVSRO, e404152d5].
#[test]
fn a_blessing_is_not_sold_for_the_first_thing_that_is_wrong() {
    let (mut world, [_, _, zoe, nemo, ada]) = cast();
    let asks_at = |world: &mut World, fortress_id| {
        let blessing = 9;
        let ask = SiegeAsk::BuyBlessing {
            fortress_id,
            blessing,
        };
        asks(world, ada.0, MANAGER, ask)
    };
    assert_eq!(asks_at(&mut world, 3), refused(28, 3));
    assert_eq!(asks_at(&mut world, 6), refused(28, 0x2806));
    assert_eq!(buys(&mut world, ada, 9), refused(28, 0x280B));
    assert_eq!(buys(&mut world, nemo, 9), refused(28, 0x283D));
    assert_eq!(buys(&mut world, zoe, 9), refused(28, 0x2840));
    assert_eq!(buys(&mut world, zoe, 4), refused(28, 3));
    let zoes = |world: &mut World, gold| {
        world.player_mut(zoe.1).unwrap().character.gold = gold;
    };
    zoes(&mut world, 699_999);
    assert_eq!(buys(&mut world, zoe, 1), refused(28, 0x280F));
    zoes(&mut world, 700_000);
    assert_eq!(buys(&mut world, zoe, 1), refused(28, 0x280E));
    assert_eq!(gold(&world, zoe.1), 700_000);
    donates(&mut world, zoe);
    assert_eq!(buys(&mut world, zoe, 1), bought());
    assert_eq!(gold(&world, zoe.1), 0);
}

/// Hero is away for longer than it runs, after the first 3 of its 10 s.
#[test]
fn the_time_of_a_blessing_passes_only_in_the_game() {
    let (mut world, [hero, ..]) = cast();
    buys(&mut world, hero, 1);
    steps(&mut world, 3 * STEPS_PER_SECOND);
    world.disconnect(hero.0);
    steps(&mut world, 11 * STEPS_PER_SECOND);
    let (_, uid) = enter(&mut world, "Hero");
    steps(&mut world, 6 * STEPS_PER_SECOND);
    assert!(world.has_buff(uid, STRONGER));
    steps(&mut world, 2 * STEPS_PER_SECOND);
    assert!(!world.has_buff(uid, STRONGER));
}
