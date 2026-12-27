//! The jobs in-process: Hero and Kiro by a master of the traders and one of the
//! hunters.

use packets::agent::entity_spawn::SpawnKind;
use packets::agent::job::{
    job_error, Job, JobAliasRequest, JobAliasResponse, JobHistoryRequest, JobHistoryResponse,
    JobJoinRequest, JobJoinResponse, JobLeaveRequest, JobLeaveResponse, JobProgress,
    JOB_ALIAS_CHECK, JOB_ALIAS_TAKE,
};
use packets::agent::prelude::CharacterPointsUpdate;
use packets::Packet;

use super::{Careers, BEGINNER};
use crate::features::testing::{
    character, enter, frames, loading, npc, npc_row, on_store, own_record, record, send, shard,
    wire,
};
use crate::refdata::RefData;
use crate::store::{AccountId, Character};
use crate::world::{SessionId, World};

type Frame = (u16, Vec<u8>);

const TRADERS: u32 = 2027;
const HUNTERS: u32 = 2020;

fn refdata() -> RefData {
    let mut refdata = RefData::default();
    for (id, name) in [(TRADERS, "NPC_CH_DOCTOR"), (HUNTERS, "NPC_CH_GENARAL_SW")] {
        refdata.add_characters(&npc_row(id, name)).unwrap();
        let row = format!("{id}\t25000\t980.0\t0.0\t1419.0\r\n");
        refdata.add_npcs(&row).unwrap();
    }
    refdata
}

/// Hero and Kiro at level 22 with 2000000 gold each, whose ids in the store are 1
/// and 2.
fn town() -> (World, SessionId, SessionId) {
    let rich = |name| Character {
        level: 22,
        max_level: 22,
        gold: 2_000_000,
        ..character(name, 969.0, 1419.0)
    };
    let (world, entered) = shard(refdata(), |_| {}, vec![rich("Hero"), rich("Kiro")]);
    let [(hero, _), (kiro, _)] = entered.try_into().expect("two came in");
    (world, hero, kiro)
}

/// What `session` is told on `request`.
fn answer(world: &mut World, session: SessionId, request: impl Into<Packet>) -> Vec<Frame> {
    send(world, session, request);
    frames(world, session)
}

/// 0x70E1 to the master of the model `master`.
fn join(world: &mut World, session: SessionId, master: u32, job: Job) -> Vec<Frame> {
    let npc_unique_id = npc(world, master);
    let job = job as u8;
    answer(world, session, JobJoinRequest { npc_unique_id, job })
}

fn leave(world: &mut World, session: SessionId, master: u32) -> Vec<Frame> {
    let npc_unique_id = npc(world, master);
    answer(world, session, JobLeaveRequest { npc_unique_id })
}

/// 0x70E3 to the master of the traders.
fn ask(world: &mut World, session: SessionId, kind: u8, alias: &str) -> Vec<Frame> {
    let request = JobAliasRequest {
        npc_unique_id: npc(world, TRADERS),
        kind,
        alias: alias.into(),
    };
    answer(world, session, request)
}

fn take(world: &mut World, session: SessionId, alias: &str) -> Vec<Frame> {
    ask(world, session, JOB_ALIAS_TAKE, alias)
}

fn history(world: &mut World, session: SessionId) -> Vec<Frame> {
    let npc_unique_id = npc(world, TRADERS);
    answer(world, session, JobHistoryRequest { npc_unique_id })
}

/// The gold a character has left, then what it paid it for.
fn paid(amount: u64, answer: impl Into<Packet>) -> Vec<Frame> {
    let gold = CharacterPointsUpdate::Gold { amount, display: 0 };
    vec![wire(gold), wire(answer)]
}

fn joined(job: Job, JobProgress { level, experience }: JobProgress) -> JobJoinResponse {
    let job = job as u8;
    JobJoinResponse::Joined {
        job,
        level,
        experience,
    }
}

fn not_joined(code: u16) -> Vec<Frame> {
    vec![wire(JobJoinResponse::Refused { code })]
}

fn granted(alias: &str) -> JobAliasResponse {
    let (kind, alias) = (JOB_ALIAS_TAKE, alias.into());
    JobAliasResponse::Granted { kind, alias }
}

fn not_named(code: u16, alias: &str) -> Vec<Frame> {
    let (kind, alias) = (JOB_ALIAS_TAKE, alias.into());
    vec![wire(JobAliasResponse::Refused { code, kind, alias })]
}

/// 5000 gold for each of the two levels above 20.
#[test]
fn a_master_takes_who_is_far_enough_and_pays() {
    let (mut world, hero, kiro) = town();
    let nobody = JobJoinRequest {
        npc_unique_id: 0,
        job: 1,
    };
    assert_eq!(answer(&mut world, hero, nobody), not_joined(3));
    let other = join(&mut world, hero, HUNTERS, Job::Trader);
    assert_eq!(other, not_joined(job_error::OTHER_GUILD));
    let hired = join(&mut world, hero, HUNTERS, Job::Hunter);
    assert_eq!(hired, paid(1_990_000, joined(Job::Hunter, BEGINNER)));
    let again = join(&mut world, hero, TRADERS, Job::Trader);
    assert_eq!(again, not_joined(job_error::HAS_JOB));

    let uid = world.uid(kiro).unwrap();
    for (level, gold, code) in [
        (19, 2_000_000, job_error::LEVEL_TOO_LOW),
        (22, 9_999, job_error::NOT_ENOUGH_GOLD),
    ] {
        world.act(|world| {
            let character = &mut world.player_mut(uid).unwrap().character;
            (character.level, character.gold) = (level, gold);
        });
        let refused = join(&mut world, kiro, TRADERS, Job::Trader);
        assert_eq!(refused, not_joined(code));
    }
}

/// Hero comes to level 3 as a trader. A week after it left, which the test skips,
/// it goes on from there.
#[test]
fn who_leaves_waits_a_week_and_goes_on_where_it_was() {
    let (mut world, hero, _) = town();
    let left = |code| vec![wire(JobLeaveResponse::Refused { code })];
    assert_eq!(leave(&mut world, hero, TRADERS), left(job_error::NO_JOB));
    join(&mut world, hero, TRADERS, Job::Trader);
    let none = JobHistoryResponse::Refused {
        code: job_error::NO_FORMER_JOB,
    };
    assert_eq!(history(&mut world, hero), [wire(none)]);
    let far = JobProgress {
        level: 3,
        experience: 50,
    };
    world.act(|world| {
        let careers = &mut world.state_mut::<Careers>().0;
        *careers.get_mut(1).unwrap().progress_in(Job::Trader) = far;
    });

    assert_eq!(
        leave(&mut world, hero, HUNTERS),
        left(job_error::OTHER_GUILD)
    );
    let gone = leave(&mut world, hero, TRADERS);
    assert_eq!(gone, [wire(JobLeaveResponse::Left)]);
    let known = JobHistoryResponse::Known {
        trader: far,
        thief: JobProgress::default(),
        hunter: JobProgress::default(),
    };
    assert_eq!(history(&mut world, hero), [wire(known)]);
    let early = join(&mut world, hero, TRADERS, Job::Trader);
    assert_eq!(early, not_joined(job_error::LEFT_LATELY));

    world.act(|world| {
        let careers = &mut world.state_mut::<Careers>().0;
        careers.get_mut(1).unwrap().barred_until = 0;
    });
    let back = join(&mut world, hero, TRADERS, Job::Trader);
    assert_eq!(back, paid(1_980_000, joined(Job::Trader, far)));
}

/// Another alias costs 50000 gold for each of the 22 levels.
#[test]
fn the_first_alias_is_free_and_nobody_else_gets_it() {
    let (mut world, hero, kiro) = town();
    let early = take(&mut world, hero, "Fox");
    assert_eq!(early, not_named(job_error::NO_JOB, "Fox"));
    for session in [hero, kiro] {
        join(&mut world, session, TRADERS, Job::Trader);
    }
    for bad in ["F", "Fox!", "ThirteenChars"] {
        let refused = take(&mut world, hero, bad);
        assert_eq!(refused, not_named(job_error::NO_ALIAS, bad));
    }
    let (kind, alias) = (JOB_ALIAS_CHECK, String::from("Fox"));
    for session in [hero, kiro] {
        let free = JobAliasResponse::Granted {
            kind,
            alias: alias.clone(),
        };
        assert_eq!(ask(&mut world, session, kind, "Fox"), [wire(free)]);
    }

    assert_eq!(
        take(&mut world, hero, "Fox"),
        paid(1_990_000, granted("Fox"))
    );
    let taken = take(&mut world, kiro, "fox");
    assert_eq!(taken, not_named(job_error::ALIAS_TAKEN, "fox"));
    let named = take(&mut world, kiro, "Hero");
    assert_eq!(named, not_named(job_error::NAME_TAKEN, "Hero"));
    assert_eq!(
        take(&mut world, hero, "Wolf"),
        paid(890_000, granted("Wolf"))
    );
    let poor = take(&mut world, hero, "Bear");
    assert_eq!(poor, not_named(job_error::NOT_ENOUGH_GOLD, "Bear"));
    assert_eq!(
        take(&mut world, kiro, "Fox"),
        paid(1_990_000, granted("Fox"))
    );
}

/// The next server finds Hero as a trader called Fox, and tells Hero so and Kiro.
/// The store would refuse to erase Hero with a row of the jobs left.
#[test]
fn a_job_outlives_the_server_and_goes_with_the_character() {
    let (mut world, hero, _) = town();
    join(&mut world, hero, TRADERS, Job::Trader);
    take(&mut world, hero, "Fox");

    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (kiro, _) = enter(&mut world, "Kiro");
    let hero = loading(&mut world, "Hero");
    let sent = frames(&mut world, hero);
    let job = own_record(&world, &sent).job.expect("a job block");
    let of_job = (job.job_name.as_str(), job.job_type, job.job_level);
    assert_eq!(of_job, ("Fox", 1, 1));
    world.receive(hero, 0x3012, Default::default());
    let uid = world.uid(hero).unwrap();
    let SpawnKind::Player { bytes, .. } = record(&mut world, kiro, uid).kind else {
        panic!("a player");
    };
    assert_eq!((bytes.job, bytes.job_level), (1, 1));

    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(hero);
    world.act(|world| world.erase_character(AccountId(1), &character));
    assert_eq!(world.state::<Careers>().0.iter().count(), 0);
}
