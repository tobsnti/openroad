//! Repairing at a smith.

use packets::agent::prelude::ItemRepairRequest;

use super::{npc, npc_row};
use crate::blue::tests::{blue, with_rows};
use crate::features::testing::{character, frames, opcodes, send, shard};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// A blade of 42 durability that costs 198 gold to repair, and 297 on top once
/// it is broken; and a herb.
const BLADE: u32 = 107;
const HERB: u32 = 5;

/// Hero with `gold`, a smith and a potion seller next to him. The blade in his
/// hand lost 10 points, the one in slot 13 is broken, and in 14 is a herb.
fn at_the_smith(gold: u64) -> (World, SessionId, u32) {
    let mut refdata = with_rows(RefData::default());
    for (id, name) in [(2003, "NPC_CH_SMITH"), (2005, "NPC_CH_POTION")] {
        refdata.add_characters(&npc_row(id, name, "xxx")).unwrap();
        let place = format!("{id}\t25000\t990.0\t0.0\t1419.0\r\n");
        refdata.add_npcs(&place).unwrap();
    }
    for (id, group, repaired, durability) in [(BLADE, 1, 1, 42), (HERB, 3, 0, 0)] {
        let mut row = vec![0; 161];
        (row[1], row[9], row[10], row[11], row[12]) = (id, 3, group, 6, 3);
        (row[22], row[23], row[27], row[28]) = (repaired, repaired, 198, 297);
        row[63] = durability;
        let row: Vec<String> = row.iter().map(u32::to_string).collect();
        refdata.add_items(&row.join("\t")).unwrap();
    }
    let worn = |slot, wear| Item {
        wear,
        ..Item::one(slot, BLADE)
    };
    let hero = Character {
        gold,
        equipment: vec![worn(6, 10)],
        bag: vec![worn(13, 42), Item::one(14, HERB)],
        ..character("Hero", 969.0, 1419.0)
    };
    let (world, cast) = shard(refdata, |_| {}, vec![hero]);
    (world, cast[0].0, cast[0].1)
}

fn one(slot: u8, npc_unique_id: u32) -> ItemRepairRequest {
    ItemRepairRequest::One {
        slot,
        npc_unique_id,
    }
}

/// What an item that is repaired is told with: its durability, then the gold
/// that is left.
fn repaired(slot: u8, durability: u8, gold: u64) -> [(u16, Vec<u8>); 2] {
    [
        (0x3052, vec![slot, durability, 0, 0, 0]),
        (0x304E, [&[1], &gold.to_le_bytes()[..], &[0]].concat()),
    ]
}

/// The blade in his hand costs 47 gold, and of everything only the broken one is
/// left, for 193 and 297. He need not have the smith selected. A broken one that
/// he wears counts again, so his values come first (0x303D).
#[test]
fn a_smith_repairs_one_item_or_all() {
    let (mut world, s, _) = at_the_smith(1000);
    let smith = npc(&world, 2003);
    let mut ask = |request| {
        send(&mut world, s, request);
        frames(&mut world, s)
    };
    let done = [(0xB03E, vec![1])];
    let one_blade = [&repaired(6, 42, 953)[..], &done].concat();
    assert_eq!(ask(one(6, smith)), one_blade);
    let all = ItemRepairRequest::All {
        npc_unique_id: smith,
    };
    let everything = [&repaired(13, 42, 463)[..], &done].concat();
    assert_eq!(ask(all.clone()), everything);
    assert_eq!(ask(all), done, "nothing is worn down any more");

    let (mut world, s, uid) = at_the_smith(1000);
    let smith = npc(&world, 2003);
    let hero = &mut world.player_mut(uid).unwrap().character;
    hero.equipment[0].wear = 42;
    send(&mut world, s, one(6, smith));
    let told = opcodes(&frames(&mut world, s));
    assert_eq!(told, [0x303D, 0x3052, 0x304E, 0xB03E]);
}

/// A blade that lost 40 percent of its 42 points for good has 26 when it is whole,
/// and those cost as much as the 42 did, so 10 of them 76 gold.
#[test]
fn a_smith_cannot_bring_back_what_is_lost_for_good() {
    let (mut world, s, uid) = at_the_smith(1000);
    let smith = npc(&world, 2003);
    let hero = &mut world.player_mut(uid).unwrap().character;
    hero.equipment[0].max_durability_cut = 40;
    send(&mut world, s, one(6, smith));
    let told = [&repaired(6, 26, 924)[..], &[(0xB03E, vec![1])]].concat();
    assert_eq!(frames(&mut world, s), told);
}

/// The code is that of an item whose kind nobody can repair.
#[test]
fn a_blade_with_a_blue_value_against_it_is_not_repaired() {
    let (mut world, s, uid) = at_the_smith(1000);
    let smith = npc(&world, 2003);
    let hero = &mut world.player_mut(uid).unwrap().character;
    hero.equipment[0] = Item {
        wear: 10,
        ..blue(6, BLADE, &[(65, 0)])
    };
    send(&mut world, s, one(6, smith));
    assert_eq!(frames(&mut world, s), [(0xB03E, vec![2, 0x11, 0x1C])]);
}

/// The refusals with the original's codes.
#[test]
fn what_is_not_repaired_is_refused_with_its_code() {
    let (mut world, s, uid) = at_the_smith(1000);
    let (smith, seller) = (npc(&world, 2003), npc(&world, 2005));
    let mut refusal = |request| {
        send(&mut world, s, request);
        let answers = frames(&mut world, s);
        let [(0xB03E, answer)] = &answers[..] else {
            panic!("{answers:?}");
        };
        assert_eq!(answer[0], 2);
        u16::from_le_bytes([answer[1], answer[2]])
    };
    assert_eq!(refusal(one(6, 9999)), 0);
    assert_eq!(refusal(one(6, seller)), 5);
    assert_eq!(refusal(one(15, smith)), 3);
    assert_eq!(refusal(one(14, smith)), 0x1C11);
    let hero = &mut world.player_mut(uid).unwrap().character;
    hero.gold = 0;
    send(
        &mut world,
        s,
        ItemRepairRequest::All {
            npc_unique_id: smith,
        },
    );
    assert_eq!(frames(&mut world, s), [(0xB03E, vec![2, 7, 0x1C])]);
}
