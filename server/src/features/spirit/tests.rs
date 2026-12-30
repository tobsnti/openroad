//! The time of a devil's spirit. No capture has one: what is expected here is the original's
//! [F OpenVSRO, e404152d5].

use super::*;
use crate::blue::tests::with_more_rows;
use crate::features::testing::fight::{cast, learn, over};
use crate::features::testing::scene::{item, itemdata, Scene, BLADE};
use crate::features::testing::{character, frames, row, send, shard};
use crate::held::held_item;
use crate::refdata::RefData;
use crate::store::Character;

/// The spirit of the item mall that women wear (ITEM_MALL_AVATAR_W_NASRUN), and what makes the
/// time of one longer (ITEM_MALL_NASRUN_EXTENSION), each for 28 days.
const SPIRIT: u32 = 24406;
const EXTENSION: u32 = 24415;
const DAYS_28: u64 = 28 * 24 * 60 * 60;

/// The avatar slot of a spirit.
const WORN: u8 = 4;

/// Of what it gives with +3: 18 percent more HP, and a skill that is cast at once and runs for
/// five minutes, SKILL_MALL_NASRUN_MOBDEFENCEIGNORE_01.
const GIFTS: [&str; 3] = [
    "1\t15\t24406\t3\n",
    "15\t354\t18\t0\txxx\t\n",
    "15\t31151\n",
];
const MORE_HP: &str = "354 MATTR_NASRUN_HPNA 1 1 hpna 6 1 100 avatar_special_armlet";
const SKILL: u32 = 31151;
const ITS_ROW: &str = "31151 883 1 1 0 0 1200000 0 0 dura 300000 msid 1 reqi 14 1";

fn refdata() -> RefData {
    let of = |ref_id: u32, kind: [&str; 3]| {
        let id = ref_id.to_string();
        let [b, c, d] = kind;
        let type_ids = [(9, "3"), (10, b), (11, c), (12, d)];
        let rest = [(1, &*id), (14, "3"), (118, "2419200")];
        row(161, &[&type_ids[..], &rest[..]].concat())
    };
    let spirit = of(SPIRIT, ["1", "14", "1"]);
    let extension = of(EXTENSION, ["3", "13", "16"]);
    let mut refdata = itemdata();
    refdata.add_items(&[spirit, extension].join("\n")).unwrap();
    refdata.add_opt_levels(GIFTS).unwrap();
    learn(&mut refdata, ITS_ROW);
    with_more_rows(refdata, MORE_HP)
}

/// A spirit with +3, awake until then.
fn one(slot: u8, awake_until: u64) -> Item {
    Item {
        plus: 3,
        awake_until,
        ..Item::one(slot, SPIRIT)
    }
}

/// Hero has these in her bag and wears those.
fn scene(bag: Vec<Item>, avatar: Vec<Item>) -> Scene {
    let hero = Character {
        bag,
        avatar,
        ..character("Hero", 969.0, 1419.0)
    };
    let (world, who) = shard(refdata(), |_| {}, vec![hero]);
    Scene { world, who }
}

/// Whether `seconds` are `expected`, but for those that the test took.
fn about(seconds: u32, expected: u64) -> bool {
    (expected - 60..=expected).contains(&u64::from(seconds))
}

/// One that sleeps is not worn. A click awakens it, and a second one does nothing. Its record
/// then has what is left.
#[test]
fn one_is_awakened_before_it_is_worn() {
    let mut scene = scene(vec![one(13, 0)], vec![]);
    scene.play(
        "
        A> 7034 24 0D 04
        A< B034 02 F918
        A> 704C 0D 2C0F
        A< B04C 01 0D 0100 2C0F
        A< 305C {A} 565F0000
        A> 704C 0D 2C0F
        A< B04C 02 0200
        ",
    );
    let record = held_item(&scene.character(0).bag[0], &scene.world).unwrap();
    let ItemTypeData::Equipment(equipment) = &record.data else {
        panic!("{record:?}")
    };
    let left = equipment.durability.checked_sub(WAS_AWAKENED);
    assert!(left.is_some_and(|left| about(left, DAYS_28)), "{left:?}");

    let hero = scene.who[0].0;
    let put_on = vec![0x24, 13, WORN];
    scene.world.receive(hero, 0x7034, put_on.into());
    let answer = frames(&mut scene.world, hero).pop();
    assert_eq!(answer, Some((0xB034, vec![1, 0x24, 13, WORN, 0, 0, 0])));
}

#[test]
fn it_gives_values_and_skills_while_it_is_awake() {
    for (awake_until, max_hp, lends) in [(unix_now() + 3600, 282, true), (1, 239, false)] {
        let mut scene = scene(vec![], vec![one(WORN, awake_until)]);
        let (hero, uid) = scene.who[0];
        let boosts = scene.world.boosts(uid);
        let (hp, mp) = values::maxima(scene.character(0), &boosts);
        assert_eq!((hp, mp), (max_hp, 239));

        send(&mut scene.world, hero, cast(SKILL));
        let seen = over(&mut scene.world, hero, STEPS_PER_SECOND);
        let mut buffs = seen.iter().filter_map(|(_, packet)| match packet {
            Packet::BuffAdd(buff) => Some(buff.ref_skill_id),
            _ => None,
        });
        assert_eq!(buffs.next(), lends.then_some(SKILL));
    }
}

/// It stays where it is, but what it gave is gone, with the buff of its skill.
#[test]
fn who_wears_one_is_told_once_that_its_time_is_over() {
    let mut scene = scene(vec![], vec![one(WORN, unix_now() + 3600)]);
    let (hero, uid) = scene.who[0];
    send(&mut scene.world, hero, cast(SKILL));
    over(&mut scene.world, hero, STEPS_PER_SECOND);
    scene.world.state_mut::<Looked>().0 = unix_now() - 10;
    scene.character_mut(0).avatar[0].awake_until = unix_now() - 5;

    let seen = over(&mut scene.world, hero, 3 * STEPS_PER_SECOND);
    let told = seen.iter().filter_map(|(_, packet)| match packet {
        Packet::DevilSpiritUpdate(update) => Some(update),
        _ => None,
    });
    let is_over = DevilSpiritUpdate::Over { slot: WORN };
    assert_eq!(told.collect::<Vec<_>>(), [&is_over]);
    let ends = |packet: &Packet| matches!(packet, Packet::BuffRemove(_));
    assert!(seen.iter().any(|(_, packet)| ends(packet)), "{seen:?}");
    let boosts = scene.world.boosts(uid);
    assert_eq!(values::maxima(scene.character(0), &boosts), (239, 239));
    assert_eq!(scene.character(0).avatar.len(), 1);
}

/// In turn it is refused for: a slot that is none of the bag, an empty one, a blade, and one
/// that was never awakened.
#[test]
fn an_item_makes_its_time_longer() {
    let bag = vec![
        item(13, EXTENSION, 9),
        item(14, BLADE, 1),
        one(15, 0),
        one(16, unix_now() + 3600),
        one(17, 1),
    ];
    let mut scene = scene(bag, vec![]);
    scene.play(
        "
        A> 704C 0D EC86 0C
        A< B04C 02 8218
        A> 704C 0D EC86 14
        A< B04C 02 0300
        A> 704C 0D EC86 0E
        A< B04C 02 0300
        A> 704C 0D EC86 0F
        A< B04C 02 F818
        ",
    );
    let hero = scene.who[0].0;
    for (slot, expected) in [(16, 3600 + DAYS_28), (17, DAYS_28)] {
        let on_it = vec![13, 0xEC, 0x86, slot];
        scene.world.receive(hero, 0x704C, on_it.into());
        let (opcode, told) = frames(&mut scene.world, hero).pop().unwrap();
        assert_eq!((opcode, &told[..2]), (0x3078, &[2, slot][..]));
        let seconds = u32::from_le_bytes(told[2..].try_into().unwrap());
        assert!(about(seconds, expected), "{seconds}");
        let mut bag = scene.character(0).bag.iter();
        let spirit = bag.find(|item| item.slot == slot).unwrap();
        assert!(about(spirit::time_left(spirit), expected));
    }
}
