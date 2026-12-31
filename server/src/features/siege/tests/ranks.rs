//! What a character does in the war for the fortress of Jangan, and the ranks it gets by it.

use packets::agent::siege::SiegeRank;

use super::rise::{sides, sides_in};
use super::structures::fortress;
use super::war::heard;
use super::*;
use crate::features::combat::api::kill;
use crate::features::siege::war::end;
use crate::features::testing::fight::{attack, learn};
use crate::features::testing::{found_party, steps};
use crate::tick::STEPS_PER_SECOND;

/// The first kill brings a rank and the second one the last, each with a buff of a quarter of a
/// minute. The numbers of the skills are the user's.
fn ranked() -> RefData {
    let mut refdata = fortress();
    let ranks = "1\t1\tA\t1\t21234\ta.ddj\t\n1\t2\tB\t2\t21235\tb.ddj\t\n";
    refdata.add_battle_ranks(ranks).unwrap();
    let skills = "21234 825 1 1 0 0 0 0 0 cbuf nbuf dura 15000 dru 10 10\n\
                  21235 826 1 1 0 0 0 0 0 cbuf nbuf dura 15000 dru 20 20";
    learn(&mut refdata, skills);
    refdata
}

/// The character of `session` kills `uid`, whom one blow is enough for.
pub(super) fn slays(world: &mut World, session: SessionId, uid: u32) {
    let own = world.uid(session).unwrap();
    let own = &mut world.player_mut(own).unwrap().character;
    *own = armed(own.clone());
    world.player_mut(uid).unwrap().character.hp = 1;
    send(world, session, attack(uid));
    steps(world, 2 * STEPS_PER_SECOND);
    assert!(world.player(uid).unwrap().dead);
}

/// What the client of `session` was told of ranks and kills since the last time.
fn hears(world: &mut World, session: SessionId) -> Vec<SiegeUpdate> {
    let mut heard = heard(world, session);
    heard.retain(|update| matches!(update, SiegeUpdate::Rank { .. } | SiegeUpdate::Score { .. }));
    heard
}

fn score(kills: u32, deaths: u32) -> SiegeUpdate {
    SiegeUpdate::Score {
        fortress_id: 1,
        kills,
        deaths,
    }
}

/// The rank `rank` of the hearer, or of the one of that name.
fn rank(rank: u8, name: Option<&str>) -> SiegeUpdate {
    let gained = SiegeRank {
        own: u8::from(name.is_none()),
        name: name.map(str::to_owned),
        rank,
    };
    SiegeUpdate::Rank { gained }
}

/// Zoe kills both of the others. Those are of one union, and she is of another guild.
#[test]
fn kills_in_the_war_bring_ranks() {
    let (mut world, [hero, kiro, zoe]) = sides_in(ranked());
    slays(&mut world, zoe.0, hero.1);
    assert_eq!(hears(&mut world, hero.0), [score(0, 1)]);
    assert_eq!(hears(&mut world, zoe.0), [rank(1, None), score(1, 0)]);
    slays(&mut world, zoe.0, kiro.1);
    assert_eq!(hears(&mut world, kiro.0), [score(0, 1)]);
    assert_eq!(
        hears(&mut world, zoe.0),
        [rank(2, Some("Zoe")), score(2, 0)]
    );
    assert!(hears(&mut world, hero.0).is_empty());
}

#[test]
fn the_whole_side_hears_of_the_last_rank() {
    let mut refdata = ranked();
    let only = "1\t1\tA\t1\t21234\ta.ddj\t\n";
    refdata.add_battle_ranks(only).unwrap();
    let (mut world, [hero, kiro, zoe]) = sides_in(refdata);
    slays(&mut world, hero.0, zoe.1);
    assert_eq!(hears(&mut world, kiro.0), [rank(1, Some("Hero"))]);
    assert_eq!(hears(&mut world, zoe.0), [score(0, 1)]);
}

/// Hero and Kiro are in a party. The second time Kiro is dead.
#[test]
fn a_party_shares_its_kills() {
    let (mut world, [hero, kiro, zoe]) = sides();
    found_party(&mut world, &[hero, kiro], 0);
    slays(&mut world, hero.0, zoe.1);
    assert_eq!(hears(&mut world, hero.0), [score(1, 0)]);
    assert_eq!(hears(&mut world, kiro.0), [score(1, 0)]);

    let (mut world, [hero, kiro, zoe]) = sides();
    found_party(&mut world, &[hero, kiro], 0);
    assert!(kill(&mut world, kiro.1));
    slays(&mut world, hero.0, zoe.1);
    assert!(hears(&mut world, kiro.0).is_empty());
}

/// Which packets have told `session` of buffs that begin (0xB0BD) and end (0xB072) since the
/// last time, after `seconds` more.
pub(super) fn buffs(world: &mut World, session: SessionId, seconds: u64) -> Vec<u16> {
    steps(world, seconds * STEPS_PER_SECOND);
    let told = frames(world, session).into_iter().map(|(opcode, _)| opcode);
    told.filter(|opcode| [0xB0BD, 0xB072].contains(opcode))
        .collect()
}

/// Hero holds the fortress, so the end of the war does not take him out of it.
#[test]
fn a_rank_brings_its_buff_until_its_time_or_the_war_is_over() {
    for ends in [false, true] {
        let (mut world, [hero, _, zoe]) = sides_in(ranked());
        slays(&mut world, hero.0, zoe.1);
        assert_eq!(buffs(&mut world, hero.0, 1), [0xB0BD]);
        let seconds = match ends {
            true => u64::from(end(&mut world)),
            false => 20,
        };
        assert_eq!(buffs(&mut world, hero.0, seconds), [0xB072]);
    }
}

/// Zoe leaves the fortress and comes back, once in the war and once after it.
#[test]
fn who_comes_back_into_the_war_hears_what_it_has_done() {
    let (mut world, [hero, _, zoe]) = sides_in(ranked());
    slays(&mut world, zoe.0, hero.1);
    drop_frames(&mut world, &[zoe]);
    let uid = goes_in(&mut world, zoe);
    assert_eq!(hears(&mut world, zoe.0), [score(1, 0)]);
    end(&mut world);
    let uid_there = arrive(&mut world, zoe.0);
    assert_ne!(uid, uid_there);
    goes_in(&mut world, (zoe.0, uid_there));
    assert!(hears(&mut world, zoe.0).is_empty());
}
