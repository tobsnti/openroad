//! Parties of characters that wear the suits of their jobs.

use packets::agent::chat::chat_type;
use packets::agent::job::Job;
use packets::agent::party::{
    PartyData, PartyMatchJoinNotify, PARTY_PURPOSE_HUNTING, PARTY_PURPOSE_THIEF,
    PARTY_PURPOSE_TRADER,
};

use super::apply::apply;
use super::board::{listed, put_up};
use super::*;
use crate::features::jobs::goes_by;
use crate::features::testing::client::{chat, say, text};
use crate::features::testing::transport::{add_suits, SUITS};
use crate::outfit::SUIT_SLOT;
use crate::store::Item;

const TRADER: Option<Job> = Some(Job::Trader);
const THIEF: Option<Job> = Some(Job::Thief);
const HUNTER: Option<Job> = Some(Job::Hunter);

/// The first of [`five`] in the suits of `jobs`, called Fox, Wolf and Bear.
fn suited(jobs: [Option<Job>; 3]) -> (World, [(SessionId, u32); 5]) {
    let mut refdata = RefData::default();
    add_suits(&mut refdata);
    let (mut world, cast) = five_with(refdata);
    for (((_, uid), job), alias) in cast.into_iter().zip(jobs).zip(["Fox", "Wolf", "Bear"]) {
        let Some(job) = job else {
            continue;
        };
        goes_by(&mut world, uid, alias);
        let worn = &mut world.player_mut(uid).unwrap().character.equipment;
        worn.push(Item::one(SUIT_SLOT, SUITS[job as usize - 1]));
    }
    (world, cast)
}

/// Whether `session` was last told with `opcode` that the suits do not fit.
fn refused(world: &mut World, session: SessionId, opcode: u16) -> bool {
    party(world, session).last() == Some(&(opcode, refusal(0x2C23)))
}

/// Traders and hunters come together, thieves keep to themselves, and so does who wears no
/// suit. The suits count when the answer is a yes, and both hear of it.
#[test]
fn a_party_is_of_one_side_of_the_jobs() {
    for (hero_is, kiro_is, fits) in [
        (TRADER, HUNTER, true),
        (THIEF, THIEF, true),
        (HUNTER, THIEF, false),
        (None, TRADER, false),
    ] {
        let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = suited([hero_is, kiro_is, None]);
        ask(&mut world, hero, kiro_uid);
        answer(&mut world, kiro, &[1, 1]);
        assert_eq!(refused(&mut world, hero, 0xB060), !fits);
        assert_eq!(refused(&mut world, kiro, 0xB067), !fits);
    }
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, rin_uid), ..]) =
        suited([TRADER, HUNTER, THIEF]);
    found(&mut world, (hero, kiro), kiro_uid);
    invite(&mut world, hero, rin_uid);
    answer(&mut world, rin, &[1, 1]);
    assert!(refused(&mut world, hero, 0xB062));
    assert!(refused(&mut world, rin, 0xB067));
}

/// The others see the job of a member and its alias, in the roster as before a line to the
/// party.
#[test]
fn a_member_in_its_suit_goes_by_its_alias() {
    let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = suited([TRADER, HUNTER, None]);
    ask(&mut world, hero, kiro_uid);
    answer(&mut world, kiro, &[1, 1]);
    let (_, roster) = party(&mut world, kiro).pop().expect("the roster");
    let roster = PartyData::try_from(Bytes::from(roster)).unwrap();
    let members = roster.members.into_iter();
    let members: Vec<_> = members.map(|m| (m.name.unwrap(), m.flag)).collect();
    let [fox, wolf] = ["Fox", "Wolf"].map(String::from);
    assert_eq!(members, [(fox, Some(1)), (wolf, Some(3))]);
    say(&mut world, kiro, chat_type::PARTY, "Hallo");
    let line = [vec![4], text("Wolf"), text("Hallo")].concat();
    assert_eq!(chat(&mut world, hero), [(0x3026, line)]);
}

/// Each side of the jobs has a purpose of its own on the board, and only who is of that side
/// applies there. The leader reads the alias of who does, and its job.
#[test]
fn an_entry_is_for_one_side_of_the_jobs() {
    let (mut world, cast) = suited([TRADER, THIEF, HUNTER]);
    let [(hero, _), (kiro, _), (rin, _), _, (far, _)] = cast;
    for (session, purpose) in [
        (hero, PARTY_PURPOSE_THIEF),
        (hero, PARTY_PURPOSE_HUNTING),
        (kiro, PARTY_PURPOSE_TRADER),
    ] {
        assert_eq!(put_up(&mut world, session, 7, purpose), refusal(0x2C23));
    }
    put_up(&mut world, hero, 7, PARTY_PURPOSE_TRADER);
    assert_eq!(listed(&mut world, far), [(1, String::from("Fox"), 1)]);
    for session in [kiro, far] {
        apply(&mut world, session, 1);
        assert!(refused(&mut world, session, 0xB06D));
    }
    apply(&mut world, rin, 1);
    let (_, question) = party(&mut world, hero).pop().expect("the question");
    let question = PartyMatchJoinNotify::try_from(Bytes::from(question)).unwrap();
    assert_eq!((question.job, question.applicant.flag), (3, Some(3)));
    assert_eq!(question.applicant.name.as_deref(), Some("Bear"));
}
