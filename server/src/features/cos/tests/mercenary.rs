//! The guild's mercenaries: what a scroll calls, how long they stay, and where they are while
//! their owner is not there.

use packets::agent::cape::CapeRequest;
use packets::agent::entity_spawn::SpawnKind;
use packets::agent::guild::GuildCreateRequest;
use packets::agent::guild_leadership::GuildMasterTransferRequest;
use packets::agent::guild_mercenary::{
    MERCENARY_ATTACK, MERCENARY_DEFENCE, MERCENARY_HEALTH, MERCENARY_HIT,
};
use packets::agent::pet::{CosKind, MercenariesReleaseRequest};
use packets::agent::prelude::{ItemUseRequest, ItemUseResponse};

use super::super::mercenary::squad_mut;
use crate::boosts::Value;
use crate::clock::unix_now;
use crate::companion::Task;
use crate::features::guild::soldiers::{raise_to, train_to};
use crate::features::testing::client::select;
use crate::features::testing::fight::{add_robbers, lair, THIEF};
use crate::features::testing::{
    character, enter, frames, npc, npc_row, on_store, opcodes, record, row, send, shard, steps,
    teleport, wire, MODEL,
};
use crate::outfit;
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// ITEM_ETC_GUILD_CH_SOLDIER1_SCROLL and the European one of the first kind, with the
/// soldier rows each names: the first row of the kind, and its row at level 20, whose id
/// is 19 more. The rows have the HP of the first and, from the user's data, the people.
const CHINESE_SCROLL: u32 = 9280;
const EUROPEAN_SCROLL: u32 = 10385;
const CHINESE: u32 = 9524;
const EUROPEAN: u32 = 17950;
const LEVEL_20_HP: u32 = 30_000;
/// The slots the scrolls lie in, and the type word of a scroll in the request.
const SLOT: u8 = 0x17;
const EUROPEAN_SLOT: u8 = 0x18;
const SCROLL_WORD: u16 = 0x0E6C;

/// The data of the tests, with the monsters that the rows `monsters` of `npcpos` put in the
/// world. The soldiers bite as the Mangnyang does.
fn refdata(monsters: &str) -> RefData {
    let mut refdata = lair(monsters, "0");
    let scrolls = [
        (
            CHINESE_SCROLL,
            "ITEM_ETC_GUILD_CH_SOLDIER1_SCROLL",
            "COS_GUILD_CH_SOLDIER1_001",
        ),
        (
            EUROPEAN_SCROLL,
            "ITEM_ETC_GUILD_EU_SOLDIER1_SCROLL",
            "COS_GUILD_EU_SOLDIER1_001",
        ),
    ];
    let scrolls = scrolls.map(|(id, name, soldier)| {
        let id = id.to_string();
        let type_ids = [(9, "3"), (10, "3"), (11, "12"), (12, "1")];
        let rest = [(1, &*id), (2, name), (118, "20"), (119, soldier)];
        row(161, &[&type_ids[..], &rest[..]].concat())
    });
    refdata.add_items(&scrolls.join("\n")).unwrap();
    let kinds = [
        (CHINESE, "COS_GUILD_CH_SOLDIER1", "0"),
        (EUROPEAN, "COS_GUILD_EU_SOLDIER1", "1"),
    ];
    let soldiers = kinds.map(|(first, name, people)| {
        let rows = [(1, "1", "1000"), (20, "20", "30000")];
        rows.map(|(level, text, hp)| {
            let id = (first + level - 1).to_string();
            let own = format!("{name}_{level:03}");
            let first_name = format!("{name}_001");
            let type_ids = [(9, "1"), (10, "2"), (11, "3"), (12, "5")];
            let rest = [(1, &*id), (2, &*own), (4, &*first_name), (14, people)];
            let body = [(46, "20"), (47, "50"), (50, "4"), (57, text), (59, hp)];
            let fight = [(71, "8"), (75, "27"), (77, "27"), (78, "2"), (83, "160")];
            row(
                105,
                &[&type_ids[..], &rest[..], &body[..], &fight[..]].concat(),
            )
        })
        .join("\n")
    });
    refdata.add_characters(&soldiers.join("\n")).unwrap();
    refdata
        .add_characters(&npc_row(2021, "NPC_CH_GENARAL_SP"))
        .unwrap();
    refdata
        .add_npcs("2021\t25000\t990.0\t0.0\t1419.0\r\n")
        .unwrap();
    refdata
}

/// Hero, who has founded a guild of level `level` at the general of Jangan and has two scrolls
/// of the Chinese and one of the European kind, Ada, who has a scroll and no guild, and Kiro,
/// who looks on.
fn scene(level: u8) -> (World, [(SessionId, u32); 3]) {
    scene_in(refdata(""), level)
}

/// [`scene`] in a world of the data `refdata`.
fn scene_in(refdata: RefData, level: u8) -> (World, [(SessionId, u32); 3]) {
    let rich = |name: &str, x: f32, bag: Vec<Item>| Character {
        level: 20,
        max_level: 20,
        gold: 1_000_000,
        bag,
        ..character(name, x, 1419.0)
    };
    let hero_bag = vec![
        Item::new(SLOT, CHINESE_SCROLL, 2),
        Item::new(EUROPEAN_SLOT, EUROPEAN_SCROLL, 1),
    ];
    let cast = vec![
        rich("Hero", 969.0, hero_bag),
        rich("Ada", 975.0, vec![Item::new(SLOT, CHINESE_SCROLL, 1)]),
        character("Kiro", 979.0, 1419.0),
    ];
    let (mut world, who) = shard(refdata, |_| {}, cast);
    let general = npc(&world, 2021);
    let (hero, uid) = who[0];
    select(&mut world, hero, general);
    let name = "OpenRoad".to_owned();
    send(
        &mut world,
        hero,
        GuildCreateRequest {
            npc_unique_id: general,
            name,
        },
    );
    raise_to(&mut world, uid, level);
    for (session, _) in &who {
        frames(&mut world, *session);
    }
    (world, [who[0], who[1], who[2]])
}

/// The client of `session` reads the scroll in `slot`; what it is sent.
fn read(world: &mut World, session: SessionId, slot: u8) -> Vec<(u16, Vec<u8>)> {
    frames(world, session);
    send(
        world,
        session,
        ItemUseRequest::Simple {
            slot,
            type_id: SCROLL_WORD,
        },
    );
    frames(world, session)
}

/// The refusal that a client is sent for a scroll it read.
fn refused(code: u16) -> (u16, Vec<u8>) {
    wire(ItemUseResponse::Error { code })
}

/// The unique ids of the soldiers of the character `uid`, and their HP.
fn soldiers(world: &World, uid: u32) -> Vec<(u32, u32)> {
    let all = world.companions_of(uid);
    let soldiers = all.filter(|(_, soldier)| soldier.kind == CosKind::Fellow);
    soldiers
        .map(|(soldier, companion)| (soldier, companion.hp))
        .collect()
}

/// A guild of level 4 lets its master call three, of its own level and people, and the scroll
/// is used up. Whoever sees them is shown them with the guild and the model of their owner.
#[test]
fn a_scroll_calls_as_many_soldiers_as_the_guild_may_at_the_level_of_the_master() {
    let (mut world, [(hero, uid), (_, _), (kiro, _)]) = scene(4);
    let sent = read(&mut world, hero, SLOT);
    let called = soldiers(&world, uid);
    let kinds: Vec<_> = world
        .companions_of(uid)
        .map(|(_, c)| (c.kind, c.ref_id))
        .collect();
    assert_eq!(kinds, [(CosKind::Fellow, CHINESE + 19); 3]);
    assert!(called.iter().all(|(_, hp)| *hp == LEVEL_20_HP));
    let told = opcodes(&sent);
    assert_eq!(told.iter().filter(|opcode| **opcode == 0x30C8).count(), 3);
    assert_eq!(told[..2], [0xB04C, 0x305C]);
    let bag = &world.player(uid).unwrap().character.bag;
    assert_eq!(
        bag.iter().map(|item| item.count).collect::<Vec<_>>(),
        [1, 1]
    );

    let seen = record(&mut world, kiro, called[0].0);
    let SpawnKind::Cos {
        kind,
        owner_name,
        owner_bytes,
        owner_uid,
        ..
    } = seen.kind
    else {
        panic!("{seen:?} is no companion");
    };
    assert_eq!(kind, CosKind::Fellow);
    assert_eq!(owner_name.as_deref(), Some("OpenRoad"));
    assert_eq!(owner_bytes, Some((4, Some(0), Some(MODEL))));
    assert_eq!(owner_uid, Some(uid));
}

/// Hero's guild is of level 2, Ada has none, and the European scroll is for the other people.
#[test]
fn a_scroll_is_refused_to_who_is_no_master_of_a_guild_of_level_3_or_has_the_wrong_people() {
    let (mut world, [(hero, uid), (ada, _), _]) = scene(2);
    assert_eq!(read(&mut world, hero, SLOT), [refused(5)]);
    assert_eq!(read(&mut world, ada, SLOT), [refused(0x18CB)]);
    raise_to(&mut world, uid, 3);
    assert_eq!(read(&mut world, hero, EUROPEAN_SLOT), [refused(0x18D2)]);
    assert!(soldiers(&world, uid).is_empty());
    assert!(read(&mut world, hero, SLOT).len() > 1);
    assert_eq!(soldiers(&world, uid).len(), 1);
}

/// Neither while Hero changes its cape or its suit, nor while it wears the cape.
#[test]
fn no_soldier_comes_to_who_wears_a_cape_or_is_at_a_change() {
    let (mut world, [(hero, uid), ..]) = scene(3);
    outfit::begin(&mut world, uid, outfit::SUIT, |_, _| {});
    assert_eq!(read(&mut world, hero, SLOT), [refused(0x189D)]);
    outfit::break_off(&mut world, uid);
    let change = |world: &mut World, cape| {
        send(world, hero, CapeRequest { cape });
        assert_eq!(read(world, hero, SLOT), [refused(0x18AD)]);
        steps(world, 301);
    };
    change(&mut world, 1);
    assert_eq!(read(&mut world, hero, SLOT), [refused(0x18C8)]);
    change(&mut world, 0);
    assert!(read(&mut world, hero, SLOT).len() > 1);
    assert_eq!(soldiers(&world, uid).len(), 1);
}

/// While soldiers are out no more come, and for 20 minutes after the call none either.
#[test]
fn a_second_call_waits_until_the_soldiers_are_gone_and_the_time_after_the_first_is_over() {
    let (mut world, [(hero, uid), ..]) = scene(3);
    read(&mut world, hero, SLOT);
    assert_eq!(read(&mut world, hero, SLOT), [refused(0x18C9)]);
    send(&mut world, hero, MercenariesReleaseRequest);
    assert!(soldiers(&world, uid).is_empty());
    assert_eq!(read(&mut world, hero, SLOT), [refused(0x18BF)]);
    let lock = squad_mut(&mut world, uid).unwrap().locked_until;
    assert!(
        (unix_now() + 1190..=unix_now() + 1200).contains(&lock),
        "{lock}"
    );
    squad_mut(&mut world, uid).unwrap().locked_until = unix_now();
    read(&mut world, hero, SLOT);
    assert_eq!(soldiers(&world, uid).len(), 1);
}

/// The scroll says 20 minutes. The owner is told that they are gone, and whoever saw them.
#[test]
fn the_soldiers_go_when_their_time_is_over() {
    let (mut world, [(hero, uid), (_, _), (kiro, _)]) = scene(4);
    read(&mut world, hero, SLOT);
    let ends = squad_mut(&mut world, uid).unwrap().ends.unwrap();
    assert!(
        (unix_now() + 1190..=unix_now() + 1200).contains(&ends),
        "{ends}"
    );
    frames(&mut world, kiro);
    steps(&mut world, STEPS_PER_SECOND);
    assert_eq!(soldiers(&world, uid).len(), 3);
    squad_mut(&mut world, uid).unwrap().ends = Some(unix_now());
    steps(&mut world, STEPS_PER_SECOND);
    assert!(soldiers(&world, uid).is_empty());
    let told = opcodes(&frames(&mut world, hero));
    assert_eq!(told.iter().filter(|opcode| **opcode == 0x30C9).count(), 3);
    let seen = opcodes(&frames(&mut world, kiro));
    assert_eq!(seen.iter().filter(|opcode| **opcode == 0x3016).count(), 3);
}

/// One falls and its body lies there for a while, the others stay.
#[test]
fn a_soldier_that_is_struck_dead_is_gone_for_its_owner_and_the_others_stay() {
    let (mut world, [(hero, uid), ..]) = scene(4);
    read(&mut world, hero, SLOT);
    let called = soldiers(&world, uid);
    world.companion_mut(called[0].0).unwrap().hp = 0;
    steps(&mut world, 1);
    let told = opcodes(&frames(&mut world, hero));
    assert_eq!(told.iter().filter(|opcode| **opcode == 0x30C9).count(), 1);
    steps(&mut world, 6 * STEPS_PER_SECOND);
    let left: Vec<u32> = soldiers(&world, uid)
        .iter()
        .map(|(soldier, _)| *soldier)
        .collect();
    assert_eq!(left, [called[1].0, called[2].0]);
}

/// Hero leaves for another place and for the night, and the soldiers that live come along with
/// what they have left.
#[test]
fn the_soldiers_come_along_through_a_teleport_and_a_logout() {
    let (mut world, [(hero, uid), ..]) = scene(4);
    read(&mut world, hero, SLOT);
    let called = soldiers(&world, uid);
    world.companion_mut(called[0].0).unwrap().hp = 123;
    world.companion_mut(called[1].0).unwrap().hp = 0;
    let uid = teleport(&mut world, hero, 400.0, 1419.0);
    let mut hp: Vec<u32> = soldiers(&world, uid).iter().map(|(_, hp)| *hp).collect();
    hp.sort_unstable();
    assert_eq!(hp, [123, LEVEL_20_HP]);
    let first = soldiers(&world, uid)[0].0;
    world.companion_mut(first).unwrap().hp = 7;

    world.disconnect(hero);
    assert_eq!(world.companions().count(), 0);
    let (_, uid) = enter(&mut world, "Hero");
    let mut hp: Vec<u32> = soldiers(&world, uid).iter().map(|(_, hp)| *hp).collect();
    hp.sort_unstable();
    assert_eq!(hp, [7, LEVEL_20_HP]);
}

/// All soldiers that are out have what the guild has given them, and lose it with it.
#[test]
fn the_abilities_that_the_guild_gives_count_for_the_soldiers_that_are_out() {
    let (mut world, [(hero, uid), ..]) = scene(4);
    let hp = |world: &World| -> Vec<u32> {
        let soldiers = soldiers(world, uid).into_iter();
        soldiers.map(|(_, hp)| hp).collect()
    };
    train_to(&mut world, uid, MERCENARY_HEALTH);
    read(&mut world, hero, SLOT);
    assert_eq!(hp(&world), [40_500; 3]);

    let soldier = soldiers(&world, uid)[0].0;
    let cases = [
        (0, [1.0, 0.0, 100.0, 100.0]),
        (MERCENARY_DEFENCE, [0.65, 0.0, 100.0, 100.0]),
        (MERCENARY_ATTACK | MERCENARY_HIT, [1.0, 35.0, 135.0, 135.0]),
    ];
    for (abilities, expected) in cases {
        train_to(&mut world, uid, abilities);
        let boosts = world.boosts(soldier);
        let [hit, parry] = [Value::Hit, Value::Parry].map(|value| boosts.on(value, 100.0));
        let bonus = boosts.on(Value::PhyDamage, 0.0);
        let values = [boosts.taken(false), bonus, hit, parry];
        assert_eq!(values, expected, "abilities {abilities}");
    }

    steps(&mut world, STEPS_PER_SECOND);
    assert_eq!(hp(&world), [LEVEL_20_HP; 3]);
}

/// The row of a Mangnyang 106 units from where Hero's soldier comes up and further from the
/// three characters, whom it does not see.
const FAR_MANGNYANG: &str = "1933\t25000\t1095.0\t0.0\t1419.0\r\n";

/// The data of [`refdata`] where the monsters go of themselves for whom they see within 100
/// units.
fn hunting(monsters: &str) -> RefData {
    let mut refdata = refdata(monsters);
    for nest in &mut refdata.nests {
        nest.tactics.sight = 100.0;
        nest.tactics.aggressive = true;
    }
    refdata
}

/// The Mangnyang goes for who it sees of itself, but takes no soldier for a foe: it is no
/// more roused by the hits of one, which go on for as long as it lives.
#[test]
fn a_soldier_fights_the_monster_in_its_sight_which_leaves_it_alone() {
    let (mut world, [(hero, uid), ..]) = scene_in(hunting(FAR_MANGNYANG), 3);
    let mob = world.monsters().next().expect("the Mangnyang is there").0;
    let monster = world.monster_mut(mob).unwrap();
    (monster.hp, monster.rest_until) = (10_000, u64::MAX);
    steps(&mut world, 10 * STEPS_PER_SECOND);
    read(&mut world, hero, SLOT);
    let soldier = soldiers(&world, uid)[0].0;
    steps(&mut world, STEPS_PER_SECOND + 1);
    assert_eq!(world.companion(soldier).unwrap().task, Task::Fights(mob));
    steps(&mut world, 30 * STEPS_PER_SECOND);
    assert!(world.monster(mob).unwrap().hp < 10_000);
    assert_eq!(world.companion(soldier).unwrap().hp, LEVEL_20_HP);
}

/// A robber is for who wears the suit of the other side alone, and Hero wears none.
#[test]
fn a_soldier_leaves_alone_what_its_owner_may_not_strike() {
    let mut refdata = refdata("");
    add_robbers(&mut refdata);
    let (mut world, [(hero, uid), ..]) = scene_in(refdata, 3);
    read(&mut world, hero, SLOT);
    let soldier = soldiers(&world, uid)[0].0;
    let at = world.companion(soldier).unwrap().position;
    let robber = world.place_monster(THIEF, at).unwrap();
    let hp = world.monster(robber).unwrap().hp;
    steps(&mut world, 10 * STEPS_PER_SECOND);
    assert_eq!(world.companion(soldier).unwrap().task, Task::Follows);
    assert_eq!(world.monster(robber).unwrap().hp, hp);
}

/// What a master called outlives the server: its soldiers come up again where it enters, as
/// hurt as they were, and no more may be called before the 20 minutes are over.
#[test]
fn the_soldiers_and_the_lock_outlive_a_restart_of_the_server() {
    let (mut world, [(hero, uid), ..]) = scene(4);
    read(&mut world, hero, SLOT);
    let first = soldiers(&world, uid)[0].0;
    world.companion_mut(first).unwrap().hp = 123;
    world.disconnect(hero);
    let mut world = on_store(world.take_store(), refdata(""), |_| {});
    let (hero, uid) = enter(&mut world, "Hero");
    let sent = frames(&mut world, hero);
    let (_, lock) = sent.iter().find(|frame| frame.0 == 0x320C).unwrap();
    assert_eq!(lock[..2], [2, 4]);
    let left = u32::from_le_bytes(lock[2..].try_into().unwrap());
    assert!((1_190..=1_200).contains(&left), "{left}");
    let mut hp: Vec<u32> = soldiers(&world, uid).iter().map(|(_, hp)| *hp).collect();
    hp.sort_unstable();
    assert_eq!(hp, [123, LEVEL_20_HP, LEVEL_20_HP]);
    send(&mut world, hero, MercenariesReleaseRequest);
    assert_eq!(read(&mut world, hero, SLOT), [refused(0x18BF)]);
}

/// Its soldiers are its own, so a master that called them hands its guild over no sooner than
/// the lock on calling more is over.
#[test]
fn a_master_does_not_hand_its_guild_over_while_the_lock_holds() {
    let (mut world, [(hero, _), ..]) = scene(3);
    let general = npc(&world, 2021);
    let hand_over = |world: &mut World| {
        let request = GuildMasterTransferRequest {
            npc_unique_id: general,
            member_id: 99,
        };
        send(world, hero, request);
        frames(world, hero)
    };
    let locked = [(0xB103, vec![2, 0x55, 0x4C])];
    assert_ne!(hand_over(&mut world), locked);
    read(&mut world, hero, SLOT);
    assert_eq!(hand_over(&mut world), locked);
}
