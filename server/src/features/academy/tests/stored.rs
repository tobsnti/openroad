//! What the store has of the academies, for the next server.

use bytes::Bytes;

use super::*;
use crate::features::testing::client::erase;
use crate::features::testing::{choosing, enter};

/// The academy is there, and Hero has paid for it once. Nobody was in the game yet, so the
/// record does not say where Kiro is.
#[test]
fn an_academy_outlives_the_server_with_what_it_cost() {
    let mut world = restart(two().0);
    let (hero, hero_uid) = enter(&mut world, "Hero");
    let members = [(1, Seen::Coming), (2, Seen::Away)];
    let academy = record(
        &world,
        &members.map(|(id, seen)| as_member(&world, id, seen)),
    );
    assert_eq!(told(&mut world, hero), [(0x3C81, academy), there(1, true)]);
    assert_eq!(world.player(hero_uid).unwrap().character.gold, 500_000);
}

/// Its number is not free again.
#[test]
fn an_ended_academy_is_gone_for_good() {
    let (mut world, [(hero, _), ..], _) = two();
    days_go_by(&mut world, 7);
    disband(&mut world, hero);
    let mut world = restart(world);
    assert_eq!(days_left(&world, 1, Barred::Founding), 7);
    world.state_mut::<Penalties>().0.remove(1);
    let (hero, _) = enter(&mut world, "Hero");
    assert_eq!(told(&mut world, hero), []);
    let npc = keeper(&world);
    select(&mut world, hero, npc);
    found(&mut world, hero, npc);
    let answer = &told(&mut world, hero)[1];
    assert_eq!((answer.0, &answer.1[..5]), (0xB470, &[1, 2, 0, 0, 0][..]));
}

/// Hero ended an academy, and is erased. The store would refuse it with the row of the
/// penalty left.
#[test]
fn who_is_erased_leaves_no_row() {
    let (mut world, [(hero, hero_uid), ..], _) = two();
    days_go_by(&mut world, 7);
    disband(&mut world, hero);
    erase(&mut world, hero, hero_uid);
    let world = restart(world);
    assert_eq!(world.state::<Penalties>().0.iter().count(), 0);
}

/// Kiro is an apprentice, and Rin a guardian.
#[test]
fn the_lobby_deletes_nobody_who_is_in_an_academy() {
    let (mut world, cast, _) = two();
    world.player_mut(cast[2].1).unwrap().character.level = 59;
    comes(&mut world, cast[0].0, cast[2]);
    let classes = [("Hero", 2), ("Kiro", 1), ("Rin", 2)];
    for ((session, _), (name, class)) in cast.into_iter().zip(classes) {
        world.disconnect(session);
        let session = choosing(&mut world, name);
        let seen = testing::frames(&mut world, session);
        assert_eq!(testing::listed(&seen)[0].academy_member_class, class);
        let delete = [&[3][..], &text(name)].concat();
        world.receive(session, 0x7007, Bytes::from(delete));
        let refused = [(0xB007, vec![3, 2, 0x02, 0x04])];
        assert_eq!(testing::frames(&mut world, session), refused);
    }
}
