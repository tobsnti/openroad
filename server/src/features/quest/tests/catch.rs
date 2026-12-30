//! The hero catches a weasel for the soldier, who hands it three traps for that.

use packets::agent::ingame::CharacterDied;
use packets::agent::quest::{QuestAbandonRequest, QuestCatchResult, CATCH_ESCAPED, CATCH_HELD};

use super::tools::{bag, fill, refused, uses};
use super::*;
use crate::features::testing::client::select;
use crate::features::testing::fight::died;
use crate::features::testing::teleport;
use crate::quests::tests::{given_catch, TRAP};
use crate::sight;

const TRAPS: u32 = 3950;
const POTION: u32 = 4;
const WEASEL: u32 = 1937;
const CAPTIVE: u32 = 14903;

/// A hero that took the quest with the `trap`, and is so far above the weasels that none
/// gets away.
fn trapper(trap: &str) -> (World, SessionId, u32) {
    let (mut world, s, uid) = hero_among(with_givers(given_catch(trap)), 29);
    take(&mut world, s);
    (world, s, uid)
}

/// The hero has a monster of the model `prey` beside it, and throws a trap at it. What its
/// client is sent for that.
fn throws(world: &mut World, session: SessionId, uid: u32, prey: u32) -> Vec<(u16, Vec<u8>)> {
    let beside = world.player(uid).unwrap().character.position;
    let prey = world.place_monster(prey, beside).unwrap();
    sight::monster_returned(world, prey);
    select(world, session, prey);
    uses(world, session)
}

/// A hero that leads a weasel.
fn leader() -> (World, SessionId, u32) {
    let (mut world, s, uid) = trapper(TRAP);
    throws(&mut world, s, uid, WEASEL);
    assert!(world.leads(uid, CAPTIVE));
    (world, s, uid)
}

fn of_quests(mut told: Vec<(u16, Vec<u8>)>) -> Vec<(u16, Vec<u8>)> {
    told.retain(|(opcode, _)| [0x30D5, 0x30DC, 0x30EC].contains(opcode));
    told
}

/// What the client is told when the hero leads the weasel no more, and reads the text
/// `number`. The original client shows no time for this one.
fn failed(number: &str) -> [(u16, Vec<u8>); 4] {
    let line = line(hunted(0, OBJECTIVE_OPEN));
    [notice(number), state(5, 1), line, limit(u32::MAX)]
}

/// The hero has twenty minutes to bring it to the soldier, who takes it.
#[test]
fn a_caught_monster_goes_to_the_npc() {
    let (mut world, s, uid) = trapper(TRAP);
    assert_eq!(bag(&world, uid), [(TRAPS, 3)]);
    let told = of_quests(throws(&mut world, s, uid, WEASEL));
    let line = line(hunted(1, OBJECTIVE_COMPLETED));
    let held = QuestCatchResult {
        quest: 5,
        result: CATCH_HELD,
    };
    let due = done(5, SOLDIER);
    assert_eq!(told, [time_left(20), line, notice("07"), due, wire(held)]);
    assert_eq!(bag(&world, uid), [(TRAPS, 2)]);
    assert!(world.leads(uid, CAPTIVE));

    talk(&mut world, s);
    choose(&mut world, s, 0);
    claim(&mut world, s, 5, vec![]);
    assert!(!world.leads(uid, CAPTIVE));
    assert_eq!(bag(&world, uid), []);
    assert_eq!(told_later(&mut world, s), []);
}

/// What the client of `session` is told of its quests until the time for a captive is over.
fn told_later(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    told(world, session, 20 * 60)
}

/// The trap is gone, and the weasel stands where it stood. Here what the list has for its
/// captive is none.
#[test]
fn a_monster_can_get_away() {
    let (mut world, s, uid) = trapper(&TRAP.replace("MOB_QT_01_DOWB_COS", "NPC_EU_SPECIAL"));
    let told = of_quests(throws(&mut world, s, uid, WEASEL));
    let away = QuestCatchResult {
        quest: 5,
        result: CATCH_ESCAPED,
    };
    assert_eq!(told, [notice("08"), wire(away)]);
    assert_eq!(bag(&world, uid), [(TRAPS, 2)]);
    assert_eq!(world.monsters().count(), 1);
}

#[test]
fn a_trap_that_cannot_be_thrown_is_not_gone() {
    let (mut world, s, uid) = trapper(TRAP);
    let text = "UIIT_SKILL_USE_FAIL_NONESELECTETARGET".to_owned();
    let nothing = wire(QuestNotice { text });
    assert_eq!(uses(&mut world, s), refused(nothing));
    let wolf = throws(&mut world, s, uid, 5854);
    assert_eq!(wolf, refused(notice("10")));
    assert_eq!(bag(&world, uid), [(TRAPS, 3)]);

    throws(&mut world, s, uid, WEASEL);
    let second = throws(&mut world, s, uid, WEASEL);
    assert_eq!(second, refused(notice("09")));
    assert_eq!(bag(&world, uid), [(TRAPS, 2)]);
}

/// The hero can catch another then.
#[test]
fn a_captive_goes_when_the_time_is_up() {
    let (mut world, s, uid) = leader();
    assert_eq!(told(&mut world, s, 9 * 60), []);
    let ten = told(&mut world, s, 2 * 60);
    assert_eq!(ten, [time_left(10), notice("11")]);
    let five = told(&mut world, s, 5 * 60);
    assert_eq!(five, [time_left(5), notice("12")]);
    assert_eq!(told(&mut world, s, 5 * 60), failed("13"));
    assert!(!world.leads(uid, CAPTIVE));

    throws(&mut world, s, uid, WEASEL);
    assert!(world.leads(uid, CAPTIVE));
}

/// The one dies before its owner here, and the other after it.
#[test]
fn a_captive_can_be_lost() {
    let (mut world, s, uid) = leader();
    let (weasel, _) = world.companions_of(uid).next().unwrap();
    world.companion_mut(weasel).unwrap().hp = 0;
    assert_eq!(told(&mut world, s, 1), failed("14"));

    throws(&mut world, s, uid, WEASEL);
    frames(&mut world, s);
    died(&mut world, uid, 0, CharacterDied::MONSTER);
    assert_eq!(of_quests(frames(&mut world, s)), failed("15"));
    assert_eq!(told_later(&mut world, s), []);
}

/// It stays behind when the hero goes to another place, which nobody mentions, and is let go
/// with the quest.
#[test]
fn a_captive_belongs_to_its_place_and_its_quest() {
    let (mut world, s, _) = leader();
    let uid = teleport(&mut world, s, 350.0, 1419.0);
    assert!(!world.leads(uid, CAPTIVE));
    frames(&mut world, s);
    assert_eq!(told_later(&mut world, s), []);

    throws(&mut world, s, uid, WEASEL);
    assert!(world.leads(uid, CAPTIVE));
    ask(&mut world, s, QuestAbandonRequest { quest: 5 }.into());
    assert!(!world.leads(uid, CAPTIVE));
    assert_eq!(bag(&world, uid), []);
}

/// The soldier hands over traps once a day of the world, to who has none left and has room
/// for them.
#[test]
fn an_npc_hands_over_its_traps_once_a_day() {
    const DAY: u64 = 1440 * crate::clock::GAME_MINUTE_STEPS;

    let (mut world, s, uid) = trapper(TRAP);
    let says = |world: &mut World| {
        talk(world, s);
        choose(world, s, 0)
    };
    assert_eq!(says(&mut world), [last_word("04")]);
    choose(&mut world, s, 0);
    fill(&mut world, uid, &[]);
    assert_eq!(says(&mut world), [last_word("18")]);
    choose(&mut world, s, 0);

    steps(&mut world, DAY);
    let slots = world.player(uid).unwrap().character.free_slots().count();
    fill(&mut world, uid, &vec![(POTION, 1); slots]);
    assert_eq!(says(&mut world), [last_word("16")]);
    assert_eq!(choose(&mut world, s, 0), [last_word("17")]);
    choose(&mut world, s, 0);

    fill(&mut world, uid, &[]);
    assert_eq!(says(&mut world), [last_word("16")]);
    choose(&mut world, s, 0);
    assert_eq!(bag(&world, uid), [(TRAPS, 3)]);
    fill(&mut world, uid, &[]);
    assert_eq!(says(&mut world), [last_word("18")]);
}
