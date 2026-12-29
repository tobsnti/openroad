//! When the shrines open and for whom, and who is told what of it.

use packets::agent::ingame::{NoticeUpdate, TeleportRequest, TeleportResponse};
use packets::agent::job::{Job, JobProgress};
use packets::agent::shrine::{
    shrine_error, ShrinePoints, ShrinePointsRequest, ShrinePointsResponse, ShrineSignUpdate,
    ShrineStand, ShrineWarRequest, ShrineWarResponse,
};

use super::openings::{times, Openings, Seen};
use super::{standing, Shrine, Standing, Standings, HALL};
use crate::clock::unix_now;
use crate::features::jobs::has_job;
use crate::features::testing::{
    arrive, character, frames, npc, npc_row, send, shard, steps, teleport, wire,
};
use crate::features::travel::api::start_teleport;
use crate::gameworld::{GameWorld, GatePlace, Gates};
use crate::layer::Layer;
use crate::refdata::RefData;
use crate::store::{Character, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::timetable::Timetable;
use crate::world::{SessionId, World};

type Frame = (u16, Vec<u8>);

/// A master of the traders, one of the thieves, and somebody else.
const TRADERS: u32 = 2010;
const THIEVES: u32 = 2059;
const SMITH: u32 = 2003;

/// Hero, a trader, and Kiro, a thief, who were both at level 105 once, Rin, who was too and has no
/// job, and Ovid, a trader who was at 104. No shrine is open, and none opens in the next hours.
fn war() -> (World, [(SessionId, u32); 4]) {
    let mut refdata = RefData::default();
    for (id, name) in [
        (TRADERS, "NPC_SD_M_AREA_MERCHANT"),
        (THIEVES, "NPC_SD_T_AREA_THIEF"),
        (SMITH, "NPC_CH_SMITH"),
    ] {
        refdata.add_characters(&npc_row(id, name)).unwrap();
        let place = format!("{id}\t25000\t980.0\t0.0\t1419.0\r\n");
        refdata.add_npcs(&place).unwrap();
    }
    temples(&mut refdata);
    let cast = [("Hero", 105), ("Kiro", 105), ("Rin", 105), ("Ovid", 104)];
    let cast = cast.map(|(name, max_level)| Character {
        max_level,
        ..character(name, 969.0, 1419.0)
    });
    let (mut world, who) = shard(refdata, |_| {}, cast.to_vec());
    let who: [(SessionId, u32); 4] = who.try_into().expect("four came in");
    let new = JobProgress {
        level: 1,
        experience: 0,
    };
    for (at, job) in [(0, Job::Trader), (1, Job::Thief), (3, Job::Trader)] {
        has_job(&mut world, who[at].1, job, new);
    }
    for shrine in Shrine::ALL {
        began(&mut world, shrine, 180);
        stands(&mut world, shrine, Standing::default());
    }
    (world, who)
}

/// The temples, by the numbers of their worlds and their regions, in the order of their gates in
/// the hall.
const TEMPLES: [(u16, &str, u16); 5] = [
    (51, "INS_TEMPLE_SELK", 0x800A),
    (52, "INS_TEMPLE_NEIT", 0x800B),
    (53, "INS_TEMPLE_ANUB", 0x800C),
    (54, "INS_TEMPLE_ISIS", 0x800D),
    (55, "INS_TEMPLE_HARO", 0x800E),
];

/// The gates of the temple `n` of [`TEMPLES`]: the one in the hall, which leads in, and the one
/// in the temple, which leads back.
fn gates(n: usize) -> Gates {
    let (_, _, region) = TEMPLES[n];
    let along = 1000.0 * n as f32;
    let place = |region, x| Position::at(region, x, 41.0, 100.0);
    Gates {
        enter: GatePlace {
            at: place(HALL, along),
            to: place(region, 5.0),
        },
        leave: GatePlace {
            at: place(region, 50.0),
            to: place(HALL, along + 30.0),
        },
    }
}

/// The five temples, each with five copies for 500 and the gates of [`gates`], and the model
/// that all gates have (`teleportbuilding.txt`).
fn temples(refdata: &mut RefData) {
    for (n, (id, name, _)) in TEMPLES.into_iter().enumerate() {
        let temple = GameWorld {
            name: name.to_owned(),
            copies: 5,
            players: 500,
            lasts_empty: 5_400_000,
            gates: Some(gates(n)),
            ..GameWorld::default()
        };
        refdata.worlds.insert(id, temple);
    }
    let mut row = vec!["0"; 58];
    (row[0], row[1], row[2], row[5]) = ("1", "27760", "INS_TEMPLE_TELEPORT", "SN_TEMPLE_GATE");
    row[55] = "xxx";
    refdata.add_teleports(["", "", &row.join("\t")]).unwrap();
}

/// The one period of `shrine`, of two hours, began `minutes` ago.
fn began(world: &mut World, shrine: Shrine, minutes: u64) {
    let table = Timetable::began(minutes, 120);
    world.state_mut::<Openings>().0[shrine as usize] = table;
}

fn stands(world: &mut World, shrine: Shrine, standing: Standing) {
    let standings = &mut world.state_mut::<Standings>().0;
    standings.insert(shrine as u32, standing);
}

/// When `shrine` opened last, and when it opens next.
fn openings(world: &World, shrine: Shrine) -> (u64, u64) {
    let (table, now) = (&world.state::<Openings>().0[shrine as usize], unix_now());
    (table.last(now).from, table.next(now))
}

fn points(traders_and_hunters: u32, thieves: u32) -> ShrinePoints {
    ShrinePoints {
        traders_and_hunters,
        thieves,
    }
}

/// The notices that Hero and Kiro are sent in the next second.
fn second(world: &mut World, who: [(SessionId, u32); 4]) -> [Vec<Frame>; 2] {
    steps(world, STEPS_PER_SECOND);
    [who[0], who[1]].map(|(session, _)| {
        let mut sent = frames(world, session);
        sent.retain(|(opcode, _)| *opcode == 0x300C);
        sent
    })
}

fn ask(world: &mut World, session: SessionId, request: ShrineWarRequest) -> Vec<Frame> {
    frames(world, session);
    send(world, session, request);
    frames(world, session)
}

/// Both begin with no points again.
#[test]
fn it_opens_for_the_side_with_more_points_and_for_all_if_both_have_as_many() {
    for (earned, side) in [
        (points(8, 3), 1),
        (points(3, 8), 2),
        (points(8, 8), 3),
        (points(0, 0), 3),
    ] {
        let (mut world, who) = war();
        let before = Standing {
            points: earned,
            ..Standing::default()
        };
        stands(&mut world, Shrine::Haroeris, before);
        began(&mut world, Shrine::Haroeris, 40);
        let (last, next) = openings(&world, Shrine::Haroeris);
        let opens = wire(NoticeUpdate::ShrineOpens {
            shrine: 1,
            side,
            times: Some(times(last, next)),
        });
        assert_eq!(second(&mut world, who), [[opens.clone()], [opens]]);
        let after = standing(&world, Shrine::Haroeris);
        assert_eq!((after.side, after.points), (side, points(0, 0)));
    }
}

/// What is earned since it opened counts for the next time.
#[test]
fn it_closes_when_its_period_is_over() {
    let (mut world, who) = war();
    let open = Standing {
        side: 2,
        points: points(8, 3),
        ..Standing::default()
    };
    stands(&mut world, Shrine::Anubis, open);
    let closes = wire(NoticeUpdate::ShrineSide { shrine: 0, side: 0 });
    assert_eq!(second(&mut world, who), [[closes.clone()], [closes]]);
    let after = standing(&world, Shrine::Anubis);
    assert_eq!((after.side, after.points), (0, points(8, 3)));
}

/// The notice that it opens is the one of the capture, packet_dump/0x300c.log line 1.
#[test]
fn the_one_nobody_fights_for_opens_for_all_and_closes_unheard() {
    let (mut world, who) = war();
    began(&mut world, Shrine::Selkis, 40);
    let opens = (0x300C, vec![0x18, 0x0C, 2, 3]);
    assert_eq!(second(&mut world, who), [[opens.clone()], [opens]]);
    began(&mut world, Shrine::Selkis, 130);
    assert!(second(&mut world, who).concat().is_empty());
    assert_eq!(standing(&world, Shrine::Selkis).side, 0);
}

#[test]
fn a_server_that_starts_during_an_opening_goes_on_with_it() {
    let (mut world, who) = war();
    began(&mut world, Shrine::Anubis, 40);
    let (opened, _) = openings(&world, Shrine::Anubis);
    let before = Standing {
        opened,
        side: 2,
        points: points(8, 3),
    };
    stands(&mut world, Shrine::Anubis, before);
    assert!(second(&mut world, who).concat().is_empty());
    let after = standing(&world, Shrine::Anubis);
    assert_eq!((after.side, after.points), (2, points(8, 3)));
}

/// Hero goes there, and Kiro stays outside.
#[test]
fn those_in_the_hall_hear_when_it_opens_soon() {
    let (mut world, mut who) = war();
    who[0].1 = into_the_hall(&mut world, who[0]);
    second(&mut world, who);
    for (minutes, left) in [(0, Some(30)), (10, None), (20, Some(10)), (25, Some(5))] {
        began(&mut world, Shrine::Haroeris, minutes);
        world.state_mut::<Seen>().0 = Some(unix_now() - 5);
        let soon = left.map(|minutes| wire(NoticeUpdate::ShrineSoon { shrine: 1, minutes }));
        let told = [soon.into_iter().collect(), vec![]];
        assert_eq!(second(&mut world, who), told, "{minutes}");
    }
}

/// The character `who` goes to the hall in front of the shrines; its new unique id.
fn into_the_hall(world: &mut World, (session, uid): (SessionId, u32)) -> u32 {
    let there = Position::at(HALL, -4027.0, 58.0, -3717.0);
    assert!(start_teleport(world, uid, there));
    arrive(world, session)
}

#[test]
fn a_member_of_a_job_guild_is_told_how_both_sides_stand() {
    let (mut world, who) = war();
    let mut stand = |shrine, side, points| {
        let standing = Standing {
            side,
            points,
            ..Standing::default()
        };
        stands(&mut world, shrine, standing);
        let (last, next) = openings(&world, shrine);
        ShrineStand {
            side,
            times: times(last, next),
            points,
        }
    };
    let anubis = stand(Shrine::Anubis, 0, points(8, 3));
    let haroeris = stand(Shrine::Haroeris, 2, points(0, 5));
    let told = [wire(ShrineWarResponse::Stand { anubis, haroeris })];
    let [at_the_traders, at_the_thieves] = [TRADERS, THIEVES].map(|master| {
        let unique_id = npc(&world, master);
        ShrineWarRequest::Npc { unique_id }
    });
    let [hero, kiro, ..] = who.map(|(session, _)| session);
    assert_eq!(ask(&mut world, hero, at_the_traders), told);
    assert_eq!(ask(&mut world, kiro, at_the_thieves), told);
    assert_eq!(ask(&mut world, hero, ShrineWarRequest::Sign), told);
    send(&mut world, hero, ShrinePointsRequest);
    let now = ShrinePointsResponse {
        anubis: points(8, 3),
        haroeris: points(0, 5),
    };
    assert_eq!(frames(&mut world, hero), [wire(now)]);
}

/// Whether one has a job is asked first, then its level, and then who the NPC is.
#[test]
fn who_may_not_know_how_both_sides_stand_hears_why() {
    let (mut world, who) = war();
    let [hero, kiro, rin, ovid] = who.map(|(session, _)| session);
    for (session, master, code) in [
        (hero, Some(THIEVES), shrine_error::OTHER_SIDE),
        (kiro, Some(TRADERS), shrine_error::OTHER_SIDE),
        (hero, Some(SMITH), shrine_error::NO_NPC),
        (hero, None, shrine_error::NO_NPC),
        (rin, Some(TRADERS), shrine_error::NO_JOB),
        (ovid, Some(THIEVES), shrine_error::LEVEL_TOO_LOW),
    ] {
        let unique_id = master.map_or(0, |master| npc(&world, master));
        let told = ask(&mut world, session, ShrineWarRequest::Npc { unique_id });
        assert_eq!(told, [wire(ShrineWarResponse::Refused { code })]);
    }
}

/// What the client of `session` was sent of the sign since the last call.
fn signs(world: &mut World, session: SessionId) -> Vec<Frame> {
    let mut sent = frames(world, session);
    sent.retain(|(opcode, _)| *opcode == 0x34E1);
    sent
}

/// In turn: Hero outside, Hero in the hall, and Ovid, whom the war does not concern.
#[test]
fn whoever_comes_to_the_hall_gets_the_sign() {
    let (mut world, [hero, _, _, ovid]) = war();
    let uid = teleport(&mut world, hero.0, 969.0, 1419.0);
    let sign = |shown| [wire(ShrineSignUpdate { shown })];
    assert_eq!(signs(&mut world, hero.0), sign(false));
    into_the_hall(&mut world, (hero.0, uid));
    assert_eq!(signs(&mut world, hero.0), sign(true));
    teleport(&mut world, ovid.0, 969.0, 1419.0);
    assert!(signs(&mut world, ovid.0).is_empty());
}

/// The gate in the hall that leads into the temple `n` of [`TEMPLES`], if it stands.
fn gate_of(world: &World, n: usize) -> Option<u32> {
    let mut gates_up = world.gates();
    let (uid, _) = gates_up.find(|(_, gate)| gate.position == gates(n).enter.at)?;
    Some(uid)
}

/// What the client of `session` is told when it asks to go through `gate`.
fn go_through(world: &mut World, session: SessionId, gate: u32) -> Vec<Frame> {
    frames(world, session);
    let request = TeleportRequest {
        npc_unique_id: gate,
        kind: 3,
        destination_id: None,
        extra: Some(0),
    };
    send(world, session, request);
    frames(world, session)
}

/// The characters of `who` stand at the gate of the temple `n` in the hall.
fn at_the_gate(world: &mut World, who: &mut [(SessionId, u32)], n: usize) {
    for (session, uid) in who.iter_mut() {
        assert!(start_teleport(world, *uid, gates(n).enter.at));
        *uid = arrive(world, *session);
    }
}

fn accepted() -> [Frame; 2] {
    [
        wire(TeleportResponse::Status { code: 1 }),
        wire(TeleportResponse::Success),
    ]
}

/// The traders and the hunters have earned more points for the shrine of Anubis and Isis, so it
/// opens for them: Hero, a trader, goes through the gate that stands for Anubis in the hall, and
/// is in a copy of its temple. Kiro, a thief, is refused.
#[test]
fn the_gate_of_an_open_shrine_leads_those_of_its_side_into_its_temple() {
    let (mut world, mut who) = war();
    assert_eq!(gate_of(&world, 2), None);
    let before = Standing {
        points: points(8, 3),
        ..Standing::default()
    };
    stands(&mut world, Shrine::Anubis, before);
    began(&mut world, Shrine::Anubis, 40);
    steps(&mut world, STEPS_PER_SECOND);
    let gate = gate_of(&world, 2).expect("the gate stands once the shrine is open");
    at_the_gate(&mut world, &mut who[..2], 2);
    let refused = [wire(TeleportResponse::Status { code: 0x1C2F })];
    assert_eq!(go_through(&mut world, who[1].0, gate), refused);
    assert_eq!(go_through(&mut world, who[0].0, gate)[..2], accepted());
    let uid = arrive(&mut world, who[0].0);
    let there = world.player(uid).unwrap().character.position;
    assert_eq!(there.layer, Layer::copy(53, 1));
    assert_eq!(there.region, gates(2).enter.to.region);
}

/// Who may go through is the side that the shrine is open for: the traders and the hunters, the
/// thieves, or all, which takes Rin, who has no job, too.
#[test]
fn a_gate_lets_through_the_side_that_the_shrine_is_open_for() {
    for (earned, passes) in [
        (points(8, 3), [true, false, false]),
        (points(3, 8), [false, true, false]),
        (points(0, 0), [true, true, true]),
    ] {
        let (mut world, mut who) = war();
        let before = Standing {
            points: earned,
            ..Standing::default()
        };
        stands(&mut world, Shrine::Haroeris, before);
        began(&mut world, Shrine::Haroeris, 40);
        steps(&mut world, STEPS_PER_SECOND);
        let gate = gate_of(&world, 4).expect("the gate stands");
        at_the_gate(&mut world, &mut who[..3], 4);
        for (at, passes) in passes.into_iter().enumerate() {
            let told = go_through(&mut world, who[at].0, gate);
            let first = [wire(TeleportResponse::Status { code: 1 })];
            let refused = [wire(TeleportResponse::Status { code: 0x1C2F })];
            let expected = if passes { first } else { refused };
            assert_eq!(told[..1], expected, "{earned:?}, {at}");
        }
    }
}

/// When the period is over, the gate in the hall is gone, and who was in the temple is sent
/// back to the hall.
#[test]
fn the_temple_ends_with_the_shrine_and_sends_back_who_is_in_it() {
    let (mut world, mut who) = war();
    began(&mut world, Shrine::Selkis, 40);
    steps(&mut world, STEPS_PER_SECOND);
    let gate = gate_of(&world, 0).expect("the gate stands");
    at_the_gate(&mut world, &mut who[..1], 0);
    assert_eq!(go_through(&mut world, who[0].0, gate)[..2], accepted());
    let uid = arrive(&mut world, who[0].0);
    assert_eq!(
        world.player(uid).unwrap().character.position.layer,
        Layer::copy(51, 1)
    );
    began(&mut world, Shrine::Selkis, 130);
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!(gate_of(&world, 0), None);
    let back = world.player(uid).unwrap().character.position;
    assert_eq!((back.layer, back.region), (Layer::SHARED, HALL));
}

/// A server that starts in the middle of an opening has no copies, and puts them up.
#[test]
fn a_server_that_starts_during_an_opening_puts_its_temples_up() {
    let (mut world, _) = war();
    began(&mut world, Shrine::Anubis, 40);
    let (opened, _) = openings(&world, Shrine::Anubis);
    let before = Standing {
        opened,
        side: 2,
        points: points(8, 3),
    };
    stands(&mut world, Shrine::Anubis, before);
    assert_eq!(gate_of(&world, 2), None);
    steps(&mut world, STEPS_PER_SECOND);
    assert!(gate_of(&world, 2).is_some());
}
