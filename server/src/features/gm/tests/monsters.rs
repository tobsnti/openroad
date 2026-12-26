//! The monsters and the items of a game master, in-process.

use packets::agent::entity_spawn::{parse_single_spawn, SingleTail};
use packets::agent::ingame::{GmCommand, GmReport, NoticeUpdate};

use super::super::monsters::granted;
use super::{raise, told};
use crate::features::testing::fight::arena;
use crate::features::testing::{character, frames, of, row, send, shard, wire};
use crate::placed::Dropped;
use crate::store::Item;
use crate::world::{SessionId, World};

/// Of the [`arena`]: an ordinary monster of 54 HP, a unique one, and a sword.
const MANGNYANG: u32 = 1933;
const TIGER: u32 = 1954;
const SWORD: u32 = 3632;
/// An elite monster whose row has 100 HP, a potion that stacks to 50, and gold.
const ELITE: u32 = 9;
const POTION: u32 = 4;
const GOLD: u32 = 1;

/// Op, whose account has level 6, and Hero, who sees it; their sessions and
/// uids.
fn two() -> (World, [(SessionId, u32); 2]) {
    let mut refdata = arena("");
    let elite = [(1, "9"), (9, "1"), (10, "2"), (11, "1"), (12, "1")];
    let elite = [&elite[..], &[(15, "6"), (59, "100")]].concat();
    refdata.add_characters(&row(105, &elite)).unwrap();
    let potion = [(1, "4"), (9, "3"), (10, "3"), (11, "1"), (12, "1")];
    let potion = [&potion[..], &[(57, "50")]].concat();
    let gold = [(1, "1"), (2, "ITEM_ETC_GOLD_01"), (9, "3"), (10, "3")];
    let items = [row(160, &potion), row(160, &gold)].join("\n");
    refdata.add_items(&items).unwrap();
    let hero = character("Hero", 1000.0, 1450.0);
    let cast = vec![character("Op", 969.0, 1419.0), hero];
    let (mut world, cast) = shard(refdata, |_| {}, cast);
    raise(&mut world, cast[0].1, 6);
    (world, [cast[0], cast[1]])
}

fn load(ref_id: u32, count: u8, rarity: u8) -> GmCommand {
    GmCommand::LoadMonster {
        ref_id,
        count,
        rarity,
    }
}

/// The vSRO server showed as many as asked and answered once, 333 of 333 times
/// [V capture, peer vSRO].
#[test]
fn a_game_master_calls_monsters() {
    let (mut world, [(op, uid), _]) = two();
    let at = world.player(uid).unwrap().character.position;
    send(&mut world, op, load(MANGNYANG, 3, 0));
    let seen = frames(&mut world, op);
    let seen: Vec<u16> = seen.iter().map(|frame| frame.0).collect();
    assert_eq!(seen, [0x3015, 0x3015, 0x3015, 0xB010]);
    for (_, mob) in world.monsters() {
        let there = mob.position;
        assert_eq!((there.region, there.x, there.z), (at.region, at.x, at.z));
        assert_eq!((mob.hp, mob.data.rarity), (54, 0));
    }
    for (count, more) in [(0, 1), (255, 250)] {
        let before = world.monsters().count();
        assert!(told(&mut world, op, load(MANGNYANG, count, 0)).is_ok());
        assert_eq!(world.monsters().count() - before, more);
    }
    for no_monster in [POTION, 777] {
        assert_eq!(told(&mut world, op, load(no_monster, 1, 0)), Err(6));
    }
}

#[test]
fn a_called_monster_has_the_rarity_asked_for() {
    let (mut world, [(op, _), _]) = two();
    let asked = [
        (MANGNYANG, 1, (108, 1)),
        (MANGNYANG, 0x14, (54 * 20, 4)),
        (ELITE, 0, (100, 0)),
        (ELITE, 5, (400, 6)),
        (TIGER, 0x11, (598_720, 3)),
    ];
    for (ref_id, rarity, came) in asked {
        assert!(told(&mut world, op, load(ref_id, 1, rarity)).is_ok());
        let (_, mob) = world.monsters().max_by_key(|(uid, _)| *uid).unwrap();
        assert_eq!((mob.hp, mob.data.rarity), came);
    }
    assert_eq!([granted(0x12, 8), granted(0x12, 1)], [8, 1]);
}

/// Everybody hears that a unique monster came up (`admin6`, 2026-08-20
/// 16:43:27), and not that a game master killed it.
#[test]
fn a_game_master_calls_monsters_to_kill_them() {
    let (mut world, [(op, uid), (hero, _)]) = two();
    let zoe = |ref_id| GmCommand::Zoe { ref_id, count: 2 };
    assert_eq!(told(&mut world, op, zoe(POTION)), Err(12));
    assert_eq!(told(&mut world, op, zoe(TIGER)), Ok(GmReport::default()));
    let seen = frames(&mut world, hero);
    for (mob, monster) in world.monsters() {
        assert_eq!((monster.hp, &monster.hurt_by), (0, &vec![(uid, 598_720)]));
        assert!(seen.contains(&(0x30BF, of(mob, &[0, 2]))));
    }
    let notices = seen.into_iter().filter(|frame| frame.0 == 0x300C);
    let came = wire(NoticeUpdate::UniqueAppeared { ref_id: TIGER });
    assert_eq!(notices.collect::<Vec<_>>(), [came.clone(), came]);
}

/// Silently killed it is nobody's, whoever hurt it before.
#[test]
fn a_game_master_kills_a_monster() {
    let (mut world, [(op, uid), (_, hero)]) = two();
    let kill = |unique_id, silent| GmCommand::MobKill { unique_id, silent };
    for (silent, by) in [(0, vec![(hero, 5), (uid, 54)]), (1, vec![(0, 54)])] {
        let at = world.player(uid).unwrap().character.position;
        let mob = world.place_monster(MANGNYANG, at).unwrap();
        world.monster_mut(mob).unwrap().hurt(hero, 5);
        assert!(told(&mut world, op, kill(mob, silent)).is_ok());
        assert_eq!(world.monster(mob).unwrap().hurt_by, by);
        assert_eq!(told(&mut world, op, kill(mob, silent)), Err(20), "dead");
    }
    assert_eq!(told(&mut world, op, kill(hero, 0)), Err(20));
}

/// It is shown as the vSRO server showed four of them [V capture, peer vSRO].
#[test]
fn a_game_master_makes_items() {
    let (mut world, [(op, uid), (hero, _)]) = two();
    let make = |ref_id, value| GmCommand::MakeItem { ref_id, value };
    let sword = |plus| {
        let sword = Item::one(0, SWORD);
        Dropped::Item(Item { plus, ..sword })
    };
    let potions = |count| Dropped::Item(Item::new(0, POTION, count));
    let gold = Dropped::Gold {
        ref_id: GOLD,
        amount: 200,
    };
    let made = [
        (make(SWORD, 5), sword(5)),
        (make(SWORD, 200), sword(12)),
        (make(POTION, 0), potions(1)),
        (make(POTION, 20), potions(20)),
        (make(POTION, 200), potions(50)),
        (make(GOLD, 200), gold),
    ];
    let at = world.player(uid).unwrap().character.position;
    for (command, what) in made {
        frames(&mut world, hero);
        assert!(told(&mut world, op, command).is_ok());
        let (_, item) = world.ground_items().max_by_key(|(uid, _)| *uid).unwrap();
        assert_eq!((item.what, item.owner), (what, None));
        assert_eq!((item.position.x, item.position.z), (at.x, at.z));
        let seen = frames(&mut world, hero);
        let (_, record) = seen.iter().find(|frame| frame.0 == 0x3015).unwrap();
        let tables = world.refdata().spawn_tables();
        let from = SingleTail::Item {
            source: 5,
            dropper: Some(0),
        };
        assert_eq!(parse_single_spawn(record, &tables).unwrap().1, from);
    }
    assert_eq!(told(&mut world, op, make(777, 1)), Err(7));
}
