//! Who may go into a copy of a world, and how long it waits for the next one.

use packets::agent::cape::CapeRequest;

use super::super::copies::{close, open};
use super::super::entry::{may_enter, Visit, Visits};
use super::copies::go_in;
use crate::clock::unix_now;
use crate::features::testing::client::erase;
use crate::features::testing::transport::{add_suits, add_transport, transport_is_out, SUITS};
use crate::features::testing::{
    arrive, character, enter, frames, on_store, send, shard, steps, teleport, HORSE,
};
use crate::gameworld::{Entry, GameWorld, Lock};
use crate::layer::Layer;
use crate::mount::Mount;
use crate::outfit::SUIT_SLOT;
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// Worlds 63 and 64 are of one group and let in whom `entry` does. Each has one copy, for one
/// character.
fn worlds(entry: Entry) -> RefData {
    let lock = Lock {
        group: 1,
        seconds: 5 * 60 * 60,
    };
    let part = GameWorld {
        copies: 1,
        players: 1,
        start: Some(hero().position),
        entry,
        lock: Some(lock),
        ..GameWorld::default()
    };
    let mut refdata = RefData::default();
    refdata.worlds.insert(63, part.clone());
    refdata.worlds.insert(64, part);
    refdata
}

fn hero() -> Character {
    character("Hero", 969.0, 1419.0)
}

/// What the server has of him.
fn his(world: &mut World, uid: u32) -> &mut Character {
    &mut world.player_mut(uid).unwrap().character
}

fn entered(refdata: RefData) -> (World, SessionId, u32) {
    let (world, cast) = shard(refdata, |_| {}, vec![hero()]);
    let (session, uid) = cast[0];
    (world, session, uid)
}

/// Opens the copies of worlds 63 and 64 for an hour.
fn both(world: &mut World) -> [Layer; 2] {
    const HOUR: u32 = 60 * 60 * 1000;
    [63, 64].map(|of| open(world, of, HOUR, HOUR).expect("none is open yet"))
}

/// Hero's last visit to one of these worlds.
fn visit(world: &mut World, uid: u32) -> &mut Visit {
    let id = his(world, uid).id;
    let visits = &mut world.state_mut::<Visits>().0;
    visits.get_mut((id, 1)).expect("he was there")
}

/// For how many seconds Hero waits, as his client was told since the last call (0x320C).
/// Witness: `[F OpenVSRO, e404152d5]` alone; no capture.
fn told(world: &mut World, session: SessionId) -> Option<i32> {
    let sent = frames(world, session);
    let (_, body) = sent.iter().find(|(opcode, _)| *opcode == 0x320C)?;
    assert_eq!(body[..5], [12, 1, 0, 0, 0], "the worlds of group 1");
    Some(i32::from_le_bytes(body[5..].try_into().unwrap()))
}

/// All of it is in Hero's way at first, and then less and less.
#[test]
fn what_is_in_the_way_is_told_in_the_originals_order() {
    let entry = Entry {
        least_level: 35,
        most_level: Some(50),
        no_suit: true,
        no_mount: true,
        no_transport: true,
        no_cape: true,
        ..Entry::default()
    };
    let mut refdata = worlds(entry);
    refdata.worlds.get_mut(&64).unwrap().players = 0;
    add_suits(&mut refdata);
    let (mut world, s, uid) = entered(refdata);
    let [copy, full] = both(&mut world);
    let change_cape = |world: &mut World, cape| {
        send(world, s, CapeRequest { cape });
        steps(world, 10 * STEPS_PER_SECOND);
    };
    change_cape(&mut world, 1);
    let horse = Mount {
        uid: world.next_uid(),
        ref_id: HORSE,
        hp: 983,
    };
    world.set_mount(uid, Some(horse));
    his(&mut world, uid).equipment = vec![Item::one(SUIT_SLOT, SUITS[0])];
    let id = his(&mut world, uid).id;
    let last = Visit {
        ends: unix_now() + 600,
        copy: None,
    };
    world.state_mut::<Visits>().0.insert((id, 1), last);

    assert_eq!(may_enter(&world, uid, Layer::SHARED), Ok(()));
    assert_eq!(may_enter(&world, uid, full), Err(0x1C25));
    let may = |world: &World| may_enter(world, uid, copy);
    assert_eq!(may(&world), Err(0x1C2B), "the suit");
    his(&mut world, uid).equipment.clear();
    for level in [34, 51] {
        his(&mut world, uid).level = level;
        assert_eq!(may(&world), Err(0x1C2C), "level {level}");
    }
    his(&mut world, uid).level = 50;
    assert_eq!(may(&world), Err(0x1C30));
    world.set_mount(uid, None);
    assert_eq!(may(&world), Err(0x1C2B), "the cape");
    change_cape(&mut world, 0);
    assert_eq!(may(&world), Err(0x1C32));
    visit(&mut world, uid).ends = unix_now();
    assert_eq!(may(&world), Ok(()));
    close(&mut world, copy);
    assert_eq!(may(&world), Err(3));
}

#[test]
fn a_transport_that_is_out_is_in_the_way() {
    let no_transport = Entry {
        no_transport: true,
        ..Entry::default()
    };
    let mut refdata = worlds(no_transport);
    add_transport(&mut refdata, "1");
    let (mut world, s, uid) = entered(refdata);
    let [copy, _] = both(&mut world);
    assert_eq!(may_enter(&world, uid, copy), Ok(()));
    transport_is_out(&mut world, (s, uid), vec![]);
    assert_eq!(may_enter(&world, uid, copy), Err(0x1C10));
}

/// Hero's connection breaks while he is in a copy. He comes back into the game where he went in
/// from, and may go in again.
#[test]
fn who_loses_the_connection_in_a_copy_may_go_back_in() {
    let (mut world, s, uid) = entered(worlds(Entry::default()));
    let before = his(&mut world, uid).position;
    let [copy, other] = both(&mut world);
    go_in(&mut world, uid, copy);
    arrive(&mut world, s);
    world.disconnect(s);
    let (_, uid) = enter(&mut world, "Hero");
    assert_eq!(his(&mut world, uid).position, before);
    assert_eq!(may_enter(&world, uid, copy), Ok(()));
    assert_eq!(may_enter(&world, uid, other), Err(0x1C32));
}

/// As long as a copy is open, who was in it may go back, and does not wait any longer for
/// that. The next copy has its number, but is another.
#[test]
fn who_was_in_a_copy_waits_five_hours_for_another() {
    let (mut world, s, uid) = entered(worlds(Entry::default()));
    let [copy, other] = both(&mut world);
    go_in(&mut world, uid, copy);
    arrive(&mut world, s);
    let left = told(&mut world, s).expect("the wait began");
    assert!((17_990..=18_000).contains(&left), "{left}");
    let uid = teleport(&mut world, s, 969.0, 1419.0);
    assert!(told(&mut world, s).is_some(), "outside too");
    assert_eq!(may_enter(&world, uid, copy), Ok(()));
    assert_eq!(may_enter(&world, uid, other), Err(0x1C32));

    visit(&mut world, uid).ends = unix_now() + 600;
    go_in(&mut world, uid, copy);
    arrive(&mut world, s);
    assert!(told(&mut world, s).unwrap() <= 600);
    let uid = teleport(&mut world, s, 969.0, 1419.0);
    close(&mut world, copy);
    steps(&mut world, STEPS_PER_SECOND);
    let next = open(&mut world, 63, 60_000, 60_000);
    assert_eq!(next, Some(copy));
    assert_eq!(may_enter(&world, uid, copy), Err(0x1C32));
    visit(&mut world, uid).ends = unix_now();
    assert_eq!(may_enter(&world, uid, copy), Ok(()));
}

/// The server ended while Hero was in a copy. Once he is erased, the store would refuse a row
/// that is left.
#[test]
fn the_wait_outlives_the_server() {
    let (mut world, s, uid) = entered(worlds(Entry::default()));
    let [copy, _] = both(&mut world);
    go_in(&mut world, uid, copy);
    arrive(&mut world, s);
    let refdata = worlds(Entry::default());
    let mut world = on_store(world.take_store(), refdata, |_| {});
    let (s, uid) = enter(&mut world, "Hero");
    assert!(told(&mut world, s).is_some());
    let [copy, _] = both(&mut world);
    assert_eq!(may_enter(&world, uid, copy), Err(0x1C32));
    erase(&mut world, s, uid);
}
