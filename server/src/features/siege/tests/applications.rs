//! When the wars are, and which guilds apply for them.

use packets::agent::guild::{GuildDonateRequest, GuildPromoteRequest};
use packets::agent::guild_union::UnionInviteRequest;
use packets::agent::ingame::{CharacterPointsUpdate, GuildInviteRequest};
use packets::agent::inventory::LastByte;
use packets::agent::siege_request::{
    OwnApplication, PlanDate, PlanTime, SiegeAsk, SiegeDone, SiegeRequest, SiegeResponse,
};

use super::war::{heard, INNER_GATE};
use super::*;
use crate::features::siege::applications::{clear, schedule, times};
use crate::features::siege::calendar::{look, set_plan, take_applications, Plan};
use crate::features::siege::defenders;
use crate::features::siege::war::{begin, end, is_on};
use crate::features::testing::client::answer;
use crate::features::testing::steps;
use crate::tick::STEPS_PER_SECOND;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
/// Sunday, 3 January 2027, 0:00.
const SUNDAY: u64 = 1_798_934_400;

/// By the side of an application.
const ATTACK: u8 = 0;
const DEFENCE: u8 = 1;

/// Applications from Tuesday to Saturday, and the war on Sunday at 19:00 for two hours.
fn planned() -> (World, [(SessionId, u32); 2]) {
    let (mut world, cast) = town();
    let plan = "applications\tTue\t00:00\t7200\nwar\tSun\t19:00\t120";
    set_plan(&mut world, plan.parse().unwrap());
    (world, cast)
}

/// What `session` hears at the first look at the plan after `now`.
fn hears(world: &mut World, session: SessionId, now: u64) -> Vec<(u16, Vec<u8>)> {
    look(world, now);
    told(world, session)
}

#[test]
fn the_plan_opens_and_ends_the_applications_and_begins_the_war() {
    let (mut world, [(hero, _), _]) = planned();
    let monday = SUNDAY - 6 * DAY;
    assert_eq!(hears(&mut world, hero, monday), []);
    let opens = [update(SiegeUpdate::ApplicationsOpen)];
    assert_eq!(hears(&mut world, hero, monday + DAY), opens);
    assert_eq!(hears(&mut world, hero, monday + 2 * DAY), []);
    let ends = [update(SiegeUpdate::ApplicationsEnded)];
    assert_eq!(hears(&mut world, hero, SUNDAY), ends);
    let war = SUNDAY + 19 * HOUR;
    assert_eq!(hears(&mut world, hero, war - 30 * MINUTE - 1), []);
    let soon = [update(SiegeUpdate::WarInThirtyMinutes)];
    assert_eq!(hears(&mut world, hero, war - 30 * MINUTE), soon);
    assert!(!is_on(&world));
    let begins = update(SiegeUpdate::WarBegins);
    assert_eq!(hears(&mut world, hero, war), [begins]);
    assert!(end(&mut world));
    look(&mut world, war + MINUTE);
    assert!(!is_on(&world), "who ended it by hand has the last word");
}

fn at(month: u8, day: u8, hour: u8) -> PlanTime {
    PlanTime {
        month,
        day,
        hour,
        minute: 0,
    }
}

/// The week turns on Sunday, and nobody hears of that.
#[test]
fn the_plan_of_the_original_has_the_war_on_saturday_and_the_taxes_from_then_to_sunday_noon() {
    let (mut world, [(hero, _), _]) = town();
    set_plan(&mut world, Plan::default());
    let open = [SiegeUpdate::ApplicationsOpen, SiegeUpdate::TaxesOpen];
    assert_eq!(hears(&mut world, hero, SUNDAY - HOUR), open.map(update));
    assert_eq!(hears(&mut world, hero, SUNDAY), []);
    let closed = [update(SiegeUpdate::TaxesClosed)];
    assert_eq!(hears(&mut world, hero, SUNDAY + 12 * HOUR), closed);
    let next = SiegeDone::Application {
        war_begins: at(1, 9, 18),
        war_ends: at(1, 9, 20),
        applications_open: at(1, 3, 0),
        applications_close: at(1, 10, 0),
        own: None,
    };
    assert_eq!(times(&world, 1, SUNDAY), next);
}

/// Ten minutes before its end.
#[test]
fn a_server_that_starts_in_a_war_goes_on_with_the_rest_of_it() {
    let (mut world, _) = planned();
    look(&mut world, SUNDAY + 20 * HOUR + 50 * MINUTE);
    // From here on the clock of the machine has no say in it.
    set_plan(&mut world, "".parse().unwrap());
    steps(&mut world, 10 * MINUTE * STEPS_PER_SECOND - 1);
    assert!(is_on(&world));
    steps(&mut world, 1);
    assert!(!is_on(&world));
}

/// Eight characters in the town without a guild, Hero, Kiro and Zoe in front.
pub(super) fn crowd() -> (World, Vec<(SessionId, u32)>) {
    crowd_in(refdata())
}

pub(super) fn crowd_in(refdata: RefData) -> (World, Vec<(SessionId, u32)>) {
    let names = ["Hero", "Kiro", "Zoe", "Nemo", "Ada", "Ben", "Cleo", "Dan"];
    let cast = names.map(|name| rich(name, 970.0));
    shard(refdata, |_| {}, cast.into())
}

/// The character of `who` comes into the guild of `master`.
pub(super) fn joins(world: &mut World, master: SessionId, (session, unique_id): (SessionId, u32)) {
    send(world, master, GuildInviteRequest { unique_id });
    answer(world, session, &[1, 1]);
}

/// The guild of `who`, its master, comes into the union of the guild of `master`.
pub(super) fn allies(world: &mut World, master: SessionId, who: (SessionId, u32)) {
    let target_unique_id = who.1;
    send(world, master, UnionInviteRequest { target_unique_id });
    answer(world, who.0, &[1, 1]);
}

/// The guild of `master` comes from level 1 to level 3, and the last gold goes for it.
pub(super) fn rises(world: &mut World, (session, uid): (SessionId, u32)) {
    let character = &mut world.player_mut(uid).unwrap().character;
    (character.gold, character.skill_points) = (12_000_000, 55_800);
    send(world, session, GuildDonateRequest { amount: 55_800 });
    let npc_unique_id = npc(world, GENERAL);
    select(world, session, npc_unique_id);
    for _ in 0..2 {
        send(world, session, GuildPromoteRequest { npc_unique_id });
    }
}

/// `session` asks this NPC, and what its client is told then.
pub(super) fn asks(
    world: &mut World,
    session: SessionId,
    ref_id: u32,
    ask: SiegeAsk,
) -> Vec<(u16, Vec<u8>)> {
    let target = npc(world, ref_id);
    select(world, session, target);
    world.take_frames(session);
    send(world, session, SiegeRequest { target, ask });
    frames(world, session)
}

fn applies(fortress_id: u32, side: u8) -> SiegeAsk {
    SiegeAsk::Apply { fortress_id, side }
}

fn withdraws(fortress_id: u32) -> SiegeAsk {
    let side = LastByte(Some(ATTACK));
    SiegeAsk::Withdraw { fortress_id, side }
}

pub(super) fn answered(answer: SiegeResponse) -> (u16, Vec<u8>) {
    wire(Packet::SiegeResponse(answer))
}

pub(super) fn refused(ask: u8, error_code: u16) -> [(u16, Vec<u8>); 1] {
    [answered(SiegeResponse::Refused { ask, error_code })]
}

/// Each step clears away what the one before was refused for, in the original's order
/// [F OpenVSRO, e404152d5]. Kiro asks first, and then Hero, the master of his guild.
#[test]
fn an_application_is_refused_for_the_first_thing_that_is_wrong() {
    let (mut world, cast) = crowd();
    let [hero, kiro, zoe] = [cast[0], cast[1], cast[2]];
    let wrong = applies(3, DEFENCE);
    let why = |world: &mut World, npc, ask| asks(world, kiro.0, npc, ask);
    assert_eq!(why(&mut world, GENERAL, wrong.clone()), refused(7, 0x2814));
    take_applications(&mut world, true);
    assert_eq!(why(&mut world, GENERAL, wrong), refused(7, 3));
    let defends = applies(1, DEFENCE);
    assert_eq!(
        why(&mut world, GENERAL, defends.clone()),
        refused(7, 0x283A)
    );
    let bandits = applies(6, DEFENCE);
    assert_eq!(why(&mut world, OFFICIAL, bandits), refused(7, 0x283A));
    assert_eq!(
        why(&mut world, OFFICIAL, defends.clone()),
        refused(7, 0x280B)
    );
    founds(&mut world, hero.0, "Reds");
    joins(&mut world, hero.0, kiro);
    give(&mut world, 6, hero.1);
    assert_eq!(
        why(&mut world, OFFICIAL, defends.clone()),
        refused(7, 0x2811)
    );
    founds(&mut world, zoe.0, "Blues");
    give(&mut world, 6, zoe.1);
    assert_eq!(why(&mut world, OFFICIAL, defends), refused(7, 0x2812));
    let attacks = applies(1, ATTACK);
    assert_eq!(
        why(&mut world, OFFICIAL, attacks.clone()),
        refused(7, 0x2807)
    );

    let why = |world: &mut World| asks(world, hero.0, OFFICIAL, attacks.clone());
    assert_eq!(why(&mut world), refused(7, 0x280C));
    rises(&mut world, hero);
    assert_eq!(why(&mut world), refused(7, 0x280D));
    for member in &cast[3..8] {
        joins(&mut world, hero.0, *member);
    }
    assert_eq!(why(&mut world), refused(7, 0x280F));
    let has = |world: &mut World, gold| world.player_mut(hero.1).unwrap().character.gold = gold;
    has(&mut world, 1_000_005);
    drop_frames(&mut world, &cast);
    let (fortress_id, side) = (1, ATTACK);
    let applied = update(SiegeUpdate::Applied { fortress_id, side });
    let gold = CharacterPointsUpdate::Gold {
        amount: 5,
        display: 0,
    };
    let done = [
        answered(SiegeResponse::Done(SiegeDone::Applied {
            fortress_id,
            side,
        })),
        wire(Packet::CharacterPointsUpdate(gold)),
        applied.clone(),
    ];
    assert_eq!(why(&mut world), done);
    assert_eq!(told(&mut world, kiro.0), [applied]);
    assert_eq!(told(&mut world, zoe.0), []);
    has(&mut world, 1_000_000);
    assert_eq!(why(&mut world), refused(7, 0x2810));
}

/// As [`an_application_is_refused_for_the_first_thing_that_is_wrong`]. What the guild has paid is
/// gone.
#[test]
fn an_application_is_taken_back_once_nothing_is_wrong_any_more() {
    let (mut world, cast) = crowd();
    let [hero, kiro, zoe] = [cast[0], cast[1], cast[2]];
    let why = |world: &mut World, npc, fortress| asks(world, kiro.0, npc, withdraws(fortress));
    assert_eq!(why(&mut world, GENERAL, 3), refused(8, 0x2814));
    take_applications(&mut world, true);
    assert_eq!(why(&mut world, GENERAL, 3), refused(8, 3));
    assert_eq!(why(&mut world, GENERAL, 1), refused(8, 0x283B));
    assert_eq!(why(&mut world, OFFICIAL, 1), refused(8, 0x280B));
    founds(&mut world, hero.0, "Reds");
    joins(&mut world, hero.0, kiro);
    give(&mut world, 1, hero.1);
    assert_eq!(why(&mut world, OFFICIAL, 1), refused(8, 0x2807));

    let why = |world: &mut World| asks(world, hero.0, OFFICIAL, withdraws(1));
    assert_eq!(why(&mut world), refused(8, 0x2811));
    founds(&mut world, zoe.0, "Blues");
    give(&mut world, 1, zoe.1);
    assert_eq!(why(&mut world), refused(8, 0x2813));
    assert!(apply(&mut world, 6, hero.1));
    assert_eq!(why(&mut world), refused(8, 3));
    clear(&mut world);
    assert!(apply(&mut world, 1, hero.1));
    drop_frames(&mut world, &cast);
    let (fortress_id, side) = (1, ATTACK);
    let gone = update(SiegeUpdate::Withdrawn { fortress_id, side });
    let done = SiegeDone::Withdrawn { fortress_id, side };
    let done = [answered(SiegeResponse::Done(done)), gone.clone()];
    assert_eq!(why(&mut world), done);
    assert_eq!(told(&mut world, kiro.0), [gone]);
    assert_eq!(why(&mut world), refused(8, 0x2813));
}

/// The war of this week is the next one until it is over.
#[test]
fn the_official_says_when_the_wars_are_and_who_has_applied() {
    let (mut world, [(_, hero), (kiro, _)]) = planned();
    let schedule_of = |fortress_id| SiegeAsk::Schedule { fortress_id };
    assert_eq!(
        asks(&mut world, kiro, OFFICIAL, schedule_of(3)),
        refused(5, 3)
    );
    let none = asks(&mut world, kiro, OFFICIAL, SiegeAsk::Application);
    assert_eq!(none, refused(6, 0x280B));

    let war = |month, day| PlanDate {
        month,
        day,
        weekday: 0,
        hour: 19,
        minute: 0,
    };
    let dates = |previous, next, attack_applied| SiegeDone::Schedule {
        previous,
        next,
        attack_applied,
    };
    let last = SUNDAY + 21 * HOUR - 1;
    let this_week = dates(war(12, 27), war(1, 3), 0);
    assert_eq!(schedule(&world, 1, last), Ok(this_week));
    let next_week = dates(war(1, 3), war(1, 10), 0);
    assert_eq!(schedule(&world, 1, last + 1), Ok(next_week.clone()));
    assert!(apply(&mut world, 1, hero));
    let attacked = dates(war(1, 3), war(1, 10), 1);
    assert_eq!(schedule(&world, 1, last + 1), Ok(attacked));
    assert_eq!(schedule(&world, 6, last + 1), Ok(next_week));

    let own = OwnApplication {
        fortress_id: 1,
        side: ATTACK,
    };
    let of_reds = SiegeDone::Application {
        war_begins: at(1, 3, 19),
        war_ends: at(1, 3, 21),
        applications_open: at(12, 29, 0),
        applications_close: at(1, 3, 0),
        own: Some(own),
    };
    assert_eq!(times(&world, 1, last), of_reds);
}

#[test]
fn who_comes_into_the_world_hears_that_guilds_apply_and_for_what_his_own_has() {
    let (mut world, [(hero, hero_uid), _]) = town();
    assert!(apply(&mut world, 1, hero_uid));
    take_applications(&mut world, true);
    world.take_frames(hero);
    teleport(&mut world, hero, 969.0, 1419.0);
    let [SiegeUpdate::Fortresses {
        own_fortress,
        phases,
        ..
    }] = heard(&mut world, hero)[..]
    else {
        panic!("he hears of all fortresses once");
    };
    assert_eq!((own_fortress, phases), (1, 2));
}

/// Kiro's guild has not applied, and Zoe's for the fortress of the bandits. Both are in the town.
#[test]
fn only_the_holder_and_who_has_applied_come_into_a_fortress_in_the_war() {
    let (mut world, [(_, hero), kiro, zoe, nemo]) = siege();
    let [kiro, zoe, _] =
        [kiro, zoe, nemo].map(|(session, _)| teleport(&mut world, session, 975.0, 1419.0));
    clear(&mut world);
    assert!(apply(&mut world, 6, zoe));
    assert!(begin(&mut world, 60));
    let barred = |world: &World| [hero, kiro, zoe].map(|uid| world.gate_barred(uid, INNER_GATE));
    let not_in_it = Some(0x1C1C);
    assert_eq!(barred(&world), [None, not_in_it, not_in_it]);
    assert!(apply(&mut world, 1, kiro));
    assert_eq!(barred(&world), [None, None, not_in_it]);
}

/// Kiro's guild has applied, and Zoe's has not. Both are in the union of the holder.
#[test]
fn a_guild_of_the_holders_union_defends_the_fortress_once_it_has_applied() {
    let (mut world, cast) = crowd();
    let [hero, kiro, zoe] = [cast[0], cast[1], cast[2]];
    for (who, guild) in [(hero, "Reds"), (kiro, "Blues"), (zoe, "Greens")] {
        founds(&mut world, who.0, guild);
        rises(&mut world, who);
    }
    for ally in [kiro, zoe] {
        allies(&mut world, hero.0, ally);
    }
    give(&mut world, 1, hero.1);
    take_applications(&mut world, true);
    drop_frames(&mut world, &cast);
    let attacks = asks(&mut world, kiro.0, OFFICIAL, applies(1, ATTACK));
    assert_eq!(attacks, refused(7, 0x2812));
    assert!(apply(&mut world, 1, kiro.1));
    let (fortress_id, side) = (1, DEFENCE);
    let applied = update(SiegeUpdate::Applied { fortress_id, side });
    assert_eq!(told(&mut world, kiro.0), [applied]);
    assert_eq!(defenders(&world, 1), [1, 2]);
    let defend = [hero, kiro, zoe].map(|who| defends(&world, who.1, 1));
    assert_eq!(defend, [true, true, false]);
}

/// Hero is there five seconds after the war has begun, and Kiro comes back later.
#[test]
fn who_is_in_a_fortress_in_the_war_hears_which_guilds_defend_it() {
    let (mut world, [(hero, _), (kiro, _), ..]) = siege();
    begin(&mut world, 60);
    steps(&mut world, 5 * STEPS_PER_SECOND - 1);
    let reds = update(SiegeUpdate::Defenders {
        fortress_id: 1,
        guilds: vec![1],
    });
    assert!(!told(&mut world, hero).contains(&reds));
    steps(&mut world, 1);
    assert!(told(&mut world, hero).contains(&reds));
    let uid = arrive(&mut world, kiro);
    assert!(!told(&mut world, kiro).contains(&reds), "it is in the town");
    goes_in(&mut world, (kiro, uid));
    assert!(told(&mut world, kiro).contains(&reds));
}

#[test]
fn an_application_outlasts_the_server_but_not_the_war() {
    let (mut world, [(_, hero), _]) = town();
    assert!(apply(&mut world, 1, hero));
    world.step();
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (_, hero) = enter(&mut world, "Hero");
    assert!(!apply(&mut world, 1, hero), "it has one");
    begin(&mut world, 60);
    end(&mut world);
    assert!(apply(&mut world, 1, hero));
}
