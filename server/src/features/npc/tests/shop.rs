//! What costs more than gold at an NPC's store.

use packets::agent::prelude::{InventoryOperationRequest, StoreBuyRequest, TalkRequest};

use super::{npc, npc_row};
use crate::features::testing::{character, frames, opcodes, row, send, shard};
use crate::refdata::RefData;
use crate::store::Character;

/// The keeper of the warehouse in Jangan, who has the honour store.
const KEEPER: u32 = 2013;

/// The keeper sells one blade in five packages, by the flag of what each costs
/// besides 2,700,000 gold: 1000 honour points, as the honour blade does
/// (refpricepolicyofitem.txt:9 and 10), as many guild points, tokens or arena
/// coins, and a price of 0, of which a vSRO server's own table is full
/// (`docs/formats/shops.md`).
fn refdata() -> RefData {
    let mut refdata = RefData::default();
    let keeper = npc_row(KEEPER, "NPC_CH_WAREHOUSE_M", "xxx");
    refdata.add_characters(&keeper).unwrap();
    refdata
        .add_npcs("2013\t25000\t990.0\t0.0\t1419.0\r\n")
        .unwrap();
    let blade = [(1, "107"), (2, "BLADE"), (9, "3"), (10, "1"), (57, "1")];
    refdata.add_items(&row(161, &blade)).unwrap();
    let packages = |line: fn(usize, u32, u32) -> String| {
        let costs = [(32, 1000), (8, 1000), (64, 1000), (1024, 1000), (4, 0)];
        let costs = costs.into_iter().enumerate();
        let lines = costs.map(|(slot, (flag, price))| line(slot, flag, price));
        lines.collect::<Vec<_>>().join("\n")
    };
    refdata
        .add_shops([
            "1\t15\t1\tGROUP\tNPC_CH_WAREHOUSE_M",
            "1\t15\tGROUP\tSTORE",
            "1\t15\tSTORE\tPAGE",
            "1\t15\t1\tTAB\tPAGE\tSN_TAB",
            &packages(|slot, flag, _| format!("1\t15\tTAB\tBLADE_{flag}\t{slot}")),
            &packages(|_, flag, _| format!("1\t15\tBLADE_{flag}\tBLADE\t0\t0\t115")),
            &packages(|_, flag, price| {
                let gold = format!("1\t15\tBLADE_{flag}\t1\t0\t2700000");
                format!("{gold}\n1\t15\tBLADE_{flag}\t{flag}\t0\t{price}")
            }),
        ])
        .unwrap();
    refdata
}

/// Who has the gold alone is refused with the original's code for what is
/// missing [F OpenVSRO, e404152d5], and keeps gold and bag.
#[test]
fn who_has_gold_alone_is_told_what_else_a_good_costs() {
    let hero = Character {
        gold: 3_000_000,
        ..character("Hero", 969.0, 1419.0)
    };
    let (mut world, cast) = shard(refdata(), |_| {}, vec![hero]);
    let (session, uid) = cast[0];
    let keeper = npc(&world, KEEPER);
    let open = TalkRequest {
        unique_id: keeper,
        talk_flag: 0x01,
    };
    send(&mut world, session, open);
    frames(&mut world, session);
    let mut buy = |slot| {
        let request = StoreBuyRequest {
            tab: 0,
            slot,
            quantity: 1,
            npc_unique_id: keeper,
        };
        send(&mut world, session, InventoryOperationRequest::Buy(request));
        let hero = &world.player(uid).unwrap().character;
        let left = (hero.gold, hero.bag.len());
        (frames(&mut world, session), left)
    };
    for (slot, code) in [(0, 0x18D4_u16), (1, 0x18C4), (2, 0x184A), (3, 0x184D)] {
        let [low, high] = code.to_le_bytes();
        let refused = vec![(0xB034, vec![2, low, high])];
        assert_eq!(buy(slot), (refused, (3_000_000, 0)), "slot {slot}");
    }
    let (bought, left) = buy(4);
    assert_eq!(opcodes(&bought), [0x304E, 0xB034]);
    assert_eq!(left, (300_000, 1));
}
