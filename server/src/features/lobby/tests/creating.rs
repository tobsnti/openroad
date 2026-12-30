use std::path::Path;

use packets::agent::entity_spawn::{parse_single_spawn, SpawnKind};

use super::*;
use crate::features::lobby::creation::{self, outfit, ORIGINS};
use crate::features::testing::{enter, join, teleport};
use crate::ground::Ground;
use crate::store::{AccountId, Character, Item};
use crate::walk::distance;

/// A request that the original answered with `01 01`.
const PLAYER001: &[u8] = b"\x01\x09\x00Player001\x73\x07\x00\x00\x22\
    \x35\x0e\x00\x00\x36\x0e\x00\x00\x37\x0e\x00\x00\x30\x0e\x00\x00";

#[test]
fn a_new_character_is_listed_and_enters_the_game() {
    let (mut world, s) = lobby();
    assert_eq!(ask(&mut world, s, PLAYER001), [1, 1]);

    let listed = listed(&mut world, s);
    let new = &listed[1];
    assert_eq!((listed.len(), new.name.as_str()), (2, "Player001"));
    assert_eq!((new.level, new.str, new.int), (1, 20, 20));
    assert_eq!((new.hp, new.mp, new.is_deleting), (200, 200, false));
    let worn: Vec<(u32, u8)> = new.char_items.iter().map(|i| (i.id, i.plus)).collect();
    let chosen = [CHEST, LEGS, BOOTS, SWORD, SHIELD];
    assert_eq!(worn, chosen.map(|ref_id| (ref_id, 0)));

    join(&mut world, s, "Player001");
    world.receive(s, 0x3012, Bytes::new());
    let uid = world.uid(s).expect("it is in the game");
    let at = world.player(uid).unwrap().character.position;
    assert!([0x62A8, 0x61A8].contains(&at.region), "{at:?}");
}

/// The ground is known in one of the two regions with a place to start: there
/// everyone stands beside it, and in the other one right on it.
#[test]
fn a_new_character_starts_around_a_place() {
    let place = character("", 951.0, 170.0).position;
    let mut refdata = refdata();
    refdata.ground = Ground::flat(place.region, 5.0, Vec::new());
    let accounts = ["Hero", "Kiro", "Bela", "Mia", "Ivo"];
    let cast = accounts.map(|name| character(name, 969.0, 1419.0)).to_vec();
    let mut world = empty_shard(refdata, |_| {}, cast);
    let mut around = 0;
    for name in accounts {
        let s = choosing(&mut world, name);
        for n in 1..=3 {
            creation::create(&mut world, s, &wish(&format!("{name}{n}"))).unwrap();
        }
        for at in world.characters(s).skip(1).map(|new| new.position) {
            if at.region != place.region {
                assert!([(960.0, 420.0), (958.0, 1087.0)].contains(&(at.x, at.z)));
                continue;
            }
            let away = distance(at, place);
            assert!(away > 0.0 && away < 30.1 && at.y == 5.0, "{at:?}");
            around += 1;
        }
    }
    assert!(around > 0);
}

/// Bela from Europe, in no armour.
fn european(weapon: u32) -> CharacterCreate {
    CharacterCreate {
        ref_obj_id: EUROPEAN,
        chest: 0,
        pants: 0,
        boots: 0,
        weapon,
        ..wish("Bela")
    }
}

/// [F OpenVSRO, e404152d5]
#[test]
fn a_european_starts_in_europe_with_its_own_masteries() {
    let (mut world, s) = lobby();
    assert_eq!(create(&mut world, s, european(EUROPEAN_SWORD)), [1, 1]);
    let bela = world.characters(s).nth(1).unwrap();
    let at = bela.position;
    assert!([0x6B4F, 0x694D].contains(&at.region), "{at:?}");
    let masteries: Vec<_> = (513..=518).map(|id| (id, 0)).collect();
    assert_eq!(bela.masteries, masteries);
    assert_eq!(bela.return_point, 19554);
}

#[test]
fn the_weapon_decides_what_is_in_the_other_hand() {
    let chinese = |weapon| CharacterCreate {
        weapon,
        ..wish("Bela")
    };
    for (wish, off_hand) in [
        (chinese(SWORD), Some((SHIELD, 1))),
        (chinese(BOW), Some((ARROWS, 250))),
        (chinese(SPEAR), None),
        (european(EUROPEAN_SWORD), Some((EUROPEAN_SHIELD, 1))),
        (european(CROSSBOW), Some((BOLTS, 250))),
    ] {
        let (mut world, s) = lobby();
        assert_eq!(create(&mut world, s, wish), [1, 1]);
        let bela = world.characters(s).nth(1).unwrap();
        let held = bela.equipment.iter().find(|item| item.slot == 7);
        assert_eq!(held.map(|item: &Item| (item.ref_id, item.count)), off_hand);
    }
}

/// The codes, in the order of the original's checks. Nothing is left of a
/// character that was refused.
#[test]
fn a_character_that_cannot_be_is_refused() {
    let (mut world, s) = lobby();
    let ok = || wish("Bela");
    let named = |name| wish(name);
    for (code, wish) in [
        (
            0x403,
            CharacterCreate {
                ref_obj_id: 1,
                ..ok()
            },
        ),
        (
            0x403,
            CharacterCreate {
                scale: 0x25,
                ..ok()
            },
        ),
        (
            0x403,
            CharacterCreate {
                weapon: SOLD_SWORD,
                ..ok()
            },
        ),
        (
            0x403,
            CharacterCreate {
                weapon: EUROPEAN_SWORD,
                ..ok()
            },
        ),
        (
            0x403,
            CharacterCreate {
                chest: CHEST_FOR_MEN,
                ..ok()
            },
        ),
        (
            0x403,
            CharacterCreate {
                chest: LEGS,
                ..ok()
            },
        ),
        (
            0x403,
            CharacterCreate {
                pants: LIGHT_LEGS,
                ..ok()
            },
        ),
        (
            0x403,
            CharacterCreate {
                ref_obj_id: 1,
                weapon: 0,
                ..named("")
            },
        ),
        (
            0x404,
            CharacterCreate {
                weapon: 0,
                ..named("")
            },
        ),
        (0x40C, named("B")),
        (0x40C, named("BelaBelaBela1")),
        (0x40D, named("Be la")),
        (0x40D, named("Bél")),
        (0x410, named("Hero")),
        (0x410, named("kiRO")),
    ] {
        let text = format!("{wish:?}");
        let answer = create(&mut world, s, wish);
        assert_eq!(
            answer,
            [&[1, 2], &u16::to_le_bytes(code)[..]].concat(),
            "{text}"
        );
    }
    assert_eq!(listed(&mut world, s).len(), 1);
    let stored = world.take_store().characters(AccountId(1)).unwrap();
    assert_eq!(stored.len(), 1);
}

/// `04 01` and `04 02 1004` are what the original answered. Who comes second
/// does not get the name, though it was free when he asked.
#[test]
fn a_name_belongs_to_who_makes_the_character_first() {
    let (mut world, one) = lobby();
    let other = choosing(&mut world, "Kiro");
    frames(&mut world, other);
    for session in [one, other] {
        assert_eq!(ask(&mut world, session, &named(4, "Bela")), [4, 1]);
    }
    assert_eq!(create(&mut world, one, wish("Bela")), [1, 1]);
    assert_eq!(create(&mut world, other, wish("Bela")), [1, 2, 0x10, 0x04]);
    assert_eq!(
        ask(&mut world, other, &named(4, "bela")),
        [4, 2, 0x10, 0x04]
    );
}

/// A deleted character keeps its place, as it can come back.
#[test]
fn an_account_has_four_characters_at_most() {
    let (mut world, s) = lobby();
    for name in ["Two", "Three", "Four"] {
        assert_eq!(create(&mut world, s, wish(name)), [1, 1]);
    }
    assert_eq!(ask(&mut world, s, &named(3, "Two")), [3, 1]);
    assert_eq!(create(&mut world, s, wish("Five")), [1, 2, 0x05, 0x04]);
    let names: Vec<String> = listed(&mut world, s).into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["Hero", "Two", "Three", "Four"]);
}

/// The character is there as it was made, and its name is taken.
#[test]
fn a_later_server_has_the_character() {
    let (mut world, s) = lobby();
    create(&mut world, s, wish("Bela"));
    let bela = world.characters(s).nth(1).unwrap().clone();
    let masteries = [257, 258, 259, 273, 274, 275, 276].map(|id| (id, 0));
    assert_eq!(bela.masteries, masteries);
    assert_eq!(bela.return_point, 2094);

    let mut later = later(&mut world);
    let s = choosing(&mut later, "Hero");
    frames(&mut later, s);
    assert_eq!(later.characters(s).nth(1), Some(&bela));
    assert_eq!(ask(&mut later, s, &named(4, "Bela")), [4, 2, 0x10, 0x04]);
}

/// The height and the volume are the player's choice. The list tells them, and the
/// game tells them to the character's client and to everyone in sight.
#[test]
fn a_character_keeps_the_shape_it_was_made_with() {
    let (mut world, s) = lobby();
    let bela = CharacterCreate {
        scale: 0x31,
        ..wish("Bela")
    };
    assert_eq!(create(&mut world, s, bela), [1, 1]);

    let mut world = later(&mut world);
    let s = choosing(&mut world, "Hero");
    assert_eq!(testing::listed(&frames(&mut world, s))[1].scale, 0x31);

    join(&mut world, s, "Bela");
    let sent = frames(&mut world, s);
    let (_, own) = sent.iter().find(|frame| frame.0 == 0x3013).unwrap();
    let behind_time_and_model = own[8];
    assert_eq!(behind_time_and_model, 0x31);

    world.receive(s, 0x3012, Bytes::new());
    teleport(&mut world, s, 1000.0, 1419.0);
    let (kiro, _) = enter(&mut world, "Kiro");
    let sent = frames(&mut world, kiro);
    let (_, record) = sent.iter().find(|frame| frame.0 == 0x3015).unwrap();
    let tables = world.refdata().spawn_tables();
    let (seen, _) = parse_single_spawn(record, &tables).unwrap();
    let SpawnKind::Player { bytes, .. } = seen.kind else {
        panic!("Bela is a player");
    };
    assert_eq!(bytes.scale, 0x31);
}

/// Each set that the client offers can be chosen, in the user's own data.
#[test]
#[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
fn the_client_offers_nothing_that_is_refused() {
    let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
    let data = RefData::load(Path::new(&dir)).unwrap();
    let item = |code: &str| data.item_named(code).unwrap_or_else(|| panic!("{code}"));
    let at = character("", 969.0, 1419.0).position;
    for model in 1907..=1932 {
        let name = data.code_name(model).expect("a Chinese model");
        let sex = if name.contains("_WOMAN_") { "W" } else { "M" };
        let new = Character::new("Bela", model, 0x22, at);
        assert_eq!(data.country(model), Some(0), "{name}");
        for armour in ["HEAVY", "LIGHT", "CLOTHES"] {
            let part = |part| item(&format!("ITEM_CH_{sex}_{armour}_01_{part}_A_DEF"));
            for weapon in ["SWORD", "BLADE", "SPEAR", "TBLADE", "BOW"] {
                let weapon = item(&format!("ITEM_CH_{weapon}_01_A_DEF"));
                let chosen = [part("BA"), part("LA"), part("FA"), weapon];
                let worn = outfit(&new, &data, chosen).map(|worn| worn.len());
                assert_eq!(worn, Some(4), "{name} {armour} {weapon}");
            }
        }
    }
    let shields = ORIGINS.map(|origin| origin.shield);
    for code in [
        shields[0],
        shields[1],
        creation::ARROWS.0,
        creation::BOLTS.0,
    ] {
        item(code);
    }
}
