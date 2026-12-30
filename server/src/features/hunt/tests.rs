//! The snowmen and the ghosts, and what So-Ok gives for what they leave, in-process.

use bytes::Bytes;
use packets::agent::prelude::{ItemUseEffect, ItemUseRequest, ItemUseResponse, TalkRequest};
use packets::agent::quest::{TalkMenu, TalkMenuAnswer, TALK_FIRST_ENTRY};
use packets::agent::server_mission::{
    MissionOfGoal, MissionReward, MissionStand, MissionStands, MissionWhom, ServerMission,
};
use packets::Packet;

use super::bomb::{NOBODY, NOT_IN_TOWN};
use super::missions::{fulfil, Missions, PRINCESS, WHITE_KNIGHT};
use super::{CANDY, GHOST, PINE, SNOWFLAKE, SNOWMAN, SO_OK};
use crate::boosts::Value;
use crate::features::festival::api::{hold, Held};
use crate::features::testing::client::select;
use crate::features::testing::fight::{arena, armed, attack, monster_row};
use crate::features::testing::gold::add_piles;
use crate::features::testing::{
    character, empty_shard, frames, npc, npc_row, row, send, shard, steps, teleport, unnumbered,
    wire, REGION,
};
use crate::monster::Monster;
use crate::nest::Tactics;
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

const MANGNYANG: u32 = 1933;

/// `ITEM_EVENT_REPAIR_HAMMER`, the only gift these worlds have.
const HAMMER: u32 = 24458;

/// `ITEM_ETC_HALLOWEEN_BOMB_EGG`
const EGG: u32 = 26657;

/// What the keys of what So-Ok says begin with.
const WINTER: &str = "SN_TALK_QEV_SERVER_EVENT_QUEST_";
const HALLOWEEN: &str = "SN_TALK_QEV_CH_EVENT_KISAENG_HALLOWEEN_";

/// Where So-Ok stands, a step from the characters.
const HERS: &str = "3861\t25000\t969.0\t0.0\t1400.0";

/// The nests of `npcpos`, a snowman and a ghost as `characterdata_30000.txt` has them, So-Ok, what
/// she takes and the gift. A monster of level 1 drops 28 to 59 gold.
fn refdata(npcpos: &str) -> RefData {
    let mut refdata = arena(npcpos);
    let snowman = [
        "28811", "0", "30", "120", "10", "1", "11", "7", "1", "27", "24",
    ];
    let ghost = ["26665", "0", "0", "75", "6", "1", "13", "7", "1", "27", "0"];
    for monster in [snowman, ghost] {
        refdata.add_characters(&monster_row(monster, &[])).unwrap();
    }
    let so_ok = npc_row(SO_OK, "NPC_CH_EVENT_KISAENG1");
    refdata.add_characters(&so_ok).unwrap();
    for (id, name, kind) in [
        ("28681", "ITEM_ETC_E091216_SNOWFLAKE", "9"),
        ("38837", "ITEM_ETC_E091216_PINE", "9"),
        ("26662", "ITEM_ETC_HALLOWEEN_CANDY", "9"),
        ("24458", "ITEM_EVENT_REPAIR_HAMMER", "13"),
    ] {
        let item = [(1, id), (2, name), (9, "3"), (10, "3"), (11, kind)];
        let item = [&item[..], &[(13, "180000"), (21, "1"), (57, "50")]].concat();
        refdata.add_items(&row(161, &item)).unwrap();
    }
    add_piles(&mut refdata);
    refdata.add_level_gold("1\t28\t59\r\n");
    refdata
}

/// Forty nests for two champions each, which attack of themselves. The first forty come before
/// the event and stay what they are; of the next forty about half are snowmen.
#[test]
fn a_snowman_comes_in_place_of_every_other_champion() {
    let rows = (1..=40).map(|x| format!("{MANGNYANG}\t25000\t{x}0.0\t0.0\t100.0\r\n"));
    let mut refdata = refdata(&rows.collect::<String>());
    for nest in &mut refdata.nests {
        let theirs = Tactics {
            aggressive: true,
            sees_hidden: false,
            ..nest.tactics
        };
        (nest.count, nest.champions) = (2, Some((101, theirs)));
    }
    let mut world = empty_shard(refdata, |_| {}, vec![]);
    let snowmen = |world: &World| {
        let all = world.monsters().map(|(_, monster)| monster);
        let snowmen = all.filter(|monster| monster.ref_id == SNOWMAN);
        let seen = |m: &Monster| (m.data.rarity, m.hp, m.tactics.aggressive);
        snowmen.map(seen).collect::<Vec<_>>()
    };
    assert_eq!((world.monsters().count(), snowmen(&world).len()), (40, 0));
    assert!(hold(&mut world, "snowmen", Held::Now));
    steps(&mut world, 14 * STEPS_PER_SECOND);
    let up = snowmen(&world);
    assert_eq!(world.monsters().count(), 80);
    assert!((10..=30).contains(&up.len()), "{}", up.len());
    assert!(up.iter().all(|seen| *seen == (0, 11, false)), "{up:?}");
}

/// Each swing with the sword hits twice, and would kill him at once if it took off what it deals.
/// He has no gold, though a pile falls from any other monster here.
#[test]
fn he_falls_after_eleven_hits() {
    let place = format!("{SNOWMAN}\t25000\t979.0\t0.0\t1419.0\r\n");
    let hero = armed(character("Hero", 969.0, 1419.0));
    let (mut world, cast) = shard(refdata(&place), |_| {}, vec![hero]);
    world.fix_gold_drop(1000);
    let snowman = world.monsters().next().expect("it is placed").0;
    send(&mut world, cast[0].0, attack(snowman));
    let mut left = vec![11];
    for _ in 0..10 * 39 {
        world.step();
        let hp = world.monster(snowman).map_or(0, |monster| monster.hp);
        if left.last() != Some(&hp) {
            left.push(hp);
        }
    }
    assert_eq!(left, [11, 9, 7, 5, 3, 1, 0]);
    assert_eq!(world.ground_items().count(), 0);
}

/// How many of each of `items` a thousand monsters of the kind `kind` leave for `hero`.
fn left<const N: usize>(world: &mut World, hero: u32, kind: u32, items: [u32; N]) -> [usize; N] {
    let place = world.player(hero).unwrap().character.position;
    let monster = world.place_monster(kind, place).unwrap();
    let left = (0..1000).flat_map(|_| world.more_drops(hero, monster));
    let left = left.collect::<Vec<_>>();
    items.map(|item| {
        let such = left.iter().filter(|(_, left)| *left == Item::one(0, item));
        such.count()
    })
}

/// About half of the snowmen leave a flake and one in twenty a pine. Without the event none does,
/// and no other monster ever.
#[test]
fn half_of_them_leave_a_snowflake() {
    let hero = character("Hero", 969.0, 1419.0);
    let (mut world, cast) = shard(refdata(""), |_| {}, vec![hero]);
    let hero = cast[0].1;
    let left = |world: &mut World, kind| left(world, hero, kind, [SNOWFLAKE, PINE]);
    assert_eq!(left(&mut world, SNOWMAN), [0, 0]);
    hold(&mut world, "snowmen", Held::Now);
    assert_eq!(left(&mut world, MANGNYANG), [0, 0]);
    let [flakes, pines] = left(&mut world, SNOWMAN);
    assert!((400..600).contains(&flakes), "{flakes}");
    assert!((20..100).contains(&pines), "{pines}");
}

/// What So-Ok says to `session`, which asks her for a gift and then goes.
fn asks(world: &mut World, session: SessionId) -> (u16, Vec<u8>) {
    let request = TalkRequest {
        unique_id: npc(world, SO_OK),
        talk_flag: 2,
    };
    send(world, session, request);
    steps(world, 1);
    let answer = TALK_FIRST_ENTRY;
    send(world, session, TalkMenuAnswer { answer });
    send(world, session, TalkMenuAnswer { answer });
    let said = frames(world, session).pop();
    send(world, session, TalkMenuAnswer { answer });
    said.expect("she answers")
}

fn says(talk: &str, what: char) -> (u16, Vec<u8>) {
    wire(TalkMenu::List {
        text: format!("{talk}{what}"),
        entries: vec!["SN_TALK_COMMON_EXIT".to_owned()],
    })
}

/// A character at So-Ok's with `bag` and room for three items.
fn visitor(name: &str, bag: Vec<Item>) -> Character {
    Character {
        inventory_size: 16,
        bag,
        ..character(name, 969.0, 1419.0)
    }
}

fn bag(world: &World, uid: u32) -> Vec<Item> {
    unnumbered(&world.player(uid).unwrap().character.bag)
}

/// Rich has what two gifts cost, and more, but room for one. He gets it, and has to make room for
/// the other; Poor lacks a flake.
#[test]
fn so_ok_has_gifts_for_flakes_and_pines() {
    let rich = vec![Item::new(13, SNOWFLAKE, 25), Item::new(14, PINE, 3)];
    let poor = vec![Item::new(13, SNOWFLAKE, 9), Item::new(14, PINE, 1)];
    let cast = vec![visitor("Rich", rich), visitor("Poor", poor.clone())];
    let (mut world, cast) = shard(refdata(HERS), |_| {}, cast);
    let [(rich, his), (poorer, theirs)] = cast[..] else {
        panic!("two came");
    };
    let so_ok = npc(&world, SO_OK);
    assert!(world.topics(his, so_ok).is_empty());
    hold(&mut world, "snowmen", Held::Now);

    let paid = [
        Item::new(13, SNOWFLAKE, 15),
        Item::new(14, PINE, 2),
        Item::one(15, HAMMER),
    ];
    for answer in ['C', 'D'] {
        assert_eq!(asks(&mut world, rich), says(WINTER, answer));
        assert_eq!(bag(&world, his), paid);
    }
    assert_eq!(asks(&mut world, poorer), says(WINTER, 'E'));
    assert_eq!(bag(&world, theirs), poor);
}

/// At Halloween about half of the ghosts leave a candy, and each is worth a gift. Who has none
/// hears of the event again.
#[test]
fn so_ok_has_a_gift_for_a_candy() {
    let hero = visitor("Hero", vec![Item::one(13, CANDY)]);
    let (mut world, cast) = shard(refdata(HERS), |_| {}, vec![hero]);
    let (session, hero) = cast[0];
    hold(&mut world, "halloween", Held::Now);
    for answer in ['C', 'A'] {
        assert_eq!(asks(&mut world, session), says(HALLOWEEN, answer));
        assert_eq!(bag(&world, hero), [Item::one(13, HAMMER)]);
    }
    let [candies] = left(&mut world, hero, GHOST, [CANDY]);
    assert!((400..600).contains(&candies), "{candies}");
}

/// Hero with two eggs, and Ada beside him.
fn throwers(mut refdata: RefData) -> (World, [(SessionId, u32); 2]) {
    let egg = [(1, "26657"), (9, "3"), (10, "3"), (11, "9"), (57, "10")];
    refdata.add_items(&row(161, &egg)).unwrap();
    let hero = visitor("Hero", vec![Item::new(13, EGG, 2)]);
    let cast = vec![hero, character("Ada", 969.0, 1449.0)];
    let (world, cast) = shard(refdata, |_| {}, cast);
    (world, cast.try_into().expect("two came"))
}

/// The client of `session` uses the eggs; what it is told.
fn throws(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    frames(world, session);
    let type_id = 0x04EC;
    send(world, session, ItemUseRequest::Simple { slot: 13, type_id });
    frames(world, session)
}

/// Hero keeps his eggs until he has selected Ada, whose client hears that one hit her.
#[test]
fn a_bomb_hits_the_character_that_is_selected() {
    let (mut world, [(hero, his), (ada, hers)]) = throwers(refdata(""));
    let refused = [wire(ItemUseResponse::Error { code: NOBODY })];
    assert_eq!(throws(&mut world, hero), refused);
    select(&mut world, hero, his);
    assert_eq!(throws(&mut world, hero), refused);

    select(&mut world, hero, hers);
    frames(&mut world, ada);
    let thrown = wire(ItemUseResponse::Success {
        slot: 13,
        remaining: 1,
        type_id: 0x04EC,
    });
    let hit = wire(ItemUseEffect {
        unique_id: hers,
        ref_id: EGG,
    });
    assert_eq!(throws(&mut world, hero), [thrown, hit.clone()]);
    assert_eq!(frames(&mut world, ada), [hit]);
}

#[test]
fn no_bomb_is_thrown_outside_a_town() {
    let mut refdata = refdata("");
    refdata
        .add_regions(&format!("{REGION}\t0\t0\tx\tx\t1\t1\t-1\n"))
        .unwrap();
    let (mut world, [(hero, _), (_, hers)]) = throwers(refdata);
    select(&mut world, hero, hers);
    let refused = [wire(ItemUseResponse::Error { code: NOT_IN_TOWN })];
    assert_eq!(throws(&mut world, hero), refused);
}

/// What the client of `session` is told of the missions.
fn told(world: &mut World, session: SessionId) -> Vec<ServerMission> {
    let read = |(opcode, body): (u16, Vec<u8>)| {
        let packet = Packet::deserialize(opcode, Bytes::from(body));
        match packet {
            Ok(Packet::ServerMission(told)) => Some(told),
            _ => None,
        }
    };
    frames(world, session)
        .into_iter()
        .filter_map(read)
        .collect()
}

/// What a kill gives the character `uid` for 100 EXP and 100 SP-EXP.
fn for_a_hundred(world: &World, uid: u32) -> [f32; 2] {
    let boosts = world.boosts(uid);
    [Value::Exp, Value::SkillExp].map(|value| boosts.on(value, 100.0))
}

/// Rich gets the three gifts that it takes with two players. So Ada has more of a kill too, until
/// the time is over.
#[test]
fn gifts_bring_everybody_more_exp() {
    let rich = Character {
        inventory_size: 20,
        ..visitor(
            "Rich",
            vec![Item::new(13, SNOWFLAKE, 30), Item::new(14, PINE, 3)],
        )
    };
    let cast = vec![rich, visitor("Ada", vec![])];
    let (mut world, cast) = shard(refdata(HERS), |_| {}, cast);
    let [(rich, _), (ada, hers)] = cast[..] else {
        panic!("two came");
    };
    hold(&mut world, "snowmen", Held::Now);
    let begin = told(&mut world, ada);
    let snowmen = ServerMission::Begins {
        mission: 30002,
        shown: 1,
        goal: Some(30),
    };
    assert_eq!((begin.len(), &begin[1]), (4, &snowmen));
    assert_eq!(for_a_hundred(&world, hers), [100.0, 100.0]);

    assert_eq!(asks(&mut world, rich), says(WINTER, 'C'));
    let done = ServerMission::Done {
        mission: 30001,
        whom: MissionWhom::All,
        stand: MissionStand::Same,
        reward: 30001,
        what: MissionReward::Exp {
            seconds: 1800,
            exp: 0.5,
            skill_exp: 0.5,
        },
    };
    assert_eq!(told(&mut world, ada), [done.clone()]);
    assert_eq!(for_a_hundred(&world, hers), [150.0, 150.0]);

    // it is done again: the one that runs ends first
    let over = ServerMission::RewardEnds {
        mission: 30001,
        reward: 30001,
    };
    fulfil(&mut world, 30001, hers);
    assert_eq!(told(&mut world, ada), [over.clone(), done]);
    assert_eq!(for_a_hundred(&world, hers), [150.0, 150.0]);

    let missions = &mut world.state_mut::<Missions>().0;
    missions.get_mut(&30001).unwrap().ends = Some(1);
    steps(&mut world, STEPS_PER_SECOND);
    assert_eq!(told(&mut world, ada), [over]);
    assert_eq!(for_a_hundred(&world, hers), [100.0, 100.0]);
}

/// Hero is told of it, and again after a teleport.
#[test]
fn each_snowman_that_falls_counts() {
    let place = format!("{SNOWMAN}\t25000\t979.0\t0.0\t1419.0\r\n");
    let hero = armed(character("Hero", 969.0, 1419.0));
    let (mut world, cast) = shard(refdata(&place), |_| {}, vec![hero]);
    let session = cast[0].0;
    hold(&mut world, "snowmen", Held::Now);
    told(&mut world, session);
    let snowman = world.monsters().next().expect("it is placed").0;
    send(&mut world, session, attack(snowman));
    steps(&mut world, 10 * 39);
    let stand = MissionOfGoal {
        mission: 30002,
        count: 1,
        goal: 20,
    };
    let missions = vec![stand];
    let stands = MissionStands::Goals { missions };
    let stands = ServerMission::Stands { stands };
    assert_eq!(told(&mut world, session), [stands.clone()]);
    teleport(&mut world, session, 969.0, 1419.0);
    assert_eq!(told(&mut world, session), [stands]);
}

/// Those for level 30 come to Hero, who has level 35: a knight for every second time that enough
/// snowmen fell, and the Princess for the third knight. Each goes for the next one or with the
/// event.
#[test]
fn the_snowmen_bring_the_knight_and_he_the_princess() {
    let (knight, princess) = (WHITE_KNIGHT + 2, PRINCESS + 2);
    let mut refdata = refdata("");
    for monster in [knight, princess] {
        let monster = monster.to_string();
        let values = [
            monster.as_str(),
            "3",
            "30",
            "180",
            "10",
            "30",
            "484113",
            "7",
            "1",
            "27",
            "0",
        ];
        refdata.add_characters(&monster_row(values, &[])).unwrap();
    }
    let hero = Character {
        level: 35,
        ..character("Hero", 969.0, 1419.0)
    };
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let hero = cast[0].1;
    assert!(!fulfil(&mut world, 30002, hero));
    hold(&mut world, "snowmen", Held::Now);
    let mut came = |times| {
        for _ in 0..times {
            assert!(fulfil(&mut world, 30002, hero));
        }
        let all = world.monsters().map(|(_, monster)| monster.ref_id);
        all.collect::<Vec<_>>()
    };
    assert!(came(1).is_empty());
    assert_eq!(came(1), [knight]);
    assert_eq!(came(4), [knight, princess]);
    hold(&mut world, "snowmen", Held::Never);
    assert_eq!(world.monsters().count(), 0);
}
