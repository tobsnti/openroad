//! Friends in-process: the question and its end, and what friends hear of each
//! other.

use std::sync::Arc;

use packets::agent::friend::{
    FriendAddRequest, FriendAddResponse, FriendAnswerRequest, FriendEntry, FriendListInfo,
    FriendQuestion, FriendRemoveRequest, FriendRemoveResponse, FriendUpdate, FRIEND_DECLINED,
};

use super::list::{befriend, Friend, Friends};
use crate::features::testing::{
    arrive, character, depart, enter, frames, loading, on_store, send, steps, teleport, wire, MODEL,
};
use crate::refdata::RefData;
use crate::store::{AccountId, MemoryStore};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

type Frame = (u16, Vec<u8>);

/// Hero, Kiro and Rin are in the game. Their ids in the store are 1 to 3 and
/// their JIDs 2 to 4, and there are 21 more characters behind them.
fn town() -> (World, [(SessionId, u32); 3]) {
    let mut store = MemoryStore::default();
    store.add_account("nobody", "", vec![]);
    let names = ["Hero", "Kiro", "Rin"].map(String::from).into_iter();
    for name in names.chain((4..=24).map(|id| format!("Nr{id}"))) {
        store.add_account(&name, "", vec![character(&name, 969.0, 1419.0)]);
    }
    let mut world = on_store(Arc::new(store), RefData::default(), |_| {});
    let entered = ["Hero", "Kiro", "Rin"].map(|name| enter(&mut world, name));
    for (session, _) in entered {
        world.take_frames(session);
    }
    (world, entered)
}

/// [`town`] with Hero and Kiro as friends.
fn friends() -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast) = town();
    ask(&mut world, cast[0].0, "Kiro");
    answer(&mut world, cast[1].0, 1, 1);
    for (session, _) in cast {
        world.take_frames(session);
    }
    (world, cast)
}

/// The next server, after this one ended without a logout.
fn restart(mut world: World) -> World {
    on_store(world.take_store(), RefData::default(), |_| {})
}

fn ask(world: &mut World, session: SessionId, name: &str) {
    let name = name.into();
    send(world, session, FriendAddRequest { name });
}

/// The answer to the question `question` of Hero.
fn answer(world: &mut World, session: SessionId, question: u32, answer: u8) {
    let answer = FriendAnswerRequest {
        question,
        asker: 2,
        answer,
    };
    send(world, session, answer);
}

fn part(world: &mut World, session: SessionId, char_id: u32) {
    send(world, session, FriendRemoveRequest { char_id });
}

/// The character `character` gets friends until its list is full.
fn fill(world: &mut World, character: u32) {
    let shown = |id: u32| {
        let name = format!("Nr{id}");
        (
            id,
            Friend {
                name,
                ref_id: MODEL,
            },
        )
    };
    for friend in 5..=24 {
        befriend(world, shown(character), shown(friend));
    }
}

/// The frames about friends `session` was sent.
fn told(world: &mut World, session: SessionId) -> Vec<Frame> {
    let mut frames = frames(world, session);
    frames.retain(|(opcode, _)| [0x3305, 0x3B07, 0x7302, 0xB302, 0xB304].contains(opcode));
    frames
}

/// 0x3305 with these friends: the id, the name, and whether it is in the game.
fn list(friends: &[(u32, &str, bool)]) -> Frame {
    let entry = |(char_id, name, is_there): &(u32, &str, bool)| FriendEntry {
        char_id: *char_id,
        name: (*name).into(),
        char_model: MODEL,
        is_offline: !is_there,
    };
    wire(FriendListInfo {
        friends: friends.iter().map(entry).collect(),
    })
}

fn added(char_id: u32, name: &str) -> Frame {
    wire(FriendUpdate::Added {
        char_id,
        name: name.into(),
        char_model: MODEL,
    })
}

fn removed(char_id: u32) -> Frame {
    wire(FriendUpdate::Removed { char_id })
}

fn there(char_id: u32, is_there: bool) -> Frame {
    let is_offline = !is_there;
    wire(FriendUpdate::Presence {
        char_id,
        is_offline,
    })
}

fn refused(code: u16) -> Frame {
    wire(FriendAddResponse {
        result: 2,
        code,
        answer: None,
        asked: None,
    })
}

/// The question to Kiro ended with `answer`.
fn declined(answer: u8) -> Frame {
    wire(FriendAddResponse {
        result: 2,
        code: FRIEND_DECLINED,
        answer: Some(answer),
        asked: Some("Kiro".into()),
    })
}

#[test]
fn a_yes_makes_two_friends() {
    let (mut world, [(hero, _), (kiro, _), _]) = town();
    ask(&mut world, hero, "Kiro");
    let question = FriendQuestion {
        question: 1,
        asker: 2,
        name: "Hero".into(),
    };
    assert_eq!(told(&mut world, kiro), [wire(question)]);
    assert_eq!(told(&mut world, hero), []);
    answer(&mut world, kiro, 1, 1);
    assert_eq!(told(&mut world, hero), [added(2, "Kiro")]);
    assert_eq!(told(&mut world, kiro), [added(1, "Hero")]);
}

/// Anything but a yes is a no. After 30 s without an answer the question is over,
/// and a yes comes too late.
#[test]
fn a_question_ends_without_a_yes() {
    let (mut world, [(hero, _), (kiro, _), _]) = town();
    for (number, no) in [(1, 0), (2, 7)] {
        ask(&mut world, hero, "Kiro");
        told(&mut world, kiro);
        answer(&mut world, kiro, number, no);
        for session in [hero, kiro] {
            assert_eq!(told(&mut world, session), [declined(0)]);
        }
    }
    ask(&mut world, hero, "Kiro");
    told(&mut world, kiro);
    steps(&mut world, 30 * STEPS_PER_SECOND - 1);
    assert_eq!(told(&mut world, hero), []);
    steps(&mut world, 1);
    answer(&mut world, kiro, 3, 1);
    for session in [hero, kiro] {
        assert_eq!(told(&mut world, session), [declined(2)]);
    }
}

#[test]
fn who_cannot_be_asked() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = friends();
    loading(&mut world, "Nr4");
    let (longest, too_long) = ("x".repeat(32), "x".repeat(33));
    let nobody = ["", &too_long].map(|name| (name, 2));
    let not_there = ["Nr4", "Nr5", "rin", &longest].map(|name| (name, 0x640D));
    let known = [("Hero", 3), ("Kiro", 0x6409)];
    for (name, code) in [&nobody[..], &not_there, &known].concat() {
        ask(&mut world, hero, name);
        assert_eq!(told(&mut world, hero), [refused(code)], "{name}");
    }
    world.disconnect(kiro);
    told(&mut world, hero);
    ask(&mut world, hero, "Kiro");
    assert_eq!(told(&mut world, hero), [refused(0x6409)]);

    ask(&mut world, hero, "Rin");
    assert_eq!(told(&mut world, hero), []);
    ask(&mut world, hero, "Rin");
    assert_eq!(told(&mut world, hero), [refused(0x640E)]);
    fill(&mut world, 3);
    told(&mut world, rin);
    ask(&mut world, hero, "Rin");
    assert_eq!(told(&mut world, hero), [refused(0x640F)]);
    for (name, code) in [("Hero", 0x6408), ("Nr5", 0x6409)] {
        ask(&mut world, rin, name);
        assert_eq!(told(&mut world, rin), [refused(code)], "{name}");
    }
}

/// A character may ask several at once, and be asked by several.
#[test]
fn questions_do_not_get_into_each_others_way() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = town();
    ask(&mut world, hero, "Kiro");
    ask(&mut world, hero, "Rin");
    ask(&mut world, rin, "Kiro");
    // The question 1 is not Rin's to answer.
    answer(&mut world, rin, 1, 1);
    for session in [hero, kiro, rin] {
        told(&mut world, session);
    }
    answer(&mut world, kiro, 3, 1);
    answer(&mut world, kiro, 1, 1);
    answer(&mut world, rin, 2, 1);
    let three = [(1, "Hero"), (2, "Kiro"), (3, "Rin")].map(|(id, name)| added(id, name));
    let [of_hero, of_kiro, of_rin] = three;
    assert_eq!(told(&mut world, hero), [of_kiro.clone(), of_rin.clone()]);
    assert_eq!(told(&mut world, kiro), [of_rin, of_hero.clone()]);
    assert_eq!(told(&mut world, rin), [of_kiro, of_hero]);
}

/// Hero asked Kiro, and Kiro asked Hero, so the second yes finds them friends; and
/// Rin, who was asked and asks too, has no place left by the time of the yes.
/// Nobody hears anything of it.
#[test]
fn a_yes_that_changes_nothing() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = town();
    ask(&mut world, hero, "Kiro");
    ask(&mut world, kiro, "Hero");
    ask(&mut world, hero, "Rin");
    ask(&mut world, rin, "Kiro");
    answer(&mut world, kiro, 1, 1);
    fill(&mut world, 3);
    for session in [hero, kiro, rin] {
        told(&mut world, session);
    }
    answer(&mut world, hero, 2, 1);
    answer(&mut world, rin, 3, 1);
    answer(&mut world, kiro, 4, 1);
    for session in [hero, kiro, rin] {
        assert_eq!(told(&mut world, session), []);
    }
    let lists = &world.state::<Friends>();
    let counts = [1, 2, 3].map(|character| lists.of(character).count());
    assert_eq!(counts, [1, 1, 20]);
}

/// Of a question whose asker has logged out nobody hears anything, whatever
/// Kiro answers.
#[test]
fn a_question_whose_asker_left() {
    for reply in [0, 1] {
        let (mut world, [(hero, _), (kiro, _), _]) = town();
        ask(&mut world, hero, "Kiro");
        told(&mut world, kiro);
        world.disconnect(hero);
        answer(&mut world, kiro, 1, reply);
        assert_eq!(told(&mut world, kiro), []);
        let (hero, _) = enter(&mut world, "Hero");
        assert_eq!(told(&mut world, hero), [list(&[])]);
    }
}

/// Hero teleports while Kiro says yes, and finds Kiro in its list when it is
/// there.
#[test]
fn a_question_outlives_a_teleport() {
    let (mut world, [(hero, hero_uid), (kiro, _), _]) = town();
    ask(&mut world, hero, "Kiro");
    told(&mut world, kiro);
    depart(&mut world, hero_uid);
    answer(&mut world, kiro, 1, 1);
    assert_eq!(told(&mut world, kiro), [added(1, "Hero")]);
    arrive(&mut world, hero);
    assert_eq!(told(&mut world, hero), [list(&[(2, "Kiro", true)])]);
}

#[test]
fn friends_hear_who_comes_and_who_goes() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = friends();
    world.disconnect(kiro);
    assert_eq!(told(&mut world, hero), [there(2, false)]);
    let kiro = loading(&mut world, "Kiro");
    world.disconnect(kiro);
    assert_eq!(told(&mut world, hero), []);
    let (kiro, _) = enter(&mut world, "Kiro");
    assert_eq!(told(&mut world, hero), [there(2, true)]);
    assert_eq!(told(&mut world, kiro), [list(&[(1, "Hero", true)])]);
    assert_eq!(told(&mut world, rin), []);
}

/// A teleport is no news to the friends, but a character that logs out on the way
/// has left. Its own client is sent the list at every place.
#[test]
fn a_friend_that_teleports_is_still_there() {
    let (mut world, [(hero, _), (kiro, _), _]) = friends();
    let uid = teleport(&mut world, kiro, 969.0, 1419.0);
    assert_eq!(told(&mut world, kiro), [list(&[(1, "Hero", true)])]);
    assert_eq!(told(&mut world, hero), []);
    depart(&mut world, uid);
    world.disconnect(kiro);
    assert_eq!(told(&mut world, hero), [there(2, false)]);
}

/// Hero parts with Kiro, who hears it too. Before that it named nobody, and Rin,
/// who is no friend.
#[test]
fn friends_part() {
    let (mut world, [(hero, _), (kiro, _), _]) = friends();
    for (char_id, code) in [(0, 2), (3, 3)] {
        part(&mut world, hero, char_id);
        let refused = wire(FriendRemoveResponse::Refused { code });
        assert_eq!(told(&mut world, hero), [refused]);
    }
    part(&mut world, hero, 2);
    let done = wire(FriendRemoveResponse::Removed { char_id: 2 });
    assert_eq!(told(&mut world, hero), [removed(2), done]);
    assert_eq!(told(&mut world, kiro), [removed(1)]);
    let mut world = restart(world);
    let (kiro, _) = enter(&mut world, "Kiro");
    assert_eq!(told(&mut world, kiro), [list(&[])]);
}

#[test]
fn friends_outlive_the_server() {
    let mut world = restart(friends().0);
    let (hero, _) = enter(&mut world, "Hero");
    assert_eq!(told(&mut world, hero), [list(&[(2, "Kiro", false)])]);
}

/// The store would refuse to erase Kiro with a row of either left.
#[test]
fn an_erased_character_is_nobodys_friend() {
    let (mut world, [(hero, _), (kiro, uid), _]) = friends();
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(kiro);
    told(&mut world, hero);
    world.act(|world| world.erase_character(AccountId(3), &character));
    assert_eq!(told(&mut world, hero), [removed(2)]);
    let mut world = restart(world);
    let (hero, _) = enter(&mut world, "Hero");
    assert_eq!(told(&mut world, hero), [list(&[])]);
}
