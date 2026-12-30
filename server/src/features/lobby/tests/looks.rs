use packets::agent::prelude::{ItemUseRequest, ItemUseResponse};

use super::*;
use crate::features::testing::{arrive, model_row, opcodes, own_record, record, send, shard};
use crate::store::{Character, Item};
use crate::world::Phase;

/// `ITEM_MALL_CHAR_SKIN_CHANGE_SCROLL` in the itemdata.
const SCROLL: u32 = 3829;
/// Models of the sex of [`MODEL`], of the other one, of another country and of no player.
const OTHER: u32 = 1908;
const OTHER_SEX: u32 = 1920;
const EUROPEAN: u32 = 14717;
const MONSTER: u32 = 1933;

/// Hero, who has the scroll and is as `dress` makes it, and Kiro beside it.
fn two(dress: fn(&mut Character)) -> (World, [(SessionId, u32); 2]) {
    let mut refdata = refdata();
    let type_ids = [(9, "3"), (10, "3"), (11, "13"), (12, "9")];
    let id = SCROLL.to_string();
    let scroll = row(161, &[&[(1, &*id)], &type_ids[..]].concat());
    refdata.add_items(&scroll).unwrap();
    for (id, country, sex) in [
        (OTHER, "0", "0"),
        (OTHER_SEX, "0", "1"),
        (EUROPEAN, "1", "0"),
    ] {
        let id = id.to_string();
        let kind = [(1, &*id), (9, "1"), (10, "1"), (14, country), (58, sex)];
        let speeds = [(46, "16"), (47, "50")];
        let columns = [&kind[..], &speeds].concat();
        refdata.add_characters(&row(105, &columns)).unwrap();
    }
    let monster = model_row(MONSTER, [1, 2, 1], [16, 50]);
    refdata.add_characters(&monster).unwrap();
    let mut hero = Character {
        bag: vec![Item::one(13, SCROLL)],
        ..character("Hero", 969.0, 1419.0)
    };
    dress(&mut hero);
    let cast = vec![hero, character("Kiro", 979.0, 1419.0)];
    let (world, cast) = shard(refdata, |_| {}, cast);
    (world, [cast[0], cast[1]])
}

fn looks(model: u32, scale: u8) -> ItemUseRequest {
    ItemUseRequest::WithLooks {
        slot: 13,
        type_id: 0x4EEC,
        model,
        scale,
    }
}

/// The client hears of the item before it loads. A weapon is for both sexes.
#[test]
fn a_character_has_other_looks_where_it_stands() {
    let cases: [(fn(&mut Character), u32); 2] = [
        (|_| {}, OTHER),
        (|c| c.equipment = vec![Item::one(6, SPEAR)], OTHER_SEX),
    ];
    for (dress, model) in cases {
        let (mut world, [(hero, uid), (kiro, _)]) = two(dress);
        let stood = world.player(uid).unwrap().character.position;
        send(&mut world, hero, looks(model, 0x31));
        let seen = opcodes(&frames(&mut world, hero));
        assert_eq!(seen[..3], [0xB04C, 0x305C, 0xB034]);
        assert_eq!(seen.last(), Some(&0x34B5));

        let uid = arrive(&mut world, hero);
        assert_eq!(world.player(uid).unwrap().character.position, stood);
        let sent = frames(&mut world, hero);
        let stats = own_record(&world, &sent).stats.unwrap();
        assert_eq!((stats.ref_id, stats.scale), (model, 0x31));
        assert_eq!(record(&mut world, kiro, uid).ref_id, model);
    }
}

/// A look that it cannot have costs no item.
#[test]
fn not_every_look_can_be_had() {
    let cases: [(fn(&mut Character), u32, u8, u16); 6] = [
        (|_| {}, EUROPEAN, 0x22, 2),
        (|_| {}, MONSTER, 0x22, 2),
        (|_| {}, OTHER, 0x52, 2),
        (
            |c| c.equipment = vec![Item::one(5, BOOTS)],
            OTHER_SEX,
            0x22,
            0x1892,
        ),
        (
            |c| c.equipment = vec![Item::one(8, CHEST)],
            OTHER_SEX,
            0x22,
            0x1892,
        ),
        (
            |c| c.avatar = vec![Item::one(4, CHEST)],
            OTHER_SEX,
            0x22,
            0x1892,
        ),
    ];
    for (dress, model, scale, code) in cases {
        let (mut world, [(hero, uid), _]) = two(dress);
        send(&mut world, hero, looks(model, scale));
        let refused = ItemUseResponse::Error { code };
        assert_eq!(frames(&mut world, hero), [wire(refused)]);
        assert!(matches!(world.phase(hero), Some(Phase::Game { .. })));
        assert_eq!(world.player(uid).unwrap().character.bag.len(), 1);
    }
}
