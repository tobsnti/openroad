//! The capes, as the clients of Ada, who asks for them, and of Bela beside her are
//! told of them.

use packets::agent::ingame::LogoutRequest;
use packets::agent::prelude::MovementRequest;

use super::super::testing::{
    arrive, character, depart, enter, frames, horse_row, of, own_record, record, send, shard,
    steps, teleport, HORSE, REGION,
};
use super::*;
use crate::features::combat::api::engage;
use crate::features::movement::api::mount;
use crate::refdata::RefData;
use crate::tick::STEPS_PER_SECOND;

const TEN_SECONDS: u64 = 10 * STEPS_PER_SECOND;

/// What both characters are busy with.
#[derive(Default)]
struct Occupation(u8);

fn world() -> (World, [(SessionId, u32); 2]) {
    let mut refdata = RefData::default();
    refdata.add_characters(&horse_row()).unwrap();
    let extra = |r: &mut Registrar| {
        r.state::<Occupation>();
        r.dimension("occupation", |world, _| world.state::<Occupation>().0);
    };
    let cast = ["Ada", "Bela"].map(|name| character(name, 969.0, 1419.0));
    let (world, entered) = shard(refdata, extra, cast.to_vec());
    (world, [entered[0], entered[1]])
}

/// The client of `session` asks for `cape`; what it is told.
fn ask(world: &mut World, session: SessionId, cape: u8) -> Vec<(u16, Vec<u8>)> {
    frames(world, session);
    send(world, session, CapeRequest { cape });
    frames(world, session)
}

fn begins(uid: u32) -> Vec<(u16, Vec<u8>)> {
    vec![(0x3041, of(uid, &[2, 1, 10]))]
}

fn worn(uid: u32, cape: u8) -> Vec<(u16, Vec<u8>)> {
    vec![(0xB516, [&[1], &of(uid, &[cape])[..]].concat())]
}

fn refused(code: u16) -> Vec<(u16, Vec<u8>)> {
    vec![(0xB516, [&[2], &code.to_le_bytes()[..]].concat())]
}

fn goal(x: i32) -> MovementRequest {
    let (region, y, z) = (REGION, 0, 1419);
    MovementRequest::ToLocation { region, x, y, z }
}

#[test]
fn a_cape_goes_on_and_off_in_ten_seconds() {
    let (mut world, [(ada, uid), (bela, _)]) = world();
    for cape in [1, 5, 0] {
        assert_eq!(ask(&mut world, ada, cape), begins(uid));
        assert_eq!(frames(&mut world, bela), begins(uid));
        steps(&mut world, TEN_SECONDS - 1);
        assert!(frames(&mut world, ada).is_empty());
        world.step();
        for client in [ada, bela] {
            assert_eq!(frames(&mut world, client), worn(uid, cape));
        }
    }
}

/// What was asked for says how it is refused, and not what is in the way.
#[test]
fn a_cape_is_refused_by_what_was_asked_for() {
    let (mut world, [(ada, uid), _]) = world();
    assert_eq!(ask(&mut world, ada, 0), refused(0x800A), "it has none");
    assert_eq!(
        ask(&mut world, ada, 6),
        refused(0x8006),
        "there is no sixth"
    );
    assert_eq!(ask(&mut world, ada, 1), begins(uid));
    assert_eq!(ask(&mut world, ada, 2), refused(0x8006), "it is at one");
    steps(&mut world, TEN_SECONDS);
    assert_eq!(ask(&mut world, ada, 1), refused(0x800A), "it has this one");
    world.act(|world| engage(world, uid));
    assert_eq!(ask(&mut world, ada, 2), refused(0x800A), "it fights");
    assert_eq!(ask(&mut world, ada, 0), refused(0x8008), "it fights");
}

/// In a fight nobody logs out in a cape (0x801) [F OpenVSRO, e404152d5].
#[test]
fn a_fight_in_a_cape_bars_the_logout() {
    let (mut world, [(ada, uid), (bela, other)]) = world();
    ask(&mut world, ada, 1);
    steps(&mut world, TEN_SECONDS);
    world.act(|world| {
        engage(world, uid);
        engage(world, other);
    });
    let answers = [ada, bela].map(|session| {
        frames(&mut world, session);
        send(&mut world, session, LogoutRequest { mode: 1 });
        frames(&mut world, session)
    });
    let [barred, leaves] = [vec![2, 1, 8], vec![1, 5, 1]].map(|body| vec![(0xB005, body)]);
    assert_eq!(answers, [barred, leaves]);
}

#[test]
fn who_trades_walks_or_rides_changes_no_cape() {
    let (mut world, [(ada, uid), (bela, other)]) = world();
    for (occupation, answer) in [
        (2, refused(0x8006)),
        (4, refused(0x8006)),
        (7, refused(0x8006)),
        (0, begins(uid)),
    ] {
        world.state_mut::<Occupation>().0 = occupation;
        assert_eq!(ask(&mut world, ada, 1), answer, "{occupation}");
    }
    send(&mut world, bela, goal(1100));
    assert_eq!(ask(&mut world, bela, 1), refused(0x8006));
    steps(&mut world, TEN_SECONDS);
    world.act(|world| mount(world, other, HORSE, 100));
    assert_eq!(ask(&mut world, bela, 1), refused(0x8006));
}

/// By who stirs, and by who asks for no cape before it is over. What it wore it
/// keeps.
#[test]
fn a_change_is_broken_off() {
    let (mut world, [(ada, uid), (bela, _)]) = world();
    ask(&mut world, ada, 3);
    steps(&mut world, TEN_SECONDS);
    let broken_off = (0x3042, of(uid, &[2]));
    ask(&mut world, ada, 1);
    frames(&mut world, bela);
    assert_eq!(ask(&mut world, ada, 0), [broken_off.clone()]);
    assert_eq!(frames(&mut world, bela), [broken_off.clone()]);
    ask(&mut world, ada, 1);
    send(&mut world, ada, goal(970));
    assert!(frames(&mut world, ada).contains(&broken_off));
    steps(&mut world, 2 * TEN_SECONDS);
    let told = frames(&mut world, ada);
    assert!(told.iter().all(|(opcode, _)| *opcode != 0xB516));
    assert_eq!(ask(&mut world, ada, 3), refused(0x800A), "it has this one");
}

#[test]
fn a_cape_outlasts_a_teleport_and_no_logout() {
    let (mut world, [(ada, _), (bela, _)]) = world();
    ask(&mut world, ada, 1);
    steps(&mut world, TEN_SECONDS);
    ask(&mut world, ada, 2);
    steps(&mut world, 4 * STEPS_PER_SECOND + 1);
    frames(&mut world, ada);
    let uid = teleport(&mut world, ada, 969.0, 1419.0);
    let own = |world: &mut World, session| {
        let sent = frames(world, session);
        own_record(world, &sent).stats.unwrap().free_pvp
    };
    assert_eq!(own(&mut world, ada), 1);
    let SpawnKind::Player { bytes, .. } = record(&mut world, bela, uid).kind else {
        panic!("Ada is a player");
    };
    assert_eq!((bytes.pvp_cape, bytes.outfit_seconds), (1, 5));

    // The change is due while she is on her way.
    depart(&mut world, uid);
    steps(&mut world, TEN_SECONDS);
    let uid = arrive(&mut world, ada);
    assert_eq!(own(&mut world, ada), 1);
    frames(&mut world, bela);
    world.step();
    for client in [ada, bela] {
        assert_eq!(frames(&mut world, client), worn(uid, 2));
    }

    // Her session ends while she is on her way.
    depart(&mut world, uid);
    world.disconnect(ada);
    let (ada, _) = enter(&mut world, "Ada");
    assert_eq!(own(&mut world, ada), 0);
}

/// Not without a cape, not in the same, but in yellow; and nobody is its own enemy.
#[test]
fn who_wears_another_cape_is_an_enemy() {
    let (mut world, [(ada, uid), (bela, other)]) = world();
    let mut foes = |capes: [u8; 2]| {
        ask(&mut world, ada, capes[0]);
        ask(&mut world, bela, capes[1]);
        steps(&mut world, TEN_SECONDS);
        assert!(!world.foes(uid, uid));
        assert_eq!(world.foes(uid, other), world.foes(other, uid));
        world.foes(uid, other)
    };
    assert!(!foes([1, 0]), "Bela has none");
    assert!(foes([1, 2]));
    assert!(!foes([2, 2]));
    assert!(foes([5, 2]));
    assert!(foes([5, 5]));
}
