//! Buying for honor points.

use packets::agent::inventory::{InventoryOperationRequest, StoreBuyRequest};

use super::*;
use crate::features::testing::row;

/// The keeper sells a blade for 2700 gold and 10 honor points.
pub(super) fn add_store(refdata: &mut RefData) {
    let blade = [(1, "107"), (2, "BLADE"), (9, "3"), (10, "1"), (57, "1")];
    refdata.add_items(&row(161, &blade)).unwrap();
    let tables = [
        "1\t15\t1\tGROUP\tNPC_CH_WAREHOUSE_M",
        "1\t15\tGROUP\tSTORE",
        "1\t15\tSTORE\tPAGE",
        "1\t15\t1\tTAB\tPAGE\tSN_TAB",
        "1\t15\tTAB\tOF_BLADE\t0",
        "1\t15\tOF_BLADE\tBLADE\t0\t0\t0",
        "1\t15\tOF_BLADE\t1\t0\t2700\n1\t15\tOF_BLADE\t32\t0\t10",
    ];
    refdata.add_shops(tables).unwrap();
}

/// 0x7034 from `session`: buy `quantity` blades. What it is told of it.
fn buy(world: &mut World, session: SessionId, quantity: u16) -> Vec<(u16, Vec<u8>)> {
    let request = StoreBuyRequest {
        tab: 0,
        slot: 0,
        quantity,
        npc_unique_id: keeper(world),
    };
    send(world, session, InventoryOperationRequest::Buy(request));
    told(world, session)
}

/// Hero has 500000 gold and 25 honor points, and buys two blades. The whole academy sees what
/// points it has left. They are too few for a third blade, which takes nothing from it. The next
/// server knows the points.
#[test]
fn honor_points_pay_for_blades() {
    let (mut world, cast) = three();
    let [(hero, uid), others @ ..] = cast;
    academy_mut(&mut world, 1).members[0].honor_points = 25;
    let keeper = keeper(&world);
    select(&mut world, hero, keeper);
    drop_frames(&mut world, &cast);
    let blades = [&[1, 8, 0, 0, 2, 13, 14, 2, 0], &[0; 8][..]].concat();
    let to_hero = [gold(494_600), honor(1, 5), (0xB034, blades)];
    assert_eq!(buy(&mut world, hero, 2), to_hero);
    for (session, _) in others {
        assert_eq!(told(&mut world, session), [honor(1, 5)]);
    }

    assert_eq!(buy(&mut world, hero, 1), [(0xB034, refusal(0x18D4))]);
    let hero = &world.player(uid).unwrap().character;
    assert_eq!((hero.gold, hero.bag.len()), (494_600, 2));
    let world = restart(world);
    assert_eq!(academy(&world, 1).members[0].honor_points, 5);
}
