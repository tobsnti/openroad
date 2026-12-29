//! What a bow shoots: how much a shot takes, the next stack, and an empty hand.

use packets::agent::ingame::ObjectActionUpdate;
use packets::agent::inventory::InventoryOperationResult;
use packets::Packet;

use super::{against, hero};
use crate::features::testing::fight::{arena, attack, over, MANGNYANG};
use crate::features::testing::{row, send, unnumbered};
use crate::store::Item;
use crate::world::{SessionId, World};

/// ITEM_CH_BOW_01_A, ITEM_ETC_AMMO_ARROW_01 and ITEM_ETC_AMMO_BOLT_01.
const BOW: u32 = 215;
const ARROWS: u32 = 62;
const BOLTS: u32 = 10383;

/// More steps than ten shots take.
const LONG: u64 = 450;

/// An archer with `loaded` in the other hand and `bag`, beside a monster that outlives him:
/// his session, his uid and the monster's. Each basic attack with the bow
/// (SKILL_CH_BOW_BASE_01) hits `hits` times.
fn archer(hits: &str, loaded: Item, bag: Vec<Item>) -> (World, SessionId, u32, u32) {
    let mut refdata = arena(MANGNYANG);
    let item = |id: u32, kind: [&str; 3]| {
        let id = id.to_string();
        let kind = [
            (1, id.as_str()),
            (9, "3"),
            (10, kind[0]),
            (11, kind[1]),
            (12, kind[2]),
        ];
        let values = [(94, "180"), (95, "15"), (96, "16"), (97, "16"), (98, "18")];
        row(160, &[&kind[..], &values[..]].concat())
    };
    for (id, kind) in [
        (BOW, ["1", "6", "6"]),
        (ARROWS, ["3", "4", "1"]),
        (BOLTS, ["3", "4", "2"]),
    ] {
        refdata.add_items(&item(id, kind)).unwrap();
    }
    let base = [(1, "70"), (3, "SKILL_CH_BOW_BASE_01"), (7, "1"), (8, "2")];
    let times = [
        (13, "1000"),
        (14, "1000"),
        (50, "6"),
        (51, "255"),
        (57, "255"),
    ];
    let params = "6386804 6 150 13 18 150 1668182893 4 1 1 28003 2".split(' ');
    let params: Vec<_> = (69..).zip(params.chain([hits])).collect();
    let base = row(119, &[&base[..], &times[..], &params[..]].concat());
    refdata.add_skills(&base).unwrap();
    let (mut world, session, uid, mob) = against(refdata, hero());
    world.monster_mut(mob).unwrap().hp = 99_999;
    let archer = &mut world.player_mut(uid).unwrap().character;
    archer.equipment = vec![Item::one(6, BOW), loaded];
    archer.bag = bag;
    (world, session, uid, mob)
}

/// What the client is told in [`LONG`] of the arrows left, of the moves of the other hand and
/// of refusals, as text.
fn told(world: &mut World, session: SessionId) -> Vec<String> {
    let seen = over(world, session, LONG).into_iter();
    let told = seen.filter_map(|(_, packet)| match packet {
        Packet::AmmoLeft(left) => Some(format!("{} left", left.count)),
        Packet::InventoryOperationResponse(done) => match done.operation? {
            InventoryOperationResult::Move {
                source,
                target,
                amount,
                ..
            } => Some(format!("{amount} from {source} to {target}")),
            InventoryOperationResult::Removed { slot, kind } => {
                Some(format!("{slot} is empty for {kind}"))
            }
            _ => None,
        },
        Packet::ObjectActionUpdate(ObjectActionUpdate::Failure { error }) => {
            Some(format!("refused for {error:#x}"))
        }
        _ => None,
    });
    told.collect()
}

/// A shot that hits twice takes two arrows, and the last one alone if there is no second. The
/// first stack of arrows in the bag comes after it, not the bolts before them. With the last
/// arrow of all the attack ends, and no other begins [F OpenVSRO, e404152d5].
#[test]
fn a_bow_shoots_its_arrows() {
    let bag = vec![
        Item::new(15, ARROWS, 1),
        Item::new(13, BOLTS, 9),
        Item::new(14, ARROWS, 4),
    ];
    let (mut world, session, uid, mob) = archer("2", Item::new(7, ARROWS, 3), bag);
    send(&mut world, session, attack(mob));
    let expected = [
        "1 left",
        "0 left",
        "4 from 14 to 7",
        "2 left",
        "0 left",
        "1 from 15 to 7",
        "0 left",
        "7 is empty for 2",
        "refused for 0x300e",
    ];
    assert_eq!(told(&mut world, session), expected);
    let archer = &world.player(uid).unwrap().character;
    assert_eq!(unnumbered(&archer.equipment), [Item::one(6, BOW)]);
    assert_eq!(unnumbered(&archer.bag), [Item::new(13, BOLTS, 9)]);
    send(&mut world, session, attack(mob));
    assert_eq!(told(&mut world, session), ["refused for 0x300e"]);
}

#[test]
fn a_bow_does_not_shoot_bolts() {
    let bolts = Item::new(7, BOLTS, 9);
    let (mut world, session, uid, mob) = archer("1", bolts, Vec::new());
    send(&mut world, session, attack(mob));
    assert_eq!(told(&mut world, session), ["refused for 0x300e"]);
    let archer = &world.player(uid).unwrap().character;
    assert_eq!(unnumbered(&archer.equipment)[1], bolts);
}
