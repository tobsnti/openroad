//! What a member and its academy are told while it comes and goes, moves and rises.

use packets::agent::chat::chat_type;

use super::*;
use crate::features::testing::client::{chat, say};
use crate::features::testing::{enter, steps, teleport};

/// Kiro logs out, which Hero hears, and in again: in the record it is not in the game yet,
/// and then it is. Hero hears where it is, too.
#[test]
fn a_member_that_logs_in_is_sent_its_academy() {
    let (mut world, [(hero, _), (kiro, _), _], _) = two();
    world.disconnect(kiro);
    assert_eq!(told(&mut world, hero), [there(2, false)]);
    let (kiro, _) = enter(&mut world, "Kiro");
    let members = [(1, Seen::There), (2, Seen::Coming)];
    let academy = record(
        &world,
        &members.map(|(id, seen)| as_member(&world, id, seen)),
    );
    assert_eq!(told(&mut world, kiro), [(0x3C81, academy), there(2, true)]);
    let to_hero = [moved(2, "Kiro", 975), there(2, true)];
    assert_eq!(told(&mut world, hero), to_hero);
}

/// A teleport gives Kiro a new unique id, so its client is sent the record again. It was in
/// the game all along.
#[test]
fn a_member_that_teleports_is_sent_its_academy_again() {
    let (mut world, [(hero, _), (kiro, _), _], _) = two();
    teleport(&mut world, kiro, 975.0, 1419.0);
    let members = [1, 2].map(|id| as_member(&world, id, Seen::There));
    let academy = record(&world, &members);
    assert_eq!(told(&mut world, kiro), [(0x3C81, academy)]);
    assert_eq!(told(&mut world, hero), [moved(2, "Kiro", 975)]);
}

/// Kiro moves within its square of 320 by 320 units, and then into the next.
#[test]
fn the_others_hear_where_a_member_goes() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _], _) = two();
    for (by, to_hero) in [(100.0, vec![]), (300.0, vec![moved(2, "Kiro", 1375)])] {
        world.player_mut(kiro_uid).unwrap().character.position.x += by;
        steps(&mut world, 2);
        assert_eq!(told(&mut world, hero), to_hero);
        assert_eq!(told(&mut world, kiro), []);
    }
}

/// In the suit of a job Kiro has its alias over its head, by which the map of Hero's client
/// finds it.
#[test]
fn a_member_is_seen_by_the_name_over_its_head() {
    let (mut world, [(hero, _), kiro, _], npc) = town_with(|r| {
        r.look(|world, uid, shown| {
            let is_kiro = world
                .player(uid)
                .is_some_and(|p| p.character.name == "Kiro");
            if is_kiro {
                shown.name = Some(String::from("Shadow"));
            }
        });
    });
    select(&mut world, hero, npc);
    found(&mut world, hero, npc);
    comes(&mut world, hero, kiro);
    let to_hero = told(&mut world, hero);
    assert!(to_hero.contains(&moved(2, "Shadow", 975)));
}

/// The level it has, and the highest one too where that is new.
#[test]
fn the_members_hear_of_a_new_level() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _], _) = two();
    let risen = vec![change(2, 6, 21), change(2, 2, 21)];
    let fallen = vec![change(2, 6, 20)];
    for (level, highest, news) in [(21, 21, risen), (20, 21, fallen)] {
        let kiros = &mut world.player_mut(kiro_uid).unwrap().character;
        (kiros.level, kiros.max_level) = (level, highest);
        steps(&mut world, 2);
        for session in [hero, kiro] {
            assert_eq!(told(&mut world, session), news);
        }
    }
}

#[test]
fn the_members_hear_of_a_new_model() {
    let (mut world, [(hero, _), (_, kiro_uid), _], _) = two();
    world.player_mut(kiro_uid).unwrap().character.ref_id = 1908;
    steps(&mut world, 2);
    let news = update(5, &[2, 0, 0, 0, 7, 0x74, 0x07, 0, 0]);
    assert_eq!(told(&mut world, hero), [news]);
}

/// Kiro's line reaches Hero and Kiro, whose client gets the acknowledgement before it. Rin,
/// who stands by, hears nothing, and has no academy to talk to.
#[test]
fn a_line_to_the_academy_is_heard_by_its_members() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    say(&mut world, kiro, chat_type::ACADEMY, "Hallo");
    let line = (0x3026, b"\x10\x04\x00Kiro\x05\x00Hallo".to_vec());
    let to_kiro = [(0xB025, vec![1, 16, 3]), line.clone()];
    assert_eq!(chat(&mut world, kiro), to_kiro);
    assert_eq!(chat(&mut world, hero), [line]);
    assert_eq!(chat(&mut world, rin), []);

    say(&mut world, rin, chat_type::ACADEMY, "Hallo");
    let refused = (0xB025, vec![2, 0x0F, 0x20, 16, 3]);
    assert_eq!(chat(&mut world, rin), [refused]);
}
