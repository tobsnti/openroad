//! When the shrines open and for whom, and who is told what of it.

use packets::agent::ingame::{
    NoticeUpdate, TeleportRequest, TeleportResponse, BODY_STATE_NONE, BODY_STATE_UNTOUCHABLE,
    STATE_KIND_BODY,
};
use packets::agent::job::{Job, JobProgress};
use packets::agent::prelude::SelectEntityRequest;
use packets::agent::shrine::{
    shrine_error, ShrinePoints, ShrinePointsRequest, ShrinePointsResponse, ShrineSignUpdate,
    ShrineStand, ShrineWarRequest, ShrineWarResponse,
};

use super::hall::side_is_full;
use super::openings::{times, Openings, Seen};
use super::{credit, region, standing, Shrine, Standing, Standings};
use crate::clock::unix_now;
use crate::features::jobs::has_job;
use crate::features::testing::fight::monster_row;
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{
    arrive, character, enter, frames, npc, npc_row, of, send, shard, steps, teleport, wire,
};
use crate::features::travel::api::start_teleport;
use crate::gameworld::{GameWorld, GatePlace, Gates, HALL};
use crate::layer::Layer;
use crate::outfit::SUIT_SLOT;
use crate::refdata::RefData;
use crate::store::{Character, Item, Position};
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
    let cast = [("Hero", 105), ("Kiro", 105), ("Rin", 105), ("Ovid", 104)];
    let cast = cast.map(|(name, max_level)| Character {
        max_level,
        ..character(name, 969.0, 1419.0)
    });
    war_of(cast, &[(0, Job::Trader), (1, Job::Thief), (3, Job::Trader)])
}

/// The world of [`war`] for `cast`, of whom the ones in `jobs` have the job.
fn war_of(cast: [Character; 4], jobs: &[(usize, Job)]) -> (World, [(SessionId, u32); 4]) {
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
    add_suits(&mut refdata);
    let (mut world, who) = shard(refdata, |_| {}, cast.to_vec());
    let who: [(SessionId, u32); 4] = who.try_into().expect("four came in");
    let new = JobProgress {
        level: 1,
        experience: 0,
    };
    for (at, job) in jobs {
        has_job(&mut world, who[*at].1, *job, new);
    }
    for shrine in Shrine::ALL {
        began(&mut world, shrine, 180);
        stands(&mut world, shrine, Standing::default());
    }
    (world, who)
}

/// Hero, a trader in the suit of one, Kiro, a thief in that of the thieves, Rin, a trader with no
/// suit, and Ada, who has no job and no suit: all at level 105, by the gate in the desert.
fn desert() -> (World, [(SessionId, u32); 4]) {
    let dressed = |name, suit: Option<usize>| Character {
        level: 105,
        max_level: 105,
        equipment: suit
            .map(|job| Item::one(SUIT_SLOT, SUITS[job]))
            .into_iter()
            .collect(),
        ..character(name, 969.0, 1419.0)
    };
    let cast = [
        dressed("Hero", Some(0)),
        dressed("Kiro", Some(1)),
        dressed("Rin", None),
        dressed("Ada", None),
    ];
    war_of(cast, &[(0, Job::Trader), (1, Job::Thief), (2, Job::Trader)])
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

/// The temple of Seth, behind the one of Haroeris: its world, its region and the boss of Haroeris,
/// whose fall opens it.
const SETH: (u16, &str, u16) = (56, "INS_TEMPLE_SETH", 0x800F);
const HAROERIS: u32 = 26736;

/// The gates of the temple of Seth: the one in the temple of Haroeris, which leads in, and the
/// one in the temple of Seth, which leads back to the hall.
fn seth_gates() -> Gates {
    let place = |region, x| Position::at(region, x, 41.0, 100.0);
    Gates {
        enter: GatePlace {
            at: place(TEMPLES[4].2, 400.0),
            to: place(SETH.2, 5.0),
        },
        leave: GatePlace {
            at: place(SETH.2, 50.0),
            to: place(HALL, 7696.0),
        },
    }
}

/// The five temples, each with five copies for 500 and the gates of [`gates`], the one of Seth for
/// 32, the boss of Haroeris, and the models of the gates (`teleportbuilding.txt`).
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
    let seth = GameWorld {
        name: SETH.1.to_owned(),
        copies: 5,
        players: 32,
        lasts_empty: 5_400_000,
        gates: Some(seth_gates()),
        ..GameWorld::default()
    };
    refdata.worlds.insert(SETH.0, seth);
    let id = HAROERIS.to_string();
    let boss = [
        &id[..],
        "0",
        "8",
        "22",
        "6",
        "1",
        "54",
        "7",
        "1",
        "27",
        "24",
    ];
    let row = monster_row(boss, &[(2, "MOB_SD_HAROERIS")]);
    refdata.add_characters(&row).unwrap();
    let buildings = [
        building("27760", "INS_TEMPLE_TELEPORT", ["0"; 4]),
        building("27759", "INS_TEMPLE_SETH_TELEPORT", ["0"; 4]),
        building("27751", DESERT_GATE, ["25000", "980", "0", "1419"]),
    ];
    let buildings = buildings.join("\n");
    let points = [DESERT_POINTS, DESERT_LINKS, buildings.as_str()];
    refdata.add_teleports(points).unwrap();
}

/// A `teleportbuilding.txt` row: its model, its code name and where it stands (region and three
/// numbers), the model being nowhere with `"0"`.
fn building(owner: &str, codename: &str, place: [&str; 4]) -> String {
    let mut row = vec!["0"; 58];
    (row[0], row[1], row[2], row[5]) = ("1", owner, codename, "SN_GATE");
    (row[41], row[43], row[44], row[45]) = (place[0], place[1], place[2], place[3]);
    row[55] = "xxx";
    row.join("\t")
}

/// The gate in the desert for the traders and the hunters, and the point in the hall that it leads
/// to, and the link between them, as the user's data has them (`teleportdata.txt:173`,
/// `teleportlink.txt:217`): level 105 and no transport.
const DESERT_GATE: &str = "STORE_DESERT_MERCHANT_HUNTER_GATE";
const DESERT_POINTS: &str = "1\t171\tGATE_DESERT_MERCHANT_HUNTER_GATE\t27751\tSN_ZONE_21836_9\t25000\t980\t0\t1419\t0\t0\t0\t1\n\
     1\t173\tGATE_TEMPLE_MERCHANT_HUNTER_GATE\t0\tSN_ZONE_21837_1\t-32752\t-4027\t58\t-3717\t10\t0\t0\t1\n";
const DESERT_LINKS: &str =
    "1\t171\t173\t0\t0\t0\t0\t1\t105\t999\t2\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\n";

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

/// What the client of `session` is told when it asks to be taken through the gate in the desert
/// into the hall.
fn through_the_desert_gate(world: &mut World, session: SessionId) -> Vec<Frame> {
    frames(world, session);
    let (gate, _) = world.gates().find(|(_, g)| g.ref_id == 27751).unwrap();
    let request = TeleportRequest {
        npc_unique_id: gate,
        kind: 2,
        destination_id: Some(173),
        extra: None,
    };
    send(world, session, request);
    frames(world, session)
}

/// Whoever wears the suit of a trader or a hunter goes through the gate for them into the hall.
/// A thief's suit is of the other gate, and with no suit one is not let in at all.
#[test]
fn the_gate_in_the_desert_takes_who_wears_the_suit_of_its_side_into_the_hall() {
    let (mut world, [hero, kiro, rin, _]) = desert();
    let refused = |code| [wire(TeleportResponse::Status { code })];
    assert_eq!(through_the_desert_gate(&mut world, kiro.0), refused(0x1C2F));
    assert_eq!(through_the_desert_gate(&mut world, rin.0), refused(0x1C2E));
    assert_eq!(through_the_desert_gate(&mut world, hero.0)[..2], accepted());
    let uid = arrive(&mut world, hero.0);
    let there = world.player(uid).unwrap().character.position;
    assert_eq!((there.region, there.layer), (HALL, Layer::SHARED));
}

/// Neither side may be 70 of each 100 in the hall and the temples from 30 characters on, and a
/// side that is is turned away.
#[test]
fn a_side_that_fills_the_hall_is_turned_away() {
    let (traders, thieves) = (Some(Job::Trader), Some(Job::Thief));
    for (traders_and_hunters, thieves_in, suit, full) in [
        (21, 9, traders, true),
        (20, 10, traders, false),
        (9, 21, thieves, true),
        (9, 21, traders, false),
        (6, 1, traders, false),
        (21, 9, None, false),
    ] {
        let told = side_is_full(traders_and_hunters, thieves_in, suit);
        assert_eq!(told, full, "{traders_and_hunters} to {thieves_in}");
    }
}

/// Once a character has come into the hall, nobody strikes it for 15 s, which its client is told.
/// It is so in no other place.
#[test]
fn nobody_strikes_who_has_just_come_into_the_hall() {
    let (mut world, [(hero, _), ..]) = war();
    let told = |world: &mut World| {
        let mut sent = frames(world, hero);
        sent.retain(|(opcode, body)| *opcode == 0x30BF && body[4] == STATE_KIND_BODY);
        sent
    };
    let uid = teleport(&mut world, hero, 969.0, 1419.0);
    assert!(told(&mut world).is_empty());
    let uid = into_the_hall(&mut world, (hero, uid));
    let body = |state| [(0x30BF, of(uid, &[STATE_KIND_BODY, state]))];
    assert_eq!(told(&mut world), body(BODY_STATE_UNTOUCHABLE));
    steps(&mut world, 15 * STEPS_PER_SECOND - 1);
    assert!(told(&mut world).is_empty());
    world.step();
    assert_eq!(told(&mut world), body(BODY_STATE_NONE));
}

/// The session of the character `name` ends, and it comes back: the region it is in then.
fn comes_back(world: &mut World, name: &str, who: &mut (SessionId, u32)) -> u16 {
    world.disconnect(who.0);
    *who = enter(world, name);
    region(world, who.1)
}

/// Whoever leaves the game in a temple comes back in the desert, by the gate of the side of its
/// job, even while the temple is open. In the hall only who has no suit on does.
#[test]
fn who_leaves_the_game_in_a_temple_comes_back_by_the_gate_of_its_side() {
    const TRADERS_GATE: u16 = 22347;
    const THIEVES_GATE: u16 = 21067;
    let (mut world, mut who) = desert();
    began(&mut world, Shrine::Selkis, 40);
    steps(&mut world, STEPS_PER_SECOND);
    at_the_gate(&mut world, &mut who, 0);
    for (n, name, place) in [
        (0, "Hero", HALL),
        (1, "Kiro", HALL),
        (2, "Rin", TRADERS_GATE),
        (3, "Ada", THIEVES_GATE),
    ] {
        assert_eq!(comes_back(&mut world, name, &mut who[n]), place, "{name}");
    }
    let gate = gate_of(&world, 0).expect("the gate stands");
    for (n, name, place) in [(0, "Hero", TRADERS_GATE), (1, "Kiro", THIEVES_GATE)] {
        assert_eq!(go_through(&mut world, who[n].0, gate)[..2], accepted());
        arrive(&mut world, who[n].0);
        assert_eq!(comes_back(&mut world, name, &mut who[n]), place, "{name}");
    }
}

/// Whoever selects a gate in the desert is told how many of each side are in the hall.
#[test]
fn a_gate_in_the_desert_says_how_many_of_each_side_are_in_the_temples() {
    let (mut world, mut who) = desert();
    let gate = world.gates().find(|(_, g)| g.ref_id == 27751).unwrap().0;
    for at in [0, 1, 2] {
        let there = Position::at(HALL, -4027.0, 58.0, -3717.0);
        assert!(start_teleport(&mut world, who[at].1, there));
        who[at].1 = arrive(&mut world, who[at].0);
    }
    let counts = [2u16, 1].map(u16::to_le_bytes).concat();
    let answer = [&[1][..], &gate.to_le_bytes(), &counts, &[1, 8]].concat();
    assert_eq!(selects(&mut world, who[3].0, gate), [(0xB045, answer)]);
}

/// What the client of `session` is told when it selects the gate `gate`.
fn selects(world: &mut World, session: SessionId, gate: u32) -> Vec<Frame> {
    frames(world, session);
    send(world, session, SelectEntityRequest { unique_id: gate });
    frames(world, session)
}

/// Haroeris opens for all, with its temple up.
fn haroeris_opens(world: &mut World) {
    began(world, Shrine::Haroeris, 40);
    steps(world, STEPS_PER_SECOND);
}

/// The boss of Haroeris, if it stands.
fn the_boss(world: &World) -> Option<u32> {
    let mut monsters = world.monsters();
    monsters.find_map(|(uid, monster)| (monster.ref_id == HAROERIS).then_some(uid))
}

/// The gate to the temple of Seth, if it stands.
fn gate_to_seth(world: &World) -> Option<u32> {
    let mut gates_up = world.gates();
    gates_up.find_map(|(uid, gate)| (gate.ref_id == 27759).then_some(uid))
}

/// The boss of Haroeris stands in the temple of Haroeris, and in no other.
#[test]
fn the_temple_of_haroeris_has_its_boss() {
    let (mut world, _) = war();
    assert_eq!(the_boss(&world), None);
    began(&mut world, Shrine::Anubis, 40);
    steps(&mut world, STEPS_PER_SECOND);
    assert_eq!(the_boss(&world), None);
    haroeris_opens(&mut world);
    let there = world
        .monster(the_boss(&world).expect("it stands"))
        .unwrap()
        .position;
    assert_eq!(there.layer, Layer::copy(55, 1));
    assert_eq!(there.region, TEMPLES[4].2);
}

/// The character `killer` kills the boss of Haroeris with its last blow.
fn kills_the_boss(world: &mut World, killer: u32) {
    let boss = the_boss(world).expect("it stands");
    world.monster_mut(boss).unwrap().hurt(killer, 1);
    world.act(|world| world.killed(killer, boss));
}

/// What the gate `gate` to Seth tells whoever selects it, when `inside` are in the temple.
fn told_by(gate: u32, inside: u8) -> Frame {
    let to = seth_gates().enter.to;
    let along = [to.x, to.y, to.z].map(|along| (along as i32).to_le_bytes());
    let way = [&to.region.to_le_bytes()[..], &along.concat()].concat();
    let services = [1, 0x1C, 1, 2];
    let body = [
        &[1][..],
        &gate.to_le_bytes(),
        &[inside, 32],
        &services,
        &way,
    ];
    (0xB045, body.concat())
}

/// A character in the hall goes through the gate into the temple of Haroeris, and through the gate
/// `seth` there into the temple of Seth: its new unique id.
fn into_seth(world: &mut World, who: &mut (SessionId, u32), seth: u32) -> u32 {
    at_the_gate(world, std::slice::from_mut(who), 4);
    let haroeris = gate_of(world, 4).expect("the gate stands");
    assert_eq!(go_through(world, who.0, haroeris)[..2], accepted());
    who.1 = arrive(world, who.0);
    let beside = seth_gates().enter.at.in_layer(Layer::copy(55, 1));
    assert!(start_teleport(world, who.1, beside));
    who.1 = arrive(world, who.0);
    assert_eq!(go_through(world, who.0, seth)[..2], accepted());
    who.1 = arrive(world, who.0);
    who.1
}

/// When the boss of Haroeris falls, a gate to the temple of Seth stands in the temple of
/// Haroeris, for all. It tells how many are in the temple of Seth and how many may be, and leads
/// into a copy of it, where a gate leads back to the hall.
#[test]
fn the_fall_of_the_boss_of_haroeris_opens_the_temple_of_seth() {
    let (mut world, mut who) = war();
    haroeris_opens(&mut world);
    assert_eq!(gate_to_seth(&world), None);
    kills_the_boss(&mut world, who[0].1);
    let seth = gate_to_seth(&world).expect("the gate stands once the boss is dead");
    let beside = seth_gates().enter.at.in_layer(Layer::copy(55, 1));
    assert!(start_teleport(&mut world, who[2].1, beside));
    arrive(&mut world, who[2].0);
    assert_eq!(selects(&mut world, who[2].0, seth), [told_by(seth, 0)]);

    let uid = into_seth(&mut world, &mut who[0], seth);
    let there = world.player(uid).unwrap().character.position;
    assert_eq!((there.layer, there.region), (Layer::copy(56, 1), SETH.2));
    assert_eq!(selects(&mut world, who[2].0, seth), [told_by(seth, 1)]);

    let back = seth_gates().leave.at.in_layer(Layer::copy(56, 1));
    assert!(start_teleport(&mut world, uid, back));
    arrive(&mut world, who[0].0);
    let (out, _) = world
        .gates()
        .find(|(_, gate)| gate.position == back)
        .unwrap();
    assert_eq!(go_through(&mut world, who[0].0, out)[..2], accepted());
    let uid = arrive(&mut world, who[0].0);
    let there = world.player(uid).unwrap().character.position;
    assert_eq!((there.layer, there.region), (Layer::SHARED, HALL));
}

/// The temple of Seth ends with the shrine, with its gate, and sends back who is in it.
#[test]
fn the_temple_of_seth_ends_with_the_shrine() {
    let (mut world, mut who) = war();
    haroeris_opens(&mut world);
    kills_the_boss(&mut world, who[0].1);
    let seth = gate_to_seth(&world).expect("the gate stands");
    let uid = into_seth(&mut world, &mut who[0], seth);
    began(&mut world, Shrine::Haroeris, 130);
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!(gate_to_seth(&world), None);
    let back = world.player(uid).unwrap().character.position;
    assert_eq!((back.layer, back.region), (Layer::SHARED, HALL));
}

/// The points of a quest go to the side of the suit that its character wears: Hero, in the suit
/// of a trader, earns for the traders and the hunters, Kiro, in that of the thieves, for the
/// thieves. Rin has the job of a trader but no suit on, and earns for nobody. Selkis takes none.
/// Whoever earned points is told how many, and nobody else is.
#[test]
fn the_points_of_a_quest_go_to_the_side_of_the_suit() {
    let (mut world, who) = desert();
    let [hero, kiro, rin, ada] = who;
    for (session, _) in who {
        frames(&mut world, session);
    }
    for (uid, shrine, earned) in [
        (hero.1, Shrine::Anubis, 5),
        (kiro.1, Shrine::Anubis, 3),
        (hero.1, Shrine::Haroeris, 2),
        (rin.1, Shrine::Anubis, 9),
        (hero.1, Shrine::Selkis, 7),
        (hero.1, Shrine::Anubis, 4),
    ] {
        credit(&mut world, uid, shrine, earned);
    }
    assert_eq!(standing(&world, Shrine::Anubis).points, points(9, 3));
    assert_eq!(standing(&world, Shrine::Haroeris).points, points(2, 0));
    assert_eq!(standing(&world, Shrine::Selkis).points, points(0, 0));
    let told = |earned: u8| (0x304E, vec![16, earned, 0, 0, 0]);
    assert_eq!(frames(&mut world, hero.0), [told(5), told(2), told(4)]);
    assert_eq!(frames(&mut world, kiro.0), [told(3)]);
    assert!(frames(&mut world, rin.0).is_empty());
    assert!(frames(&mut world, ada.0).is_empty());
}
