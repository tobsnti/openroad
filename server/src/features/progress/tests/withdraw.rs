//! What a potion takes back of a skill or a mastery, and what it costs.

use packets::agent::ingame::{
    CharacterPointsUpdate, MasteryLevelDownRequest, MasteryLevelDownResponse,
    MasterySkillLevelDownResponse, SkillLevelDownRequest, SkillWithdrawalOffer,
};
use packets::agent::inventory::{
    InventoryItemUpdate, InventoryOperationResponse, InventoryOperationResult,
};

use packets::agent::prelude::TalkRequest;
use packets::agent::quest::{TalkMenu, TalkMenuAnswer, TALK_FIRST_ENTRY};

use super::skill;
use crate::features::testing::{
    character, frames, npc, npc_row, opcodes, row, send, shard, steps, wire,
};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{Reason, SessionId, World};

/// The potion of the herb dealers, which takes gold as well, that of the item mall and another
/// item.
const PAID: u32 = 3673;
const FREE: u32 = 3828;
const OTHER: u32 = 4;

/// Hero is at level 10, where a monster drops 60 gold at least, and has 50,000 gold, the mastery
/// 257 at 9 and 258 at 1, and `skills`; in his bag are `potions` by their slot, item and count.
/// SMASH_A_01 to _03 (3, 291 and 292, group 174) ask for 257 at 5, 7 and 9 and cost 2, 5 and
/// 7 SP; the skill 900 asks for the second of them.
fn practised(skills: &[u32], potions: &[(u8, u32, u16)]) -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    let levels = ["1\t118\t1", "7\t9048\t5", "8\t13160\t6"];
    refdata.add_levels(&levels.join("\r\n")).unwrap();
    refdata.add_level_gold("10\t60\t125");
    let names = [
        ("3673", "ITEM_QSP_ALL_POTION_1_01"),
        ("3828", "ITEM_MALL_SKILL_RESTORATION_POTION"),
        ("4", "ITEM_ETC_HP_POTION_01"),
    ];
    let items = names.map(|(id, name)| row(161, &[(1, id), (2, name), (9, "3"), (10, "3")]));
    refdata.add_items(&items.join("\n")).unwrap();
    let rows = [
        skill("3", "174", "1", ("257", "5"), "2", &[]),
        skill("291", "174", "2", ("257", "7"), "5", &[]),
        skill("292", "174", "3", ("257", "9"), "7", &[]),
        skill(
            "900",
            "175",
            "1",
            ("258", "1"),
            "1",
            &[(40, "174"), (43, "2")],
        ),
    ];
    refdata.add_skills(&rows.join("\n")).unwrap();
    let hero = Character {
        gold: 50_000,
        masteries: vec![(257, 9), (258, 1)],
        skills: skills.to_vec(),
        bag: potions
            .iter()
            .map(|(slot, id, count)| Item::new(*slot, *id, *count))
            .collect(),
        ..character("Hero", 969.0, 1419.0)
    };
    let (world, cast) = shard(refdata, |_| {}, vec![hero]);
    (world, cast[0].0, cast[0].1)
}

/// What `session` hears as it asks to bring the skill `ref_skill_id` down to `new_level`.
fn lower(
    world: &mut World,
    session: SessionId,
    ref_item_id: u32,
    ref_skill_id: u32,
    new_level: u8,
) -> Vec<(u16, Vec<u8>)> {
    let request = SkillLevelDownRequest {
        ref_item_id,
        ref_skill_id,
        new_level,
    };
    send(world, session, request);
    frames(world, session)
}

/// The same for a mastery.
fn lower_mastery(
    world: &mut World,
    session: SessionId,
    ref_item_id: u32,
    mastery_id: u32,
    new_level: u8,
) -> Vec<(u16, Vec<u8>)> {
    let request = MasteryLevelDownRequest {
        ref_item_id,
        mastery_id,
        new_level,
    };
    send(world, session, request);
    frames(world, session)
}

fn points(amount: u32) -> (u16, Vec<u8>) {
    wire(CharacterPointsUpdate::Sp { amount, display: 1 })
}

/// From level 3 to 1 with the potion of the mall: one goes of each stack, the lowest slot first,
/// and all the SP of both levels come back. The client hears of the smaller stack before the
/// answer, and of the empty slot last.
#[test]
fn a_skill_goes_down_and_gives_its_points_back() {
    let (mut world, s, uid) = practised(&[292], &[(20, FREE, 5), (15, FREE, 1)]);
    let told = lower(&mut world, s, FREE, 292, 1);
    let fewer = InventoryItemUpdate {
        slot: 20,
        mask: InventoryItemUpdate::QUANTITY,
        quantity: Some(4),
        ..InventoryItemUpdate::default()
    };
    let gone = InventoryOperationResponse {
        result: 1,
        operation: Some(InventoryOperationResult::Removed { slot: 15, kind: 3 }),
        error: None,
    };
    let done = MasterySkillLevelDownResponse::Success { new_skill_id: 3 };
    assert_eq!(told[..3], [wire(fewer), points(12), wire(done)]);
    assert_eq!((told[3].0, &told[4..]), (0x303D, &[wire(gone)][..]));
    let c = &world.player(uid).unwrap().character;
    assert_eq!((&c.skills[..], c.skill_points), (&[3][..], 12));
    assert_eq!((c.gold, c.bag.len()), (50_000, 1));
}

/// To level 0 with the potion that takes gold: 9,000 and 10,200 for the levels that ask for 257
/// at 5 and at 7, and 6 of the 7 SP come back. The answer names the skill that is forgotten.
#[test]
fn a_potion_that_takes_gold_gives_80_percent_of_the_points() {
    let (mut world, s, uid) = practised(&[291], &[(15, PAID, 3)]);
    let told = lower(&mut world, s, PAID, 291, 0);
    assert_eq!(opcodes(&told), [0x3040, 0x304E, 0x304E, 0xB202, 0x303D]);
    let gold = CharacterPointsUpdate::Gold {
        amount: 50_000 - 19_200,
        display: 0,
    };
    let done = MasterySkillLevelDownResponse::Success { new_skill_id: 291 };
    assert_eq!(told[1..4], [wire(gold), points(6), wire(done)]);
    let c = &world.player(uid).unwrap().character;
    assert_eq!((c.skills.len(), c.gold), (0, 30_800));
}

/// The levels 9 and 8 of the mastery cost 6 and 5 SP to reach, and take 10,800 and 10,200
/// gold. The first level cost nothing, so nothing comes back for it.
#[test]
fn a_mastery_goes_down() {
    let (mut world, s, uid) = practised(&[291], &[(15, PAID, 2), (16, FREE, 1)]);
    let told = lower_mastery(&mut world, s, PAID, 257, 7);
    assert_eq!(opcodes(&told), [0x304E, 0x304E, 0xB203, 0x303D, 0xB034]);
    let done = |mastery_id, new_level| {
        wire(MasteryLevelDownResponse::Success {
            mastery_id,
            new_level,
        })
    };
    assert_eq!(told[1..3], [points(9), done(257, 7)]);
    let told = lower_mastery(&mut world, s, FREE, 258, 0);
    assert_eq!(opcodes(&told), [0xB203, 0x303D, 0xB034]);
    assert_eq!(told[0], done(258, 0));
    let c = &world.player(uid).unwrap().character;
    assert_eq!(c.masteries, [(257, 7), (258, 0)]);
    assert_eq!((c.gold, c.skill_points), (29_000, 9));
}

/// Each refusal of the original, in its order; for an item that is no such potion nothing is
/// answered.
#[test]
fn what_cannot_go_down_stays() {
    let potions = [(15, FREE, 2), (16, PAID, 3)];
    let (mut world, s, uid) = practised(&[292, 900], &potions);
    world.player_mut(uid).unwrap().character.gold = 10_000;
    let refused = |code| vec![wire(MasterySkillLevelDownResponse::Failure(code))];
    for (potion, id, new, code) in [
        (FREE, 291, 1, 0x7801),
        (FREE, 292, 3, 0x7802),
        (FREE, 292, 255, 0x7802),
        (PAID, 292, 0, 0x7804),
        (FREE, 292, 0, 0x7805),
        (FREE, 292, 1, 0x7806),
    ] {
        let told = lower(&mut world, s, potion, id, new);
        assert_eq!(told, refused(code), "{id} to {new}");
    }
    let refused = |code| vec![wire(MasteryLevelDownResponse::Failure(code))];
    for (id, new, code) in [
        (259, 0, 0x7801),
        (257, 9, 0x7802),
        (257, 6, 0x7805),
        (257, 8, 0x7806),
        (258, 0, 0x7806),
    ] {
        let told = lower_mastery(&mut world, s, FREE, id, new);
        assert_eq!(told, refused(code), "{id} to {new}");
    }
    assert!(world.take_events().is_empty());
    assert_eq!(lower(&mut world, s, OTHER, 292, 2), []);
    let events = world.take_events();
    assert!(matches!(
        events[..],
        [crate::world::Event::Rejected {
            reason: Reason::NotHandled,
            ..
        }]
    ));
    let c = &world.player(uid).unwrap().character;
    assert_eq!((c.skills.len(), c.skill_points, c.bag.len()), (2, 0, 2));
}

/// The dealer talks about it from level 20 on. Who has no potion that takes gold hears so, and
/// who has one is offered the window for it.
#[test]
fn a_dealer_lets_who_has_a_potion_use_it() {
    const DEALER: u32 = 2012;
    let mut refdata = RefData::default();
    refdata
        .add_characters(&npc_row(DEALER, "NPC_CH_POTION"))
        .unwrap();
    refdata
        .add_npcs(&format!("{DEALER}\t25000\t969.0\t0.0\t1400.0"))
        .unwrap();
    let potion = [(1, "3673"), (2, "ITEM_QSP_ALL_POTION_1_01"), (9, "3")];
    refdata.add_items(&row(161, &potion)).unwrap();
    let hero = |level, bag| Character {
        level,
        bag,
        ..character("Hero", 969.0, 1419.0)
    };
    let cast = vec![
        hero(19, Vec::new()),
        hero(20, Vec::new()),
        hero(20, vec![Item::new(13, PAID, 1)]),
    ];
    let cast: Vec<Character> = (cast.into_iter().zip(["Young", "Poor", "Rich"]))
        .map(|(character, name)| Character {
            name: name.to_owned(),
            ..character
        })
        .collect();
    let (mut world, cast) = shard(refdata, |_| {}, cast);
    let menu = |text: &str, entries: &[&str]| {
        wire(TalkMenu::List {
            text: text.to_owned(),
            entries: entries.iter().map(|&key| key.to_owned()).collect(),
        })
    };
    let [young, poor, rich] = [0, 1, 2].map(|at| cast[at].0);
    for session in [young, poor, rich] {
        let request = TalkRequest {
            unique_id: npc(&world, DEALER),
            talk_flag: 2,
        };
        send(&mut world, session, request);
        steps(&mut world, 1);
    }
    assert_eq!(opcodes(&frames(&mut world, young)), [0xB046]);
    let topic = menu("SN_NPC_CH_POTION_QS", &["SN_QSP_ALL_POTION_1"]);
    let explains = menu(
        "SN_TALK_QSP_ALL_POTION_1_00",
        &["SN_TALK_QSP_ALL_POTION_1_07"],
    );
    let refuses = menu("SN_TALK_QSP_ALL_POTION_1_05", &["SN_TALK_COMMON_OK"]);
    for (session, last) in [(poor, refuses), (rich, wire(SkillWithdrawalOffer))] {
        assert_eq!(frames(&mut world, session)[1..], [topic.clone()]);
        for said in [explains.clone(), last] {
            let answer = TALK_FIRST_ENTRY;
            send(&mut world, session, TalkMenuAnswer { answer });
            assert_eq!(frames(&mut world, session), [said]);
        }
    }
}
