//! The storage of a guild: who has it open, and what goes in and out.

use std::collections::BTreeSet;

use packets::agent::guild::{
    GuildLeaveRequest, GuildPermissionChange, GuildPermissionUpdateRequest,
};
use packets::agent::guild_storage::{
    GuildStorageCloseRequest, GuildStorageListRequest, GuildStorageOpenRequest,
    GUILD_PERMISSION_STORAGE,
};
use packets::agent::inventory::{
    GuildStorageGoldPutRequest, GuildStorageGoldTakeRequest, GuildStorageMoveRequest,
    GuildStoragePutRequest, GuildStorageTakeRequest, InventoryOperationRequest,
    StorageGoldPutRequest, StorageGoldTakeRequest, StorageMoveRequest, StoragePutRequest,
    StorageTakeRequest,
};
use packets::agent::prelude::TalkRequest;
use packets::Packet;

use super::*;
use crate::blue::tests::blue;
use crate::features::testing::{enter, frames, item_log_of, teleport};
use crate::persist::rows::Value;
use crate::persist::tables::{read_items, GUILD_STORAGE};
use crate::store::Item;

/// A herb of which a slot holds 50 and that has a KeepingFee of 3, and a sword
/// without one.
const HERB: u32 = 5;
const SWORD: u32 = 107;
/// Only an account may store it, it may not change hands, it is for a quest.
const NOT_STORED: [u32; 3] = [200, 201, 202];

pub(super) fn add_items(refdata: &mut RefData) {
    let [of_accounts, bound, for_quest] = NOT_STORED;
    for (id, kind, most, trade, stored, fee) in [
        (HERB, [3, 6], 50, 1, 0x40, 3),
        (SWORD, [1, 6], 1, 1, 0xC0, 0),
        (of_accounts, [1, 6], 1, 1, 0x80, 0),
        (bound, [1, 6], 1, 0, 0xC0, 0),
        (for_quest, [3, 9], 1, 1, 0xC0, 0),
    ] {
        let mut row = vec![0; 161];
        (row[1], row[9], row[10], row[11], row[12]) = (id, 3, kind[0], kind[1], 2);
        (row[16], row[19], row[30], row[57]) = (trade, stored, fee, most);
        let row: Vec<String> = row.iter().map(u32::to_string).collect();
        refdata.add_items(&row.join("\t")).unwrap();
    }
}

const HERO: usize = 0;
const KIRO: usize = 1;
const RIN: usize = 2;

type Frames = Vec<(u16, Vec<u8>)>;

struct Scene {
    world: World,
    /// Hero, Kiro and Rin.
    cast: [(SessionId, u32); 3],
    npc: u32,
}

impl Scene {
    /// [`two`] with a storage of 30 slots, for which Kiro has the right. Hero
    /// has 100000 gold and carries `bag`, Kiro has 600000. All have the general
    /// selected.
    fn new(bag: Vec<Item>) -> Self {
        let (mut world, cast, npc) = two();
        world.act(|world| {
            let guild = roster::guild_mut(world, 1);
            guild.level = 2;
            guild.members[KIRO].permissions = GUILD_PERMISSION_STORAGE;
            let hero = world.player_mut(cast[HERO].1).unwrap();
            hero.character.bag = bag;
        });
        for (session, _) in cast {
            select(&mut world, session, npc);
        }
        Self { world, cast, npc }
    }

    /// What the client of `who` is sent for `request`.
    fn ask(&mut self, who: usize, request: impl Into<Packet>) -> Frames {
        let session = self.cast[who].0;
        frames(&mut self.world, session);
        send(&mut self.world, session, request);
        frames(&mut self.world, session)
    }

    fn open(&mut self, who: usize) -> Frames {
        let npc_unique_id = self.npc;
        self.ask(who, GuildStorageOpenRequest { npc_unique_id })
    }

    fn list(&mut self, who: usize) -> Frames {
        let npc_unique_id = self.npc;
        self.ask(who, GuildStorageListRequest { npc_unique_id })
    }

    fn close(&mut self, who: usize) -> Frames {
        let npc_unique_id = self.npc;
        self.ask(who, GuildStorageCloseRequest { npc_unique_id })
    }

    /// All that the client of `who` asks for until its window shows the storage.
    fn opened(&mut self, who: usize) {
        let unique_id = self.npc;
        let talk = TalkRequest {
            unique_id,
            talk_flag: 15,
        };
        self.ask(who, talk);
        self.open(who);
        self.list(who);
    }

    fn put(&mut self, who: usize, source: u8, target: u8) -> Frames {
        let request = GuildStoragePutRequest(StoragePutRequest {
            source,
            target,
            npc_unique_id: self.npc,
        });
        self.ask(
            who,
            InventoryOperationRequest::InventoryToGuildStorage(request),
        )
    }

    fn take(&mut self, who: usize, source: u8, target: u8) -> Frames {
        let request = GuildStorageTakeRequest(StorageTakeRequest {
            source,
            target,
            npc_unique_id: self.npc,
        });
        self.ask(
            who,
            InventoryOperationRequest::GuildStorageToInventory(request),
        )
    }

    fn shift(&mut self, who: usize, source: u8, target: u8, amount: u16) -> Frames {
        let request = GuildStorageMoveRequest(StorageMoveRequest {
            source,
            target,
            amount,
            npc_unique_id: self.npc,
        });
        self.ask(
            who,
            InventoryOperationRequest::GuildStorageToGuildStorage(request),
        )
    }

    fn put_gold(&mut self, who: usize, amount: u64) -> Frames {
        let request = GuildStorageGoldPutRequest(StorageGoldPutRequest { amount });
        self.ask(
            who,
            InventoryOperationRequest::InventoryGoldToGuildStorage(request),
        )
    }

    fn take_gold(&mut self, who: usize, amount: u64) -> Frames {
        let request = GuildStorageGoldTakeRequest(StorageGoldTakeRequest { amount });
        self.ask(
            who,
            InventoryOperationRequest::GuildStorageGoldToInventory(request),
        )
    }

    fn bag(&self, who: usize) -> Vec<Item> {
        let who = self.world.player(self.cast[who].1).unwrap();
        by_slot(&who.character.bag)
    }

    fn stored(&self) -> Vec<Item> {
        by_slot(&roster::guild(&self.world, 1).storage.items)
    }

    /// The gold of Hero, Kiro and the storage.
    fn gold(&self) -> u64 {
        let of = |who: usize| self.world.player(self.cast[who].1).unwrap().character.gold;
        of(HERO) + of(KIRO) + roster::guild(&self.world, 1).storage.gold
    }

    /// `who` is in the game again and has the general selected.
    fn enter(&mut self, who: usize) {
        self.cast[who] = enter(&mut self.world, ["Hero", "Kiro", "Rin"][who]);
        select(&mut self.world, self.cast[who].0, self.npc);
    }
}

fn by_slot(items: &[Item]) -> Vec<Item> {
    let mut items = items.to_vec();
    items.sort_by_key(|item| item.slot);
    items
}

fn refused(code: u16) -> Frames {
    vec![(0xB034, refusal(code))]
}

#[test]
fn one_member_at_a_time_has_it_open() {
    let mut scene = Scene::new(vec![]);
    let no = |code| vec![(0xB250, refusal(code))];
    let set_level = |scene: &mut Scene, level| roster::guild_mut(&mut scene.world, 1).level = level;
    assert_eq!(scene.open(RIN), no(0x4C0D));
    set_level(&mut scene, 1);
    assert_eq!(scene.open(HERO), no(0x4C4A));
    set_level(&mut scene, 2);
    assert_eq!(scene.open(HERO), [(0xB250, vec![1])]);
    assert_eq!(scene.open(HERO), no(0x4C47));
    let by_hero = [refusal(0x4C48), text("Hero")].concat();
    assert_eq!(scene.open(KIRO), [(0xB250, by_hero)]);
    roster::guild_mut(&mut scene.world, 1).members[KIRO].permissions = 0;
    assert_eq!(scene.open(KIRO), no(0x4C1E));
    scene.npc = 0;
    assert_eq!(scene.open(HERO), no(3));
}

#[test]
fn what_lies_there_is_sent_once() {
    let mut scene = Scene::new(vec![Item::new(13, HERB, 10)]);
    assert_eq!(scene.list(HERO), [(0xB252, refusal(0x4C49))]);
    scene.opened(HERO);
    scene.put(HERO, 13, 3);
    scene.put_gold(HERO, 70);
    assert_eq!(scene.list(HERO), []);
    scene.close(HERO);
    scene.open(KIRO);
    let [begin, items, end] = &scene.list(KIRO)[..] else {
        panic!("three frames");
    };
    assert_eq!(*begin, (0x3253, 70u64.to_le_bytes().to_vec()));
    assert_eq!((items.0, &items.1[..3]), (0x3255, &[30, 1, 3][..]));
    assert_eq!(*end, (0x3254, vec![]));
}

/// A teleport does not close it, and Hero closes it from where he is then.
#[test]
fn who_closes_it_makes_way() {
    let mut scene = Scene::new(vec![]);
    scene.opened(HERO);
    scene.cast[HERO].1 = teleport(&mut scene.world, scene.cast[HERO].0, 300.0, 1419.0);
    assert_eq!(scene.open(KIRO)[0].1[..3], refusal(0x4C48));
    assert_eq!(scene.close(HERO), [(0xB251, vec![1])]);
    assert_eq!(scene.close(HERO), [(0xB251, refusal(3))]);
    assert_eq!(scene.close(KIRO), [(0xB250, refusal(0x4C49))]);
    assert_eq!(scene.close(RIN), [(0xB251, refusal(0x4C0D))]);
    assert_eq!(scene.open(KIRO), [(0xB250, vec![1])]);
}

#[test]
fn who_logs_out_makes_way() {
    let mut scene = Scene::new(vec![]);
    scene.opened(HERO);
    scene.world.disconnect(scene.cast[HERO].0);
    assert_eq!(scene.open(KIRO), [(0xB250, vec![1])]);
}

/// While Kiro has it open the guild stays, and he stays in it with the right.
#[test]
fn an_open_storage_keeps_the_guild_and_the_member() {
    let mut scene = Scene::new(vec![]);
    let npc_unique_id = scene.npc;
    let rights = |permissions| GuildPermissionUpdateRequest {
        changes: vec![GuildPermissionChange {
            member_id: 2,
            permissions,
        }],
    };
    let disband = GuildDisbandRequest { npc_unique_id };
    let expel = GuildKickRequest {
        member_name: "Kiro".to_owned(),
    };
    scene.opened(KIRO);
    assert_eq!(scene.ask(HERO, disband), [(0xB0F1, refusal(0x4C48))]);
    assert_eq!(scene.ask(HERO, expel), [(0xB0F4, refusal(0x4C48))]);
    assert_eq!(scene.ask(HERO, rights(1)), [(0xB104, refusal(0x4C4C))]);
    let leave = GuildLeaveRequest { npc_unique_id };
    assert_eq!(scene.ask(KIRO, leave.clone()), [(0xB0F2, refusal(0x4C48))]);
    scene.close(KIRO);
    let taken = scene.ask(HERO, rights(1));
    assert!(taken.contains(&(0xB104, vec![1])));
    let left = scene.ask(KIRO, leave);
    assert!(left.contains(&(0xB0F2, vec![1])));
}

/// Ten herbs go in for half of 30 gold, and a sword for the least fee. Another
/// member takes the herbs out, the same ones.
#[test]
fn what_one_puts_in_another_takes_out() {
    let sword = Item {
        variance: 5,
        ..blue(14, SWORD, &[(11, 3)])
    };
    let mut scene = Scene::new(vec![Item::new(13, HERB, 10), sword]);
    let [herbs, sword] = scene.bag(HERO)[..] else {
        panic!("two items");
    };
    scene.opened(HERO);
    assert_eq!(scene.put(HERO, 13, 30), refused(3), "it has 30 slots");
    let put = |source, slot| (0xB034, vec![1, 30, source, slot]);
    assert_eq!(scene.put(HERO, 13, 29), [gold(99_985), put(13, 29)]);
    assert_eq!(scene.put(HERO, 14, 29), [gold(99_984), put(14, 0)]);
    scene.close(HERO);
    assert_eq!(scene.take(HERO, 29, 13), refused(3), "it is closed");
    scene.opened(KIRO);
    let moved = (0xB034, vec![1, 29, 0, 5, 1, 0]);
    assert_eq!(scene.shift(KIRO, 0, 5, 1), [moved]);
    assert_eq!(scene.take(KIRO, 29, 13), [(0xB034, vec![1, 31, 29, 13])]);
    assert_eq!(scene.bag(HERO), []);
    assert_eq!(scene.bag(KIRO), [herbs]);
    assert_eq!(scene.stored(), [Item { slot: 5, ..sword }]);
}

/// Kiro has it open too soon: his client was not sent what lies there.
#[test]
fn what_does_not_go_in() {
    let bag = (13..).zip(NOT_STORED);
    let mut scene = Scene::new(bag.map(|(slot, id)| Item::one(slot, id)).collect());
    scene.open(HERO);
    assert_eq!(scene.put(HERO, 13, 0), refused(3), "it was not sent yet");
    scene.list(HERO);
    for slot in 13..16 {
        assert_eq!(scene.put(HERO, slot, 0), refused(0x1843), "{slot}");
    }
}

#[test]
fn gold_goes_in_and_out() {
    let mut scene = Scene::new(vec![]);
    let done = |kind, amount: u64| (0xB034, [&[1, kind][..], &amount.to_le_bytes()].concat());
    scene.open(HERO);
    scene.list(HERO);
    assert_eq!(scene.put_gold(HERO, 1), refused(0x1834), "no menu is open");
    scene.opened(HERO);
    assert_eq!(scene.put_gold(HERO, 100_001), refused(0x180F));
    assert_eq!(scene.put_gold(HERO, 400), [gold(99_600), done(32, 400)]);
    assert_eq!(scene.take_gold(HERO, 401), refused(0x180F));
    assert_eq!(scene.take_gold(HERO, 150), [gold(99_750), done(33, 150)]);
    assert_eq!(roster::guild(&scene.world, 1).storage.gold, 250);
}

/// The item log has which member it was, and the guild. A move inside the storage
/// has no line.
#[test]
fn what_goes_in_and_out_is_in_the_item_log() {
    let mut scene = Scene::new(vec![Item::new(13, HERB, 10)]);
    scene.opened(HERO);
    scene.put(HERO, 13, 0);
    scene.shift(HERO, 0, 5, 10);
    scene.put_gold(HERO, 400);
    scene.close(HERO);
    scene.opened(KIRO);
    scene.take_gold(KIRO, 150);
    scene.take(KIRO, 5, 13);
    let id = |who: usize| {
        let player = scene.world.player(scene.cast[who].1).unwrap();
        u64::from(player.character.id)
    };
    let (hero, kiro) = (id(HERO), id(KIRO));
    let herbs = scene.bag(KIRO)[0].serial;
    let lines = [
        [254, hero, 0, herbs, HERB.into(), 10],
        [29, hero, 0, 0, 0, 400],
        [39, kiro, 0, 0, 0, 150],
        [255, kiro, 0, herbs, HERB.into(), 10],
    ];
    let lines = lines.map(|line: [u64; 6]| line.map(Value::from).to_vec());
    assert_eq!(item_log_of(scene.world, 1), lines);
}

/// What lies in the storage goes with the guild: the store has no row of it.
#[test]
fn it_ends_with_the_guild() {
    let mut scene = Scene::new(vec![Item::new(13, HERB, 10)]);
    scene.opened(HERO);
    scene.put(HERO, 13, 0);
    scene.close(HERO);
    disband(&mut scene.world, scene.cast[HERO].0, scene.npc);
    let store = scene.world.take_store();
    assert_eq!(read_items(&*store, (GUILD_STORAGE, 1)), Ok(vec![]));
}

/// Hero and Kiro do with the storage whatever they like, log out at times, and
/// at times the server ends. Only the fees go. The item log alone tells what lies
/// there in the end.
#[test]
fn nothing_is_lost_and_nothing_is_there_twice() {
    let item = |slot| match slot % 2 {
        0 => Item::one(slot, SWORD),
        _ => Item::new(slot, HERB, 20),
    };
    let mut scene = Scene::new((13..23).map(item).collect());
    let mut last = 7_u32;
    let mut pick = |below: u32| {
        last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (last >> 16) % below
    };
    let (mut gold, mut went_in, mut came_out) = (scene.gold(), 0, 0);
    for step in 0..3_000 {
        let who = pick(2) as usize;
        let (stored, carried) = (pick(10) as u8, 13 + pick(12) as u8);
        match pick(20) {
            0..=3 => scene.opened(who),
            4 => drop(scene.close(who)),
            5 => {
                scene.world.disconnect(scene.cast[who].0);
                scene.enter(who);
            }
            6 => {
                let before = (scene.bag(HERO), scene.bag(KIRO), scene.stored());
                scene.world = restart(scene.world);
                scene.npc = general(&scene.world);
                scene.enter(HERO);
                scene.enter(KIRO);
                let after = (scene.bag(HERO), scene.bag(KIRO), scene.stored());
                assert_eq!(after, before, "step {step}");
            }
            7..=11 => {
                let mut bag = scene.bag(who).into_iter();
                let item = bag.find(|item| item.slot == carried);
                if let [_, (0xB034, _)] = scene.put(who, carried, stored)[..] {
                    let item = item.expect("it went in");
                    let fee = if item.ref_id == HERB { 3 } else { 0 };
                    gold -= (u64::from(item.count) * fee / 2).max(1);
                    went_in += 1;
                }
            }
            12..=16 => {
                let answer = scene.take(who, stored, carried);
                came_out += usize::from(answer[0].1[0] == 1);
            }
            17 => drop(scene.shift(who, stored, pick(10) as u8, pick(25) as u16)),
            18 => drop(scene.put_gold(who, pick(5_000).into())),
            _ => drop(scene.take_gold(who, pick(5_000).into())),
        }
        let items = [scene.bag(HERO), scene.bag(KIRO), scene.stored()].concat();
        let count = |ref_id| {
            let those = items.iter().filter(|item| item.ref_id == ref_id);
            those.map(|item| u32::from(item.count)).sum::<u32>()
        };
        assert_eq!((count(HERB), count(SWORD)), (100, 5), "step {step}");
        let serials: BTreeSet<u64> = items.iter().map(|item| item.serial).collect();
        assert_eq!(serials.len(), items.len(), "step {step}");
        assert_eq!(scene.gold(), gold, "step {step}");
    }
    assert!(went_in > 50 && came_out > 50, "{went_in}, {came_out}");

    let storage = roster::guild(&scene.world, 1).storage.clone();
    let count = |ref_id| {
        let those = storage.items.iter().filter(|item| item.ref_id == ref_id);
        those.map(|item| u64::from(item.count)).sum::<u64>()
    };
    let there = [storage.gold, count(HERB), count(SWORD)].map(|n| n as i64);
    let log = item_log_of(scene.world, 1);
    let told = [0, HERB, SWORD].map(|ref_id| {
        let lines = log.iter().filter(|line| line[4] == Value::from(ref_id));
        let moved = lines.map(|line| match line[..] {
            [Value::Int(29 | 254), .., Value::Int(amount)] => amount,
            [Value::Int(39 | 255), .., Value::Int(amount)] => -amount,
            _ => panic!("{line:?}"),
        });
        moved.sum::<i64>()
    });
    assert_eq!(told, there);
}
