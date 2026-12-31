//! The scrolls that give a buff: what is told of it, that it runs on after a
//! teleport, a logout and the end of the server, and when a scroll is refused.

use packets::agent::ingame::BuffRemainTime;
use packets::agent::prelude::{ItemUseRequest, ItemUseResponse};

use super::*;
use crate::features::buff::scroll::Lasting;
use crate::features::testing::fight::until_dead;
use crate::features::testing::gold::add_piles;
use crate::features::testing::{enter, on_store};
use crate::placed::Dropped;
use crate::refdata::RefData;
use crate::store::AccountId;

/// Rows of the user's skilldata as [`learn`] takes them, most with 10 s in place of
/// one hour or two: SKILL_QNO_CH_EUROPE_1_02_01 makes its user 20 % faster,
/// SKILL_QNO_RM_VILLAGECHIEF_2_01_01 has it hit more often,
/// SKILL_QNO_EU_CONS_1_01_01 and SKILL_QNO_EU_CONS_12_02_01 give it more HP and
/// have it regain more, and with SKILL_ETC_WARENETWORK_EVENT_01 more gold falls for
/// it. SKILL_ETC_DETECT_01_01 finds who hides, here with a parameter that is not known.
const SKILLS: &str = "\
    3644 345 1 1 0 0 1000 6 0 cbuf dura 10000 hste 20\n\
    3681 360 1 1 0 0 1000 14 0 cbuf dura 10000 hr 0 20\n\
    7123 402 1 1 0 0 1000 47 0 cbuf dura 15000 bldr 35 30 30 dtt 7 3 efr 2 1 100\n\
    7099 378 1 1 0 0 1000 25 0 cbuf dura 10000 hpi 100\n\
    7101 380 1 1 0 0 1000 25 0 cbuf dura 10000 irgc 500\n\
    7122 401 1 1 0 0 1000 72 0 cbuf dura 1800000 gdr 50";

/// The scrolls in the hero's bag, by the slot: two of each of [`SKILLS`], and two
/// of the first for a character of level 11.
const FASTER: u8 = 13;
const SURER: u8 = 14;
const UNKNOWN: u8 = 15;
const FOR_LEVEL_11: u8 = 16;
const HEALTHIER: u8 = 17;
const RECOVERING: u8 = 18;
const RICHER: u8 = 19;

/// The data and the hero, of level 10, with the scrolls.
fn scrolls() -> (RefData, Character) {
    let mut refdata = arena("");
    learn(&mut refdata, SKILLS);
    let scrolls = [
        (FASTER, "SKILL_3644", "0"),
        (SURER, "SKILL_3681", "0"),
        (UNKNOWN, "SKILL_7123", "0"),
        (FOR_LEVEL_11, "SKILL_3644", "11"),
        (HEALTHIER, "SKILL_7099", "0"),
        (RECOVERING, "SKILL_7101", "0"),
        (RICHER, "SKILL_7122", "0"),
    ];
    let bag = scrolls.map(|(slot, skill, level)| {
        let id = (900 + u32::from(slot)).to_string();
        let named = [(0, "1"), (1, &id), (2, "SCROLL")];
        let kind = [(9, "3"), (10, "3"), (11, "13"), (12, "1")];
        let rest = [(32, "1"), (33, level), (119, skill)];
        let scroll = row(161, &[&named[..], &kind, &rest].concat());
        refdata.add_items(&scroll).unwrap();
        Item::new(slot, id.parse().unwrap(), 2)
    });
    let hero = Character {
        bag: bag.to_vec(),
        ..character("Hero", 969.0, 1419.0)
    };
    (refdata, hero)
}

/// The hero with the scrolls and a second character, who sees it: their sessions
/// and the hero's uid.
fn two() -> (World, SessionId, SessionId, u32) {
    let (refdata, hero) = scrolls();
    let second = character("Second", 989.0, 1419.0);
    let (world, cast) = shard(refdata, |_| {}, vec![hero, second]);
    (world, cast[0].0, cast[1].0, cast[0].1)
}

/// The hero uses the scroll in `slot`; what it is answered.
fn read(world: &mut World, session: SessionId, slot: u8) -> Vec<(u16, Vec<u8>)> {
    let type_id = 0x0EEC;
    send(world, session, ItemUseRequest::Simple { slot, type_id });
    frames(world, session)
}

/// The skills and how long they run, in ms, that `sent` tells the hero of: each
/// 0xB0BD with the 0x3206 of its instance.
fn told(sent: &[(u16, Vec<u8>)]) -> Vec<(u32, u32)> {
    let packet = |(op, body): &(u16, Vec<u8>)| {
        Packet::deserialize(*op, Bytes::copy_from_slice(body)).unwrap()
    };
    let packets: Vec<Packet> = sent.iter().map(packet).collect();
    let time = |instance: u32| {
        packets.iter().find_map(|packet| match packet {
            Packet::BuffRemainTime(BuffRemainTime::Own {
                buff_instance_id,
                remaining_play_ms,
            }) if *buff_instance_id == instance => Some(*remaining_play_ms),
            _ => None,
        })
    };
    let buff = |packet: &Packet| match packet {
        Packet::BuffAdd(add) => Some((add.ref_skill_id, time(add.buff_instance_id)?)),
        _ => None,
    };
    packets.iter().filter_map(buff).collect()
}

/// The buff is told as that of a skill, and the hero alone hears how long it
/// runs. It runs at 60 in place of 50, and one scroll is left.
#[test]
fn a_scroll_puts_its_buff_on_its_user() {
    let (mut world, a, b, hero) = two();
    let sent = read(&mut world, a, FASTER);
    let cast = buffed(hero, 3644, instance_of(&sent));
    let used = [0xB04C, 0x305C];
    let cast_and_changes = [0xB070, 0xB071, 0xB0BD, 0x30D0, 0x303D, 0x3206];
    assert_eq!(opcodes(&sent), [&used[..], &cast_and_changes].concat());
    assert_eq!(sent[2..5], encoded(&cast));
    assert_eq!(told(&sent), [(3644, 10_000)]);
    assert_eq!(world.player(hero).unwrap().run_speed, 60.0);
    let seen = frames(&mut world, b);
    assert_eq!(opcodes(&seen), [0x305C, 0xB070, 0xB071, 0xB0BD, 0x30D0]);
    let bag = &world.player(hero).unwrap().character.bag;
    assert_eq!(bag[0].count, 1);
}

/// 3 s in one place, 2 s after a teleport, and a logout: the time stands still
/// while the hero is away, and the server may end meanwhile. After the rest the
/// buff is over for good.
#[test]
fn the_buff_of_a_scroll_runs_on_when_its_user_is_back() {
    let (mut world, a, _, _) = two();
    read(&mut world, a, FASTER);
    steps(&mut world, 90);
    frames(&mut world, a);
    teleport(&mut world, a, 979.0, 1419.0);
    assert_eq!(told(&frames(&mut world, a)), [(3644, 7000)]);
    read(&mut world, a, SURER);
    steps(&mut world, 60);
    world.disconnect(a);
    steps(&mut world, 300);

    let mut world = on_store(world.take_store(), scrolls().0, |_| {});
    let (a, _) = enter(&mut world, "Hero");
    let sent = told(&frames(&mut world, a));
    assert_eq!(sent, [(3644, 5000), (3681, 8000)]);
    let ends = removals(&mut world, a, 250);
    let ends: Vec<u64> = ends.iter().map(|(step, _)| *step).collect();
    assert_eq!(ends, [151, 241]);
    world.disconnect(a);
    let (a, _) = enter(&mut world, "Hero");
    assert_eq!(told(&frames(&mut world, a)), []);
}

/// Its user ends it with 0x7074 `01 05`.
#[test]
fn an_ended_buff_does_not_come_back() {
    let (mut world, a, _, _) = two();
    read(&mut world, a, FASTER);
    read(&mut world, a, SURER);
    send(&mut world, a, cancel(3644, None));
    frames(&mut world, a);
    teleport(&mut world, a, 979.0, 1419.0);
    assert_eq!(told(&frames(&mut world, a)), [(3681, 10_000)]);
}

/// While its buff runs, for a character of a higher level, and when this server
/// does not know what it does, a scroll stays in the bag.
#[test]
fn a_scroll_that_gives_nothing_is_kept() {
    let (mut world, a, _, hero) = two();
    let refused = |code| encoded(&[Packet::ItemUseResponse(ItemUseResponse::Error { code })]);
    assert_eq!(read(&mut world, a, FOR_LEVEL_11), refused(0x186C));
    assert_eq!(read(&mut world, a, UNKNOWN), refused(0x183E));
    read(&mut world, a, FASTER);
    steps(&mut world, 60);
    frames(&mut world, a);
    assert_eq!(read(&mut world, a, FASTER), refused(0x1894));
    let bag = &world.player(hero).unwrap().character.bag;
    let counts: Vec<u16> = bag.iter().map(|scroll| scroll.count).collect();
    assert_eq!(counts, [1, 2, 2, 2, 2, 2, 2]);
}

/// The maximum HP that `sent` tells the hero of last (0x303D).
fn most_hp(sent: &[(u16, Vec<u8>)]) -> Option<u32> {
    let told = |(op, body): &(u16, Vec<u8>)| match Packet::deserialize(
        *op,
        Bytes::copy_from_slice(body),
    ) {
        Ok(Packet::CharacterStatsUpdate(values)) => Some(values.max_hp),
        _ => None,
    };
    sent.iter().rev().find_map(told)
}

/// 100 HP more than 239, of which the hero regains 8/1000 every 4 s. When the
/// 10 s are over, what is above 239 goes with the next regeneration.
#[test]
fn more_hp_are_regained_and_go_with_the_buff() {
    let (mut world, a, _, hero) = two();
    let hp = |world: &World| world.player(hero).unwrap().character.hp;
    assert_eq!(most_hp(&read(&mut world, a, HEALTHIER)), Some(339));
    steps(&mut world, 241);
    assert_eq!(hp(&world), 239 + 2 * 2);
    frames(&mut world, a);
    steps(&mut world, 61);
    assert_eq!(most_hp(&frames(&mut world, a)), Some(239));
    assert_eq!(hp(&world), 243);
    steps(&mut world, 60);
    assert_eq!(hp(&world), 239);
}

/// 48/1000 of 239 HP in place of 8.
#[test]
fn a_scroll_has_its_user_regain_six_times_as_much() {
    let (mut world, a, _, hero) = two();
    world.player_mut(hero).unwrap().character.hp = 100;
    read(&mut world, a, RECOVERING);
    steps(&mut world, 121);
    assert_eq!(world.player(hero).unwrap().character.hp, 111);
}

/// This Mangnyang always has 40 gold.
#[test]
fn a_scroll_has_half_as_much_gold_again_fall_for_its_user() {
    for (scroll, amount) in [(None, 40), (Some(RICHER), 60)] {
        let (mut refdata, hero) = scrolls();
        refdata.add_npcs(MANGNYANG).unwrap();
        add_piles(&mut refdata);
        refdata.add_level_gold("1\t40\t40\r\n");
        let (mut world, a, _, mob) = against(refdata, hero);
        world.fix_gold_drop(1000);
        if let Some(slot) = scroll {
            read(&mut world, a, slot);
        }
        until_dead(&mut world, a, mob);
        let fallen: Vec<Dropped> = world.ground_items().map(|(_, item)| item.what).collect();
        assert_eq!(fallen, [Dropped::Gold { ref_id: 1, amount }]);
    }
}

/// The store would refuse to erase it with a row left.
#[test]
fn an_erased_character_leaves_no_buff() {
    let (mut world, a, _, hero) = two();
    read(&mut world, a, FASTER);
    let character = world.player(hero).unwrap().character.clone();
    world.disconnect(a);
    world.act(|world| world.erase_character(AccountId(1), &character));
    let world = on_store(world.take_store(), scrolls().0, |_| {});
    assert_eq!(world.state::<Lasting>().0.iter().count(), 0);
}
