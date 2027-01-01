//! Who pays the tax of a fortress, and who has it.

use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::ingame::{TeleportRequest, TeleportResponse};
use packets::agent::prelude::{InventoryOperationRequest, StoreBuyRequest, StoreSellRequest};
use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeResponse};

use super::applications::{allies, answered, asks, crowd_in, joins, refused, rises};
use super::*;
use crate::features::siege::calendar::take_taxes;

/// The ferry of Jangan, which sells and buys herbs here. Its town is the fortress's.
const FERRY: u32 = 2011;
/// The teleport point on the other side of the water.
const ACROSS: u32 = 4;

/// A herb costs 250 gold and brings 100, and the way across the water costs 500.
fn refdata() -> RefData {
    let mut refdata = super::refdata();
    let ferry = npc_row(FERRY, "NPC_CH_FERRY");
    let mut ferry: Vec<&str> = ferry.split('\t').collect();
    ferry[55] = "FORTRESS_JANGAN";
    refdata.add_characters(&ferry.join("\t")).unwrap();
    let there = format!("{FERRY}\t25000\t990.0\t0.0\t1419.0\r\n");
    refdata.add_npcs(&there).unwrap();
    let herb = [(1, "5"), (2, "HERB"), (9, "3"), (10, "3"), (17, "1")];
    let herb = [&herb[..], &[(31, "100"), (57, "50")]].concat();
    refdata.add_items(&row(161, &herb)).unwrap();
    let shop = [
        "1\t15\t1\tGROUP\tNPC_CH_FERRY",
        "1\t15\tGROUP\tSTORE",
        "1\t15\tSTORE\tPAGE",
        "1\t15\t1\tTAB\tPAGE\tSN_TAB",
        "1\t15\tTAB\tHERBS\t0",
        "1\t15\tHERBS\tHERB\t0\t0\t0",
        "1\t15\tHERBS\t1\t0\t250",
    ];
    refdata.add_shops(shop).unwrap();
    let points = "1\t3\tGATE_NPC_CH_FERRY\t2011\tSN\t25000\t969\t0\t1369\t150\t0\t0\t1\n\
                  1\t4\tGATE_NPC_WC_FERRY\t2056\tSN\t25761\t636\t160\t1482\t200\t0\t0\t1\n";
    let way = format!("1\t3\t{ACROSS}\t500{}\n", "\t0".repeat(18));
    refdata.add_teleports([points, &way, ""]).unwrap();
    refdata
}

/// Hero, whose Reds hold the fortress, Kiro, whose Blues are in their union, and Zoe, who is in
/// no guild, while the taxes are open.
pub(super) fn town() -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast) = crowd_in(refdata());
    let [hero, kiro, zoe] = [cast[0], cast[1], cast[2]];
    for (who, guild) in [(hero, "Reds"), (kiro, "Blues")] {
        founds(&mut world, who.0, guild);
        rises(&mut world, who);
        world.player_mut(who.1).unwrap().character.gold = 10_000;
    }
    allies(&mut world, hero.0, kiro);
    give(&mut world, 1, hero.1);
    take_taxes(&mut world, true);
    drop_frames(&mut world, &cast);
    (world, [hero, kiro, zoe])
}

fn sets(fortress_id: u32, percent: i16) -> SiegeAsk {
    SiegeAsk::SetTax {
        fortress_id,
        percent,
    }
}

fn takes(fortress_id: u32, gold: i64) -> SiegeAsk {
    SiegeAsk::TakeTaxes { fortress_id, gold }
}

/// What the manager says of the fortress of Jangan.
fn holds(percent: i16, chest: i64) -> [(u16, Vec<u8>); 1] {
    [answered(SiegeResponse::Done(SiegeDone::TaxChest {
        fortress_id: 1,
        percent,
        chest,
    }))]
}

const LOOKS: SiegeAsk = SiegeAsk::TaxChest { fortress_id: 1 };

fn gold(world: &World, uid: u32) -> u64 {
    world.player(uid).unwrap().character.gold
}

/// What the character gives for two herbs, and what it gets for them.
fn trades(world: &mut World, (session, uid): (SessionId, u32)) -> [u64; 2] {
    let npc_unique_id = npc(world, FERRY);
    select(world, session, npc_unique_id);
    let before = gold(world, uid);
    let buys = StoreBuyRequest {
        tab: 0,
        slot: 0,
        quantity: 2,
        npc_unique_id,
    };
    send(world, session, InventoryOperationRequest::Buy(buys));
    let between = gold(world, uid);
    let sells = StoreSellRequest {
        slot: 13,
        quantity: 2,
        npc_unique_id,
    };
    send(world, session, InventoryOperationRequest::Sell(sells));
    [before - between, gold(world, uid) - between]
}

/// The guild that holds the fortress and its union pay no tax. Better prices are for everybody,
/// and nobody pays for them.
#[test]
fn a_town_pays_the_tax_of_its_fortress() {
    let (mut world, [hero, kiro, zoe]) = town();
    assert_eq!(trades(&mut world, zoe), [500, 200]);
    asks(&mut world, hero.0, MANAGER, sets(1, 10));
    assert_eq!(trades(&mut world, zoe), [550, 180]);
    for free in [hero, kiro] {
        assert_eq!(trades(&mut world, free), [500, 200]);
    }
    let seen = asks(&mut world, zoe.0, MANAGER, LOOKS);
    assert_eq!(seen, holds(10, 50 + 20));
    asks(&mut world, hero.0, MANAGER, sets(1, -10));
    for who in [hero, kiro, zoe] {
        assert_eq!(trades(&mut world, who), [450, 220]);
    }
    let seen = asks(&mut world, zoe.0, MANAGER, LOOKS);
    assert_eq!(seen, holds(-10, 70));
}

/// Zoe is above the level up to which every way is free.
#[test]
fn a_gate_takes_the_tax_on_its_fee() {
    let (mut world, [hero, _, (zoe, uid)]) = town();
    asks(&mut world, hero.0, MANAGER, sets(1, 10));
    let crosses = |world: &mut World, gold: u64| {
        let character = &mut world.player_mut(uid).unwrap().character;
        (character.max_level, character.gold) = (30, gold);
        let goes = TeleportRequest {
            npc_unique_id: npc(world, FERRY),
            kind: 2,
            destination_id: Some(ACROSS),
            extra: None,
        };
        world.take_frames(zoe);
        send(world, zoe, goes);
        frames(world, zoe).swap_remove(0)
    };
    let says = |code| wire(Packet::TeleportResponse(TeleportResponse::Status { code }));
    assert_eq!(crosses(&mut world, 549), says(0x1C07));
    assert_eq!(crosses(&mut world, 551), says(1));
    assert_eq!(gold(&world, uid), 1);
    let seen = asks(&mut world, hero.0, MANAGER, LOOKS);
    assert_eq!(seen, holds(10, 50));
}

#[test]
fn the_master_sets_the_tax_and_takes_what_came_in() {
    let (mut world, [hero, kiro, zoe]) = town();
    let done = |done| answered(SiegeResponse::Done(done));
    let rate = SiegeUpdate::TaxRate {
        fortress_id: 1,
        percent: 20,
    };
    let rate = wire(Packet::SiegeUpdate(rate));
    let is_set = done(SiegeDone::TaxSet { percent: 20 });
    let told_first = asks(&mut world, hero.0, MANAGER, sets(1, 20));
    assert_eq!(told_first, [is_set, rate.clone()]);
    assert_eq!(told(&mut world, kiro.0), [rate]);

    trades(&mut world, zoe);
    let before = gold(&world, hero.1);
    let much = asks(&mut world, hero.0, MANAGER, takes(1, 141));
    assert_eq!(much, refused(2, 2));
    let has = CharacterPointsUpdate::Gold {
        amount: before + 130,
        display: 0,
    };
    let has = wire(Packet::CharacterPointsUpdate(has));
    let taken = done(SiegeDone::TaxTaken { gold: 130 });
    let told_then = asks(&mut world, hero.0, MANAGER, takes(1, 130));
    assert_eq!(told_then, [has, taken]);
    let nothing = asks(&mut world, hero.0, MANAGER, takes(1, -5));
    assert_eq!(nothing, [done(SiegeDone::TaxTaken { gold: 0 })]);
    let seen = asks(&mut world, hero.0, MANAGER, LOOKS);
    assert_eq!(seen, holds(20, 10));
}

/// Each step clears away what the one before was refused for, in the original's order
/// [F OpenVSRO, e404152d5]. Kiro is no master here but in the guild of Hero.
#[test]
fn the_taxes_are_refused_for_the_first_thing_that_is_wrong() {
    let (mut world, cast) = crowd_in(refdata());
    let [hero, kiro, zoe] = [cast[0], cast[1], cast[2]];
    founds(&mut world, hero.0, "Reds");
    joins(&mut world, hero.0, kiro);
    founds(&mut world, zoe.0, "Greens");
    give(&mut world, 1, hero.1);
    let why = |world: &mut World, who: (SessionId, u32), ask| asks(world, who.0, MANAGER, ask);
    for percent in [-21, 21] {
        assert_eq!(why(&mut world, zoe, sets(3, percent)), refused(1, 0x2815));
    }
    let both = |fortress| [(1, sets(fortress, 5)), (2, takes(fortress, 5))];
    for (kind, ask) in both(3) {
        assert_eq!(why(&mut world, zoe, ask), refused(kind, 0x2808));
    }
    take_taxes(&mut world, true);
    for (kind, ask) in both(3) {
        assert_eq!(why(&mut world, zoe, ask), refused(kind, 3));
    }
    assert_eq!(why(&mut world, zoe, sets(1, 0)), refused(1, 0x2838));
    for (who, code) in [(zoe, 0x2806), (kiro, 0x2807)] {
        for (kind, ask) in both(1) {
            assert_eq!(why(&mut world, who, ask), refused(kind, code));
        }
    }
    let of_none = SiegeAsk::TaxChest { fortress_id: 3 };
    assert_eq!(why(&mut world, zoe, of_none), refused(0, 3));
}

#[test]
fn a_tax_outlasts_the_server() {
    let (mut world, [hero, _, zoe]) = town();
    asks(&mut world, hero.0, MANAGER, sets(1, 10));
    trades(&mut world, zoe);
    world.step();
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    assert_eq!(world.tax_percent(FERRY, None), 10);
    let (hero, _) = enter(&mut world, "Hero");
    assert_eq!(asks(&mut world, hero, MANAGER, LOOKS), holds(10, 70));
}
