use super::*;
use crate::features::lobby::tables::{Deletion, Lobby};
use crate::features::testing::{join, log_in, steps};
use crate::store::AccountId;
use crate::tick::STEPS_PER_SECOND;
use crate::world::Phase;

const MINUTE: u64 = 60 * STEPS_PER_SECOND;
const SEVEN_DAYS: u64 = 7 * 24 * 60 * 60;

/// The deletion of character `id` lies `seconds` further back.
fn age(world: &mut World, id: u32, seconds: u64) {
    let deletions = &mut world.state_mut::<Lobby>().deletions;
    deletions.get_mut(id).expect("it is deleted").at -= seconds;
}

/// The answers are those of the captured frames, but for the second `03`.
#[test]
fn a_deleted_character_cannot_play_until_it_is_taken_back() {
    let (mut world, s) = lobby();
    let shown = |world: &mut World, s| {
        let hero = &listed(world, s)[0];
        (hero.is_deleting, hero.deletion_time)
    };
    assert_eq!(ask(&mut world, s, &named(3, "Hero")), [3, 1]);
    assert_eq!(shown(&mut world, s), (true, Some(10080)));
    assert_eq!(ask(&mut world, s, &named(3, "Hero")), [3, 2, 0x02, 0x04]);
    join(&mut world, s, "Hero");
    assert_eq!(frames(&mut world, s), [(0xB001, vec![2, 0x02, 0x04])]);
    assert_eq!(world.phase(s), Some(Phase::Closed));
    world.disconnect(s);

    let s = choosing(&mut world, "Hero");
    frames(&mut world, s);
    assert_eq!(ask(&mut world, s, &named(5, "Hero")), [5, 1]);
    assert_eq!(ask(&mut world, s, &named(5, "Hero")), [5, 2, 0x19, 0x04]);
    assert_eq!(shown(&mut world, s), (false, None));
    join(&mut world, s, "Hero");
    assert!(matches!(world.phase(s), Some(Phase::Joining { .. })));
}

#[test]
fn only_a_character_of_the_account_is_deleted() {
    let (mut world, s) = lobby();
    for name in ["Nichtda1", "Kiro"] {
        assert_eq!(ask(&mut world, s, &named(3, name)), [3, 2, 0x0B, 0x04]);
        assert_eq!(ask(&mut world, s, &named(5, name)), [5, 2, 0x19, 0x04]);
    }
}

/// From the captured lists after one deletion [V capture, peer vSRO], and the
/// end that no capture has.
#[test]
fn the_minutes_left_are_whole_ones() {
    let deletion = Deletion {
        account: AccountId(1),
        at: 1000,
    };
    for (seconds, minutes) in [
        (0, 10080),
        (17, 10079),
        (659, 10069),
        (968, 10063),
        (14128, 9844),
        (SEVEN_DAYS, 1),
    ] {
        assert_eq!(deletion.minutes_left(1000 + seconds), minutes);
    }
}

/// Nothing is left of it in the store, and somebody else can have the name. The
/// character of a player who is connected waits until he has gone.
#[test]
fn after_seven_days_a_character_is_gone() {
    let (mut world, s) = lobby();
    let kiro = choosing(&mut world, "Kiro");
    frames(&mut world, kiro);
    ask(&mut world, kiro, &named(3, "Kiro"));
    world.disconnect(kiro);
    age(&mut world, 2, SEVEN_DAYS - 90);
    steps(&mut world, MINUTE);
    let taken = [4, 2, 0x10, 0x04];
    assert_eq!(ask(&mut world, s, &named(4, "Kiro")), taken);

    let kiro = choosing(&mut world, "Kiro");
    age(&mut world, 2, 90);
    steps(&mut world, MINUTE);
    assert_eq!(ask(&mut world, s, &named(4, "Kiro")), taken);
    world.disconnect(kiro);
    steps(&mut world, MINUTE);
    assert_eq!(ask(&mut world, s, &named(4, "Kiro")), [4, 1]);

    let mut later = later(&mut world);
    let kiro = choosing(&mut later, "Kiro");
    frames(&mut later, kiro);
    assert_eq!(listed(&mut later, kiro).len(), 0);
    assert_eq!(later.state::<Lobby>().deletions.iter().count(), 0);
}

/// The store is asked for the character, and before it answers, the player
/// comes. Then he can still take it back.
#[test]
fn who_comes_in_time_keeps_his_character() {
    let (mut world, s) = lobby();
    ask(&mut world, s, &named(3, "Hero"));
    age(&mut world, 1, SEVEN_DAYS);
    world.disconnect(s);
    let disk = world.take_store();
    steps(&mut world, MINUTE);
    let ticket = world.admit(AccountId(1), "Hero").unwrap();
    let s = log_in(&mut world, ticket, "Hero");
    for order in world.take_orders() {
        if let Some(answer) = order.run(&*disk).unwrap() {
            world.act(answer);
        }
    }
    frames(&mut world, s);
    assert_eq!(ask(&mut world, s, &named(5, "Hero")), [5, 1]);
}

/// A deletion outlives the server.
#[test]
fn a_later_server_knows_the_deletions() {
    let (mut world, s) = lobby();
    ask(&mut world, s, &named(3, "Hero"));
    let mut later = later(&mut world);
    let s = choosing(&mut later, "Hero");
    frames(&mut later, s);
    assert!(listed(&mut later, s)[0].is_deleting);
}
