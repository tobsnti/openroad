//! The jobs in-process: Hero and Kiro by a master of the traders and one of the
//! hunters.

mod log;
mod rival;

use packets::agent::cape::CapeRequest;
use packets::agent::character_data::ItemTypeData;
use packets::agent::entity_spawn::SpawnKind;
use packets::agent::ingame::{CharacterDied, LogoutRequest, TeleportRequest, TeleportResponse};
use packets::agent::inventory::{InventoryMoveRequest, InventoryOperationRequest};
use packets::agent::job::{
    job_error, safe_trade, Job, JobAliasRequest, JobAliasResponse, JobEarningsRow,
    JobHistoryRequest, JobHistoryResponse, JobJoinRequest, JobJoinResponse, JobLeaveRequest,
    JobLeaveResponse, JobLevelRow, JobProgress, JobProgressUpdate, JobRanking, JobRankingRequest,
    JobRankingResponse, JobRewardRequest, JobRewardResponse, SafeTradeUpdate, JOB_ALIAS_CHECK,
    JOB_ALIAS_TAKE, JOB_RANKING_EARNINGS, JOB_RANKING_LEVEL, JOB_REWARD_ASK, JOB_REWARD_TAKE,
};
use packets::agent::party::{PartyMatchCreationRequest, PARTY_PURPOSE_HUNTING};
use packets::agent::prelude::{CharacterPointsUpdate, MovementRequest};
use packets::Packet;

use super::earnings::{this_week, Earnings};
use super::experience::gain;
use super::reward::{give, Pot, Pots};
use super::safe_trade::SafeTrade;
use super::{career, earned, has_job, pot, set_career, Career, Careers, BEGINNER};
use crate::clock::today;
use crate::features::combat::api::engage;
use crate::features::testing::scene::TRADE_GOOD;
use crate::features::testing::transport::{add_transport, SUITS};
use crate::features::testing::{
    character, enter, found_party, frames, loading, npc, npc_row, of, on_store, own_record, record,
    row, send, shard, steps, wire, REGION,
};
use crate::held::held_item;
use crate::placed::{lay, Dropped};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::{AccountId, Character, Item};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

type Frame = (u16, Vec<u8>);

const TRADERS: u32 = 2027;
const HUNTERS: u32 = 2020;
const KISAENG: u32 = 2046;
const TRADERS_SUIT: u32 = 2160;
const HUNTERS_SUIT: u32 = 2170;
/// A trader's suits for level 20 and level 1 of the job, which its masters sell, and for level
/// 40 and level 3 of the job.
const SOLD_SUIT: u32 = 8986;
const BETTER_SUIT: u32 = 9108;
/// The worn slot of both.
const SUIT: u8 = 8;
const TEN_SECONDS: u64 = 10 * STEPS_PER_SECOND;

/// What the levels 1, 2 and 7 of a job need stands in the last column.
const LEVELS: &str = "\
    1\t118\t1\t0\t0\t24\t10\r\n\
    2\t470\t1\t0\t0\t24\t20\r\n\
    7\t9999\t5\t0\t0\t24\t30\r\n";

/// The way of the kisaeng into the thieves' den (`teleportdata.txt:7-8`,
/// `teleportlink.txt:9`).
const TELEPORTERS: [&str; 3] = [
    "1\t7\tGATE_NPC_CH_KISAENG6\t2046\tSN_ZONE_25022\t0\t0\t0\t0\t0\t0\t0\t1\n\
     1\t8\tGATE_TD\t2197\tSN_ZONE_25022\t24758\t760\t-28\t900\t80\t0\t1\t1\n",
    "1\t7\t8\t0\t0\t0\t0\t2\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\n",
    "",
];

fn refdata() -> RefData {
    let mut refdata = RefData::default();
    refdata.add_teleports(TELEPORTERS).unwrap();
    for (id, name) in [
        (TRADERS, "NPC_CH_DOCTOR"),
        (HUNTERS, "NPC_CH_GENARAL_SW"),
        (KISAENG, "NPC_CH_KISAENG6"),
    ] {
        refdata.add_characters(&npc_row(id, name)).unwrap();
        let row = format!("{id}\t25000\t980.0\t0.0\t1419.0\r\n");
        refdata.add_npcs(&row).unwrap();
    }
    for (id, [a, b, c]) in [
        (TRADERS_SUIT, ["1", "7", "1"]),
        (HUNTERS_SUIT, ["1", "7", "3"]),
        (TRADE_GOOD, ["3", "8", "1"]),
    ] {
        let (id, type_ids) = (id.to_string(), [(9, "3"), (10, a), (11, b), (12, c)]);
        let for_all = [(1, id.as_str()), (14, "3"), (57, "1"), (58, "2")];
        let columns = [type_ids, for_all].concat();
        refdata.add_items(&row(160, &columns)).unwrap();
    }
    for (id, [level, of_the_job]) in [(SOLD_SUIT, ["20", "1"]), (BETTER_SUIT, ["40", "3"])] {
        let id = id.to_string();
        let is = [(1, &*id), (9, "3"), (10, "1"), (11, "7"), (12, "1")];
        let takes = [(32, "1"), (33, level), (34, "2"), (35, of_the_job)];
        let for_all = [(14, "3"), (57, "1"), (58, "2")];
        let columns = [&is[..], &takes, &for_all].concat();
        refdata.add_items(&row(160, &columns)).unwrap();
    }
    refdata.add_levels(LEVELS).unwrap();
    refdata
}

/// Hero and Kiro at level 22 with 2000000 gold and two suits each, whose ids in the
/// store are 1 and 2.
fn town() -> (World, SessionId, SessionId) {
    town_with(|_| {})
}

fn town_with(extra: fn(&mut Registrar)) -> (World, SessionId, SessionId) {
    let rich = |name| Character {
        level: 22,
        max_level: 22,
        gold: 2_000_000,
        bag: vec![Item::one(13, TRADERS_SUIT), Item::one(14, HUNTERS_SUIT)],
        ..character(name, 969.0, 1419.0)
    };
    let (world, entered) = shard(refdata(), extra, vec![rich("Hero"), rich("Kiro")]);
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

/// 0x70E5 to the master of the model `master`.
fn reward(world: &mut World, session: SessionId, master: u32, kind: u8) -> Vec<Frame> {
    let npc_unique_id = npc(world, master);
    let request = JobRewardRequest {
        npc_unique_id,
        kind,
    };
    answer(world, session, request)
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

/// 0x7034 op 0.
fn shift(world: &mut World, session: SessionId, source: u8, target: u8) -> Vec<Frame> {
    let request = InventoryMoveRequest {
        source,
        target,
        amount: 1,
    };
    answer(world, session, InventoryOperationRequest::Move(request))
}

fn not_shifted(code: u16) -> Vec<Frame> {
    vec![(0xB034, [&[2], &code.to_le_bytes()[..]].concat())]
}

/// Hero is a trader called Fox.
fn fox() -> (World, SessionId, SessionId) {
    let (mut world, hero, kiro) = town();
    join(&mut world, hero, TRADERS, Job::Trader);
    take(&mut world, hero, "Fox");
    frames(&mut world, kiro);
    (world, hero, kiro)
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

#[test]
fn a_suit_goes_on_and_off_in_ten_seconds() {
    let (mut world, hero, kiro) = fox();
    let uid = world.uid(hero).unwrap();
    let no_safe_trade = wire(SafeTradeUpdate::Off {
        why: safe_trade::NONE,
    });
    let begins = [(0x3041, of(uid, &[2, 2, 10]))];
    for (from, to, shown) in [(13, SUIT, 0x3038), (SUIT, 20, 0x3039)] {
        assert_eq!(shift(&mut world, hero, from, to), begins);
        assert_eq!(frames(&mut world, kiro), begins);
        steps(&mut world, TEN_SECONDS - 1);
        let told = frames(&mut world, hero);
        assert!(told.iter().all(|(opcode, _)| *opcode != 0xB034));
        world.step();
        let moved = (0xB034, vec![1, 0, from, to, 1, 0, 0]);
        let told = frames(&mut world, hero);
        assert_eq!(told.last(), Some(&moved));
        assert_eq!(told.contains(&no_safe_trade), from == SUIT);
        let told = frames(&mut world, kiro);
        assert!(told.iter().any(|(opcode, _)| *opcode == shown));
        steps(&mut world, TEN_SECONDS);
        for session in [hero, kiro] {
            frames(&mut world, session);
        }
    }
}

#[test]
fn a_suit_stays_on_for_ten_seconds_once_it_is() {
    let (mut world, hero, _) = fox();
    let uid = world.uid(hero).unwrap();
    shift(&mut world, hero, 13, SUIT);
    for (wait, told) in [
        (TEN_SECONDS, not_shifted(0x1847)),
        (TEN_SECONDS - 1, not_shifted(0x1847)),
        (1, vec![(0x3041, of(uid, &[2, 2, 10]))]),
    ] {
        steps(&mut world, wait);
        frames(&mut world, hero);
        assert_eq!(shift(&mut world, hero, SUIT, 20), told);
    }
}

/// The suit that its masters sell is for whoever has the job, a better one for who came
/// further in it.
#[test]
fn a_suit_may_take_a_level_of_the_job() {
    for (suit, level, fits) in [
        (SOLD_SUIT, 1, true),
        (BETTER_SUIT, 2, false),
        (BETTER_SUIT, 3, true),
    ] {
        let (mut world, hero, _) = fox();
        let uid = world.uid(hero).unwrap();
        let progress = JobProgress {
            level,
            experience: 0,
        };
        has_job(&mut world, uid, Job::Trader, progress);
        let c = &mut world.player_mut(uid).unwrap().character;
        c.level = 40;
        c.bag.push(Item::one(15, suit));
        let told = if fits {
            vec![(0x3041, of(uid, &[2, 2, 10]))]
        } else {
            not_shifted(0x18A3)
        };
        assert_eq!(shift(&mut world, hero, 15, SUIT), told);
    }
}

#[test]
fn who_walks_does_not_get_into_its_suit() {
    let (mut world, hero, _) = fox();
    let uid = world.uid(hero).unwrap();
    shift(&mut world, hero, 13, SUIT);
    let goal = MovementRequest::ToLocation {
        region: REGION,
        x: 989,
        y: 0,
        z: 1419,
    };
    let told = answer(&mut world, hero, goal);
    assert!(told.contains(&(0x3042, of(uid, &[0]))));
    steps(&mut world, TEN_SECONDS);
    assert!(world.player(uid).unwrap().character.equipment.is_empty());
}

/// Nobody changes its suit in a party, nor while it looks for the members of one.
#[test]
fn who_has_a_party_does_not_get_into_its_suit() {
    for looks_for_one in [false, true] {
        let (mut world, hero, kiro) = fox();
        if looks_for_one {
            let entry = PartyMatchCreationRequest {
                party_number: 0,
                unknown: 0,
                setup: 0,
                purpose: PARTY_PURPOSE_HUNTING,
                level_min: 1,
                level_max: 100,
                title: String::from("Come"),
            };
            send(&mut world, hero, entry);
        } else {
            let who = [hero, kiro].map(|session| (session, world.uid(session).unwrap()));
            found_party(&mut world, &who, 0);
        }
        frames(&mut world, hero);
        assert_eq!(shift(&mut world, hero, 13, SUIT), not_shifted(0x18A0));
    }
}

#[test]
fn a_fight_bars_the_way_out_of_a_suit_and_of_the_game() {
    let (mut world, hero, _) = fox();
    let uid = world.uid(hero).unwrap();
    shift(&mut world, hero, 13, SUIT);
    steps(&mut world, TEN_SECONDS);
    world.act(|world| engage(world, uid));
    frames(&mut world, hero);
    assert_eq!(shift(&mut world, hero, SUIT, 20), not_shifted(0x1848));
    let logout = answer(&mut world, hero, LogoutRequest { mode: 1 });
    assert_eq!(logout, [(0xB005, vec![2, 1, 8])]);
}

/// A trader, two thieves and a hunter in their suits, and one who wears none.
fn in_suits(extra: impl FnOnce(&mut Registrar)) -> (World, [u32; 5]) {
    let mut refdata = RefData::default();
    add_transport(&mut refdata, "1");
    let [trader, thief, hunter] = SUITS;
    let cast = [
        ("Hero", Some(trader)),
        ("Kiro", Some(thief)),
        ("Bela", Some(thief)),
        ("Rin", Some(hunter)),
        ("Zoe", None),
    ];
    let cast = cast.map(|(name, suit)| Character {
        equipment: Vec::from_iter(suit.map(|suit| Item::one(SUIT, suit))),
        ..character(name, 969.0, 1419.0)
    });
    let (world, entered) = shard(refdata, extra, cast.into());
    (world, [0, 1, 2, 3, 4].map(|at| entered[at].1))
}

/// The guilds of all are at war with each other here, but between two in suits these say it
/// [F OpenVSRO, e404152d5].
#[test]
fn a_suit_counts_before_a_war_of_guilds() {
    let at_war = |r: &mut Registrar| r.foes(CharacterDied::GUILD_WAR, |_, _, _| Some(true));
    let (world, [trader, thief, _, hunter, plain]) = in_suits(at_war);
    for (a, b, cause) in [
        (trader, thief, Some(CharacterDied::JOB)),
        (trader, hunter, None),
        (trader, plain, Some(CharacterDied::GUILD_WAR)),
    ] {
        assert_eq!([world.foes_by(a, b), world.foes_by(b, a)], [cause; 2]);
    }
}

/// In their suits a thief and who is none are enemies, without a cape.
#[test]
fn a_thief_is_the_enemy_of_the_traders_and_the_hunters() {
    let (world, [trader, thief, other, hunter, _]) = in_suits(|_| {});
    for (a, b, foes) in [
        (trader, thief, true),
        (thief, hunter, true),
        (trader, hunter, false),
        (thief, other, false),
    ] {
        assert_eq!([world.foes(a, b), world.foes(b, a)], [foes; 2]);
    }
}

/// Who belongs to the traders or the hunters is not let in, out of its suit too.
#[test]
fn the_den_is_closed_to_who_hunts_thieves() {
    for (job, code) in [
        (None, 1),
        (Some(Job::Thief), 1),
        (Some(Job::Trader), 0x1C18),
        (Some(Job::Hunter), 0x1C18),
    ] {
        let (mut world, hero, _) = town();
        let uid = world.uid(hero).unwrap();
        if let Some(job) = job {
            has_job(&mut world, uid, job, BEGINNER);
        }
        let to_the_den = TeleportRequest {
            npc_unique_id: npc(&world, KISAENG),
            kind: 2,
            destination_id: Some(8),
            extra: None,
        };
        let told = answer(&mut world, hero, to_the_den);
        assert_eq!(told[0], wire(TeleportResponse::Status { code }), "{job:?}");
    }
}

/// The suit of its own job, once it has an alias, and not over a cape. In the suit
/// it takes no cape, keeps its alias and stays in the guild.
#[test]
fn a_suit_is_for_who_has_the_job_and_an_alias() {
    let (mut world, hero, _) = town();
    let (other_job, no_alias) = (not_shifted(0x189E), not_shifted(0x189F));
    assert_eq!(shift(&mut world, hero, 13, SUIT), other_job);
    join(&mut world, hero, TRADERS, Job::Trader);
    assert_eq!(shift(&mut world, hero, 13, SUIT), no_alias);
    take(&mut world, hero, "Fox");
    assert_eq!(shift(&mut world, hero, 14, SUIT), other_job);
    assert_eq!(shift(&mut world, hero, 15, SUIT), not_shifted(0x1809));

    send(&mut world, hero, CapeRequest { cape: 1 });
    steps(&mut world, TEN_SECONDS);
    frames(&mut world, hero);
    assert_eq!(shift(&mut world, hero, 13, SUIT), not_shifted(0x18A3));
    send(&mut world, hero, CapeRequest { cape: 0 });
    steps(&mut world, TEN_SECONDS);
    shift(&mut world, hero, 13, SUIT);
    steps(&mut world, TEN_SECONDS);
    frames(&mut world, hero);
    assert_eq!(shift(&mut world, hero, 14, SUIT), not_shifted(0x1846));
    let no_cape = answer(&mut world, hero, CapeRequest { cape: 1 });
    assert_eq!(no_cape, [(0xB516, vec![2, 0x07, 0x80])]);
    let named = take(&mut world, hero, "Wolf");
    assert_eq!(named, not_named(job_error::IN_SUIT, "Wolf"));
    let code = job_error::IN_SUIT;
    let stays = [wire(JobLeaveResponse::Refused { code })];
    assert_eq!(leave(&mut world, hero, TRADERS), stays);
}

/// Here everybody has one.
#[test]
fn who_has_a_quest_for_a_shrine_stays_in_its_guild() {
    let (mut world, hero, _) = town_with(|r| r.shrine_quest(|_, _| true));
    join(&mut world, hero, TRADERS, Job::Trader);
    let code = job_error::ON_QUEST;
    let stays = [wire(JobLeaveResponse::Refused { code })];
    assert_eq!(leave(&mut world, hero, TRADERS), stays);
}

/// In the bag and on the ground a good bears the alias its buyer has now.
#[test]
fn a_good_bears_the_alias_of_who_bought_it() {
    let (mut world, hero, kiro) = fox();
    let good = Item {
        bought_by: 1,
        ..Item::new(15, TRADE_GOOD, 5)
    };
    let held = held_item(&good, &world).expect("a good is known");
    let ItemTypeData::TradeGood { buyer, .. } = held.data else {
        panic!("a good");
    };
    assert_eq!(buyer, "Fox");

    let uid = world.uid(hero).unwrap();
    let here = world.player(uid).unwrap().character.position;
    lay(&mut world, Dropped::Item(good), uid, here, None);
    let on_the_ground = world.ground_items().next().unwrap().0;
    let shown = record(&mut world, kiro, on_the_ground);
    let SpawnKind::Item { name, .. } = shown.kind else {
        panic!("an item");
    };
    assert_eq!(name.as_deref(), Some("Fox"));
}

/// The next server finds Hero as a trader called Fox, and tells Hero so and Kiro,
/// who does not learn her name while she wears her suit. The store would refuse to
/// erase Hero with a row of the jobs left.
#[test]
fn a_job_outlives_the_server_and_goes_with_the_character() {
    let (mut world, hero, _) = fox();
    shift(&mut world, hero, 13, SUIT);
    steps(&mut world, TEN_SECONDS);
    let uid = world.uid(hero).unwrap();
    let id = world.player(uid).unwrap().character.id;
    let safe_trade = SafeTrade {
        on: true,
        begun: 3,
        day: today(),
    };
    world.act(|world| {
        let career = career(world, id);
        let earnings = Earnings {
            week: this_week(),
            this_week: 30,
            last_week: 20,
        };
        let career = Career {
            earnings,
            reward: 10,
            safe_trade,
            ..career
        };
        set_career(world, id, career);
        give(world, Job::Hunter, 5);
    });

    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (kiro, _) = enter(&mut world, "Kiro");
    let hero = loading(&mut world, "Hero");
    let sent = frames(&mut world, hero);
    let job = own_record(&world, &sent).job.expect("a job block");
    let of_job = (job.job_name.as_str(), job.job_type, job.job_level);
    assert_eq!(of_job, ("Fox", 1, 1));
    let last_week = career(&world, id).earnings.last_week;
    assert_eq!(
        (job.job_contribution, last_week, job.job_reward),
        (30, 20, 10)
    );
    assert_eq!(pot(&world, Job::Hunter), 5);
    world.receive(hero, 0x3012, Default::default());
    let goes_on = wire(SafeTradeUpdate::On {
        why: safe_trade::GOES_ON,
        count: 3,
        most: 8,
    });
    assert!(frames(&mut world, hero).contains(&goes_on));
    // It came without a transport, which is told in the next step.
    world.step();
    let over = wire(SafeTradeUpdate::Off {
        why: safe_trade::NONE,
    });
    assert!(frames(&mut world, hero).contains(&over));
    let uid = world.uid(hero).unwrap();
    let shown = record(&mut world, kiro, uid);
    assert_eq!(shown.name.as_deref(), Some("Fox"));
    let SpawnKind::Player {
        bytes, equipment, ..
    } = shown.kind
    else {
        panic!("a player");
    };
    assert_eq!((bytes.job, bytes.job_level), (1, 1));
    assert_eq!(equipment, [(TRADERS_SUIT, 0)]);

    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(hero);
    world.act(|world| world.erase_character(AccountId(1), &character));
    assert_eq!(world.state::<Careers>().0.iter().count(), 0);
}

/// Of the two thieves with an alias the one that came further is the first, and who has
/// none is not listed. Neither are the hunters among them.
#[test]
fn the_best_of_a_job_are_listed_by_how_far_they_came() {
    let (mut world, hero, kiro) = town();
    let npc_unique_id = npc(&world, TRADERS);
    let mut listed = |job, kind| {
        let request = JobRankingRequest {
            npc_unique_id,
            job,
            kind,
        };
        answer(&mut world, hero, request)
    };
    let known = |job: Job, rows| {
        let (job, ranking) = (job as u8, JobRanking::Level { rows });
        vec![wire(JobRankingResponse::Known { job, ranking })]
    };
    assert_eq!(listed(2, JOB_RANKING_LEVEL), known(Job::Thief, vec![]));
    for (job, kind, code) in [
        (4, JOB_RANKING_LEVEL, job_error::NO_JOB),
        (2, 2, job_error::OTHER_GUILD),
    ] {
        let refused = JobRankingResponse::Refused { code, job, kind };
        assert_eq!(listed(job, kind), [wire(refused)]);
    }

    let progress = |level, experience| JobProgress { level, experience };
    let careers = [
        (Job::Thief, "Fox", progress(2, 5)),
        (Job::Thief, "", progress(7, 0)),
        (Job::Hunter, "Owl", progress(5, 0)),
        (Job::Thief, "Rat", progress(2, 6)),
    ];
    world.act(|world| {
        for (id, (job, alias, progress)) in (100..).zip(careers) {
            let mut career = Career {
                job: Some(job),
                alias: alias.into(),
                origin: u8::from(alias == "Fox"),
                ..Career::default()
            };
            *career.progress_in(job) = progress;
            set_career(world, id, career);
        }
    });
    let row = |rank, alias: &str, progress, origin| JobLevelRow {
        rank,
        alias: alias.into(),
        progress,
        origin,
    };
    let thieves = vec![
        row(1, "Rat", progress(2, 6), 0),
        row(2, "Fox", progress(2, 5), 1),
    ];
    let request = JobRankingRequest {
        npc_unique_id,
        job: Job::Thief as u8,
        kind: JOB_RANKING_LEVEL,
    };
    assert_eq!(
        answer(&mut world, kiro, request),
        known(Job::Thief, thieves)
    );
}

/// Each week counts for itself, and the list is that of the last one. Who earned nothing in it is
/// not among them, nor is who has no alias.
#[test]
fn the_best_of_a_job_are_listed_by_what_they_earned_last_week() {
    let (mut world, hero, _) = town();
    let now = this_week();
    let careers = [
        (Job::Hunter, "Fox", now - 1, 5, 9),
        (Job::Hunter, "Rat", now, 1, 6),
        (Job::Hunter, "Elk", now - 2, 7, 7),
        (Job::Hunter, "", now, 8, 8),
        (Job::Thief, "Owl", now, 8, 8),
    ];
    world.act(|world| {
        for (id, (job, alias, week, this_week, last_week)) in (100..).zip(careers) {
            let earnings = Earnings {
                week,
                this_week,
                last_week,
            };
            let mut career = Career {
                job: Some(job),
                alias: alias.into(),
                earnings,
                ..Career::default()
            };
            *career.progress_in(job) = BEGINNER;
            set_career(world, id, career);
        }
    });
    let request = JobRankingRequest {
        npc_unique_id: npc(&world, TRADERS),
        job: Job::Hunter as u8,
        kind: JOB_RANKING_EARNINGS,
    };
    let row = |rank, alias: &str, earnings| JobEarningsRow {
        rank,
        alias: alias.into(),
        level: 1,
        earnings,
    };
    let rows = vec![row(1, "Rat", 6), row(2, "Fox", 5)];
    let known = JobRankingResponse::Known {
        job: Job::Hunter as u8,
        ranking: JobRanking::Earnings { rows },
    };
    assert_eq!(answer(&mut world, hero, request), [wire(known)]);
}

/// What it earned stays behind in the guild. A hunter earns what it learns, up to a limit.
#[test]
fn who_leaves_a_guild_begins_with_no_earnings() {
    let (mut world, hero, kiro) = town();
    let [trader, hunter] = [hero, kiro].map(|session| world.uid(session).unwrap());
    join(&mut world, hero, TRADERS, Job::Trader);
    world.act(|world| {
        world.traded(trader, 509, 1);
        world.traded(trader, 300, 0);
        has_job(world, hunter, Job::Hunter, BEGINNER);
        gain(world, hunter, 40);
    });
    assert_eq!([trader, hunter].map(|uid| earned(&world, uid)), [50, 40]);
    world.act(|world| gain(world, hunter, 3_000_000_000));
    assert_eq!(earned(&world, hunter), 2_000_000_000);

    leave(&mut world, hero, TRADERS);
    assert_eq!(earned(&world, trader), 0);
}

/// Hero earned three times as much as Kiro in the week the pot is from. A reward is taken once,
/// and lost with the guild.
#[test]
fn the_members_of_a_guild_share_what_a_week_brought() {
    let (mut world, hero, kiro) = town();
    let ids = [hero, kiro].map(|session| {
        let uid = world.uid(session).unwrap();
        (uid, world.player(uid).unwrap().character.id)
    });
    let week = this_week() - 1;
    world.act(|world| {
        for ((uid, id), earned) in ids.into_iter().zip([30, 10]) {
            has_job(world, uid, Job::Hunter, BEGINNER);
            let mut career = career(world, id);
            (career.earnings.week, career.earnings.this_week) = (week, earned);
            set_career(world, id, career);
        }
        let pots = &mut world.state_mut::<Pots>().0;
        pots.insert(Job::Hunter as u32, Pot { week, gold: 101 });
    });
    world.step();
    for session in [hero, kiro] {
        frames(&mut world, session);
    }

    let known = |kind, gold| JobRewardResponse::Known { kind, gold };
    let asked = [hero, kiro].map(|s| reward(&mut world, s, HUNTERS, JOB_REWARD_ASK));
    let owed = [75, 25].map(|gold| vec![wire(known(JOB_REWARD_ASK, gold))]);
    assert_eq!(asked, owed);

    let taken = reward(&mut world, hero, HUNTERS, JOB_REWARD_TAKE);
    assert_eq!(taken, paid(2_000_075, known(JOB_REWARD_TAKE, 75)));
    let asked = reward(&mut world, hero, HUNTERS, JOB_REWARD_ASK);
    assert_eq!(asked, [wire(known(JOB_REWARD_ASK, 0))]);
    leave(&mut world, kiro, HUNTERS);
    assert_eq!(career(&world, ids[1].1).reward, 0);
}

#[test]
fn a_guild_pays_no_trader_and_no_member_of_another() {
    let (mut world, hero, kiro) = town();
    let [trader, hunter] = [hero, kiro].map(|session| world.uid(session).unwrap());
    world.act(|world| {
        has_job(world, trader, Job::Trader, BEGINNER);
        has_job(world, hunter, Job::Hunter, BEGINNER);
    });
    for (session, master, kind, code) in [
        (hero, TRADERS, JOB_REWARD_ASK, job_error::NO_JOB),
        (kiro, TRADERS, JOB_REWARD_ASK, job_error::OTHER_GUILD),
        (kiro, HUNTERS, JOB_REWARD_TAKE, job_error::NO_REWARD),
    ] {
        let refused = JobRewardResponse::Refused { code, kind };
        assert_eq!(reward(&mut world, session, master, kind), [wire(refused)]);
    }
}

/// The rest stays, even where it is enough for one more level. Nobody rises above the last
/// level, and who has no job learns nothing.
#[test]
fn who_learns_enough_rises_by_one_level() {
    let (mut world, hero, kiro) = town();
    let [thief, idle] = [hero, kiro].map(|session| world.uid(session).unwrap());
    let mut after = |level, experience, amount| {
        world.act(|world| {
            let before = JobProgress { level, experience };
            has_job(world, thief, Job::Thief, before);
            gain(world, thief, amount);
        });
        frames(&mut world, hero)
    };
    let told = |level, experience| {
        vec![wire(JobProgressUpdate {
            job: Job::Thief as u8,
            progress: JobProgress { level, experience },
        })]
    };
    assert_eq!(after(1, 3, 6), told(1, 9));
    assert_eq!(after(1, 3, 7), told(2, 0));
    assert_eq!(after(1, 3, 100), told(2, 93));
    assert_eq!(after(7, 29, 5), told(7, 34));

    world.act(|world| gain(world, idle, 100));
    assert!(frames(&mut world, kiro).is_empty());
}
