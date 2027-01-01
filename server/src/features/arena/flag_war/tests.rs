//! Rounds of Capture the Flag, from the registration to the way home. No capture has one: what
//! is expected of it is the original's [F OpenVSRO, e404152d5].

use packets::agent::barena::ArenaSide;
use packets::agent::cape::CapeRequest;
use packets::agent::flagwar::{FlagWarNotice, FlagWarOffer, FlagWarRequest, FlagWarUpdate};
use packets::agent::guild_war::{GuildWarStartRequest, GuildWarTerms};
use packets::agent::ingame::{CharacterDied, MovementRequest};
use packets::agent::inventory::{InventoryMoveRequest, InventoryOperationRequest};
use packets::agent::prelude::{ItemUseRequest, SelectEntityRequest};
use packets::Packet;

use super::rounds::{hurry, open, Rounds};
use crate::features::arena::matches::{side, team_in_match};
use crate::features::combat::api::slay;
use crate::features::testing::client::select;
use crate::features::testing::fight::{self, armed, attack, died, learn_one, over, refused};
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{
    arrive, character, frames, npc, npc_row, opcodes, row, send, shard, steps, REGION,
};
use crate::features::travel::api::start_teleport;
use crate::gameworld::GameWorld;
use crate::ground::Ground;
use crate::outfit::SUIT_SLOT;
use crate::refdata::RefData;
use crate::store::{Character, Item, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

type Cast = Vec<(SessionId, u32)>;

const HOST: u32 = 3_861;
const OTHER: u32 = 3_862;
const CAVE: u16 = 0x8009;
const TROPHY: u32 = 24_324;
const KEY: u32 = 23_921;
/// The flagpole of the first team without a flag, and that in the middle.
const OWN: u32 = 23_924;
const EMPTY: u32 = 23_926;
/// That in the middle with its flag, and a flag on the ground.
const FLAG: u32 = 23_927;
const FALLEN: u32 = 23_928;

/// The cave with all that comes into it at the lowest levels, and in the town the NPC that
/// takes registrations and another.
fn refdata() -> RefData {
    let mut refdata = fight::arena("");
    let bear = [
        "24339", "0", "8", "22", "6", "25", "54", "7", "1", "27", "24",
    ];
    refdata
        .add_characters(&fight::monster_row(bear, &[]))
        .unwrap();
    for id in [HOST, OTHER].into_iter().chain(KEY..=FALLEN) {
        refdata.add_characters(&npc_row(id, "NPC")).unwrap();
    }
    let there = [HOST, OTHER].map(|npc| format!("{npc}\t25000\t990.0\t0.0\t1419.0\r\n"));
    refdata.add_npcs(&there.concat()).unwrap();
    add_suits(&mut refdata);
    let trophy = [(1, "24324"), (9, "3"), (10, "3"), (57, "200")];
    refdata.add_items(&row(161, &trophy)).unwrap();
    learn_one(
        &mut refdata,
        "30613 863 1 1 0 0 0 0 0 bbuf dura 60000",
        false,
    );
    let region = format!("{}\t0\t0\tx\tx\t1\t1\t-1\n", CAVE as i16);
    refdata.add_regions(&region).unwrap();
    let world = GameWorld {
        copies: 2,
        players: 16,
        ..GameWorld::default()
    };
    refdata.worlds.insert(29, world);
    refdata
}

/// `count` characters of level 20 in a town, No0, No1 and so on. No round opens by itself.
fn town(refdata: RefData, count: usize) -> (World, Cast) {
    let cast = (0..count).map(|at| Character {
        level: 20,
        max_level: 20,
        ..armed(character(&format!("No{at}"), 980.0, 1419.0))
    });
    let (mut world, cast) = shard(refdata, |_| {}, cast.collect());
    world.state_mut::<Rounds>().next = Some(u64::MAX);
    (world, cast)
}

fn seconds(world: &mut World, n: u64) {
    steps(world, n * STEPS_PER_SECOND);
}

fn own(world: &mut World, uid: u32) -> &mut Character {
    &mut world.player_mut(uid).unwrap().character
}

fn trophies(world: &mut World, uid: u32) -> u16 {
    let bag = own(world, uid).bag.iter();
    let trophies = bag.filter(|item| item.ref_id == TROPHY);
    trophies.map(|item| item.count).sum()
}

/// What the client of `session` was told of the war since the last call, but for the time that
/// is left.
fn told(world: &mut World, session: SessionId) -> Vec<FlagWarUpdate> {
    let sent = world.take_frames(session).into_iter();
    let read = sent.map(|frame| Packet::deserialize(frame.opcode, frame.body).unwrap());
    let updates = read.filter_map(|packet| match packet {
        Packet::FlagWarUpdate(FlagWarUpdate::Notice {
            notice: FlagWarNotice::Clock { .. },
        }) => None,
        Packet::FlagWarUpdate(update) => Some(update),
        _ => None,
    });
    updates.collect()
}

fn notice(notice: FlagWarNotice) -> Vec<FlagWarUpdate> {
    vec![FlagWarUpdate::Notice { notice }]
}

/// The client of `session` asks to register, or to take that back.
fn ask(world: &mut World, session: SessionId) -> Vec<FlagWarUpdate> {
    told(world, session);
    send(world, session, FlagWarRequest);
    told(world, session)
}

/// Four characters register, and their teams come in: who is in the one and who in the other.
/// They fight in less than ten seconds.
fn two_against_two(refdata: RefData) -> (World, [Cast; 2]) {
    let (mut world, cast) = town(refdata, 4);
    assert!(open(&mut world));
    for (session, _) in &cast {
        assert_eq!(ask(&mut world, *session), notice(FlagWarNotice::Done));
    }
    assert!(hurry(&mut world));
    seconds(&mut world, 61);
    let mut teams = [vec![], vec![]];
    for (session, _) in cast {
        let uid = arrive(&mut world, session);
        let (_, side) = side(&world, uid).expect("it is in the match");
        teams[side as usize].push((session, uid));
    }
    assert_eq!(teams.each_ref().map(Vec::len), [2, 2]);
    (world, teams)
}

/// The character of `session` is at (`x`, `z`) of the cave all at once; its new unique id.
fn go(world: &mut World, session: SessionId, x: f32, z: f32) -> u32 {
    let uid = world.uid(session).unwrap();
    let here = own(world, uid).position;
    assert!(start_teleport(world, uid, Position { x, z, ..here }));
    arrive(world, session)
}

/// The character of `session` walks for a while, straight to (`x`, `z`) of the cave.
fn walk(world: &mut World, session: SessionId, x: i32, z: i32) {
    let region = CAVE;
    send(
        world,
        session,
        MovementRequest::ToLocation { region, x, y: 0, z },
    );
    seconds(world, 20);
}

/// The client of `session` clicks on the NPC of the model `ref_id`.
fn click(world: &mut World, session: SessionId, ref_id: u32) {
    let npc = npc(world, ref_id);
    select(world, session, npc);
}

/// No1 registers alone and is too few. Without a match there is nothing more to tell.
#[test]
fn everybody_is_told_how_a_round_goes_by() {
    let (mut world, cast) = town(refdata(), 2);
    assert!(open(&mut world));
    assert!(!open(&mut world), "there is one");
    ask(&mut world, cast[1].0);
    let seen = over(&mut world, cast[0].0, 2_200 * STEPS_PER_SECOND);
    let seen = seen.into_iter().filter_map(|(step, packet)| match packet {
        Packet::FlagWarUpdate(update) => Some((step / STEPS_PER_SECOND, update)),
        _ => None,
    });
    let expected = [
        (0, FlagWarUpdate::Opens),
        (600, FlagWarUpdate::Shuts),
        (600, FlagWarUpdate::InFiveMinutes),
        (840, FlagWarUpdate::InOneMinute),
    ];
    assert_eq!(seen.collect::<Vec<_>>(), expected);
    let heard = told(&mut world, cast[1].0);
    assert!(heard.ends_with(&notice(FlagWarNotice::TooFew)));
    assert!(open(&mut world), "the last one is over");
}

#[test]
fn who_registered_can_take_that_back() {
    let (mut world, cast) = town(refdata(), 1);
    let session = cast[0].0;
    let offer = |world: &mut World, npc: u32| {
        frames(world, session);
        click(world, session, npc);
        let sent = world.take_frames(session).into_iter();
        let read = sent.map(|frame| Packet::deserialize(frame.opcode, frame.body).unwrap());
        let mut answers = read.filter_map(|packet| match packet {
            Packet::SelectEntityResponse(answer) => Some(answer.flag_war()),
            _ => None,
        });
        answers.next().expect("an answer")
    };
    assert_eq!(offer(&mut world, OTHER), None);
    assert_eq!(ask(&mut world, session), notice(FlagWarNotice::Shut));
    open(&mut world);
    for offered in [FlagWarOffer::Register, FlagWarOffer::Withdraw] {
        assert_eq!(offer(&mut world, HOST), Some(offered));
        assert_eq!(ask(&mut world, session), notice(FlagWarNotice::Done));
    }
    assert_eq!(offer(&mut world, HOST), Some(FlagWarOffer::Register));
}

#[test]
fn who_may_not_come_is_told_why() {
    let (mut world, cast) = town(refdata(), 2);
    let [(ada, a), (bela, b)] = cast[..] else {
        panic!("two came");
    };
    open(&mut world);
    own(&mut world, a).max_level = 19;
    let refusal = notice(FlagWarNotice::LevelTooLow);
    assert_eq!(ask(&mut world, ada), refusal);
    own(&mut world, a).max_level = 20;
    let suit = Item::one(SUIT_SLOT, SUITS[0]);
    own(&mut world, a).equipment.push(suit);
    let refusal = notice(FlagWarNotice::CannotRegister);
    assert_eq!(ask(&mut world, ada), refusal);

    assert_eq!(ask(&mut world, bela), notice(FlagWarNotice::Done));
    own(&mut world, b).equipment.push(suit);
    seconds(&mut world, 601);
    own(&mut world, a).equipment.pop();
    assert_eq!(ask(&mut world, ada), notice(FlagWarNotice::Shut));
    told(&mut world, bela);
    seconds(&mut world, 300);
    let last = notice(FlagWarNotice::CannotCome);
    assert!(told(&mut world, bela).ends_with(&last));
}

/// Ada takes the flag in the middle, which takes her a while, cannot fight as long as she
/// carries it, and places it on the flagpole of her team. That wins, gets a trophy each, and has
/// a minute to leave. The other leaves at once.
#[test]
fn the_team_that_has_the_flag_at_the_end_wins() {
    let (mut world, [ours, theirs]) = two_against_two(refdata());
    let ([(ada, _), (bela, b)], [(cleo, _), _]) = (&ours[..], &theirs[..]) else {
        panic!("two in a team");
    };
    let everybody = [*ada, *bela, *cleo];
    let told_to_all = |world: &mut World| everybody.map(|session| told(world, session));
    seconds(&mut world, 10);
    let a = go(&mut world, *ada, 992.0, -330.0);
    let c = go(&mut world, *cleo, 992.0, -350.0);
    let by = own(&mut world, a).name.clone();
    told_to_all(&mut world);

    click(&mut world, *ada, FLAG);
    let begins = [FlagWarUpdate::AtFlagpole { unique_id: a }];
    let heard = told_to_all(&mut world);
    assert_eq!(heard, [(); 3].map(|()| begins.to_vec()));
    click(&mut world, *cleo, FLAG);
    let taken = notice(FlagWarNotice::FlagIsTaken);
    assert_eq!(told(&mut world, *cleo), taken);
    seconds(&mut world, 4);
    assert_eq!(told(&mut world, *ada), []);
    seconds(&mut world, 1);
    let mine = notice(FlagWarNotice::FlagTaken { by: by.clone() });
    let heard = [mine.clone(), mine, notice(FlagWarNotice::FoeTookFlag)];
    assert_eq!(told_to_all(&mut world), heard);
    npc(&world, EMPTY);
    assert_eq!(refused(&mut world, *ada, attack(c)), Some(0x3006));

    walk(&mut world, *ada, 1_578, 190);
    click(&mut world, *ada, OWN);
    told_to_all(&mut world);
    seconds(&mut world, 5);
    let side = ArenaSide::A;
    let placed = notice(FlagWarNotice::FlagPlaced { side, by });
    assert_eq!(told_to_all(&mut world), [(); 3].map(|()| placed.clone()));

    seconds(&mut world, 1_180);
    let with = |last| [FlagWarUpdate::Over, FlagWarUpdate::Notice { notice: last }].to_vec();
    let [won, lost] = [FlagWarNotice::Won, FlagWarNotice::Lost].map(with);
    assert_eq!(told_to_all(&mut world), [won.clone(), won, lost]);
    assert_eq!([a, *b].map(|uid| trophies(&mut world, uid)), [1, 1]);
    let home = |world: &mut World, session| {
        let uid = arrive(world, session);
        (own(world, uid).position.region, trophies(world, uid))
    };
    assert_eq!(home(&mut world, *cleo), (REGION, 0));
    seconds(&mut world, 60);
    assert_eq!(told(&mut world, *ada), [FlagWarUpdate::Ends]);
    assert_eq!(home(&mut world, *ada), (REGION, 1));
}

/// While Ada takes the flag, whatever her client asks for is refused. After that she may take off
/// her sword again.
#[test]
fn who_takes_a_flag_does_nothing_else() {
    let (mut world, [ours, _]) = two_against_two(refdata());
    let (ada, _) = ours[0];
    seconds(&mut world, 10);
    let a = go(&mut world, ada, 992.0, -330.0);
    let ask = |world: &mut World, request: Packet| {
        frames(world, ada);
        send(world, ada, request);
        frames(world, ada)
    };
    let goes = MovementRequest::ToLocation {
        region: CAVE,
        x: 992,
        y: 0,
        z: -340,
    };
    let (slot, type_id) = (13, 0x08EC);
    let sword = InventoryOperationRequest::Move(InventoryMoveRequest {
        source: 6,
        target: 13,
        amount: 1,
    });
    let asked = [
        (Packet::from(goes), None),
        (ItemUseRequest::Simple { slot, type_id }.into(), None),
        (sword.clone().into(), Some((0xB034, vec![2, 0x1D, 0x18]))),
        (
            SelectEntityRequest { unique_id: a }.into(),
            Some((0xB045, vec![2, 0x06, 0x60])),
        ),
        (attack(a).into(), Some((0xB074, vec![3, 0, 0x04, 0x40]))),
    ];
    click(&mut world, ada, FLAG);
    for (request, refused) in asked {
        assert_eq!(ask(&mut world, request), Vec::from_iter(refused));
    }
    seconds(&mut world, 5);
    let taken_off = (0xB034, vec![1, 0, 6, 13, 1, 0, 0]);
    assert!(ask(&mut world, sword.into()).contains(&taken_off));
}

/// Who carries a flag has the buff of that within a second, and loses it as soon without one.
#[test]
fn who_carries_a_flag_has_its_buff() {
    let (mut world, [ours, _]) = two_against_two(refdata());
    let (ada, _) = ours[0];
    let buffs = |world: &mut World| {
        let mut told = opcodes(&frames(world, ada));
        told.retain(|opcode| [0xB0BD, 0xB072].contains(opcode));
        told
    };
    seconds(&mut world, 10);
    let a = go(&mut world, ada, 992.0, -330.0);
    let carries = |world: &World| team_in_match(world, a).map(|[.., carries]| carries);
    assert_eq!(carries(&world), Some(0));
    click(&mut world, ada, FLAG);
    seconds(&mut world, 6);
    assert_eq!(buffs(&mut world), [0xB0BD]);
    assert_eq!(carries(&world), Some(1));
    seconds(&mut world, 58);
    assert_eq!(buffs(&mut world), [0; 0]);
    seconds(&mut world, 2);
    assert_eq!(buffs(&mut world), [0xB072]);
}

/// The flag lies where its carrier falls, and whoever clicks on it has it at once, but not for
/// longer than a minute.
#[test]
fn who_falls_loses_the_flag() {
    let (mut world, [ours, theirs]) = two_against_two(refdata());
    let ((ada, _), (cleo, _)) = (ours[0], theirs[0]);
    seconds(&mut world, 10);
    let a = go(&mut world, ada, 992.0, -330.0);
    let c = go(&mut world, cleo, 992.0, -335.0);
    let by = own(&mut world, c).name.clone();
    click(&mut world, ada, FLAG);
    seconds(&mut world, 7);
    told(&mut world, cleo);

    own(&mut world, a).hp = 1;
    send(&mut world, cleo, attack(a));
    seconds(&mut world, 5);
    assert!(world.player(a).unwrap().dead);
    let dropped = notice(FlagWarNotice::FlagDropped);
    assert_eq!(told(&mut world, cleo), dropped);
    click(&mut world, cleo, FALLEN);
    let taken = notice(FlagWarNotice::FlagTaken { by });
    assert_eq!(told(&mut world, cleo), taken);
    seconds(&mut world, 59);
    assert_eq!(told(&mut world, cleo), []);
    seconds(&mut world, 1);
    assert_eq!(told(&mut world, cleo), dropped);
}

#[test]
fn a_foe_of_about_ones_level_brings_a_trophy() {
    let (mut world, [ours, theirs]) = two_against_two(refdata());
    let (a, c) = (ours[0].1, theirs[0].1);
    for (level, brings) in [(30, 0), (29, 1)] {
        own(&mut world, c).level = level;
        died(&mut world, a, c, CharacterDied::FREE_BATTLE);
        assert_eq!(trophies(&mut world, c), brings);
    }
}

/// In the first room is Ada, and in the second, beyond x = 1580, the gate of her team. One of
/// ten monsters has its key.
#[test]
fn a_key_opens_the_gate_of_who_finds_it() {
    let room = |x| Position::at(CAVE, x, 0.0, 200.0);
    let rooms = Ground::default().with_floor(room(1_560.0), 0.0, 8);
    let rooms = rooms.with_floor(room(1_600.0), 0.0, 8);
    let mut refdata = refdata();
    refdata.ground = rooms.with_zone("structure_pos_event_gate_red_r00");
    let (mut world, [ours, theirs]) = two_against_two(refdata);
    let ((ada, _), (bela, _), (cleo, _)) = (ours[0], ours[1], theirs[0]);
    seconds(&mut world, 10);
    let through = |world: &mut World| {
        let a = go(world, ada, 1_560.0, 200.0);
        told(world, ada);
        walk(world, ada, 1_600, 200);
        (own(world, a).position.x, told(world, ada))
    };
    let (x, heard) = through(&mut world);
    assert!((1_565.0..1_580.0).contains(&x), "{x}");
    assert_eq!(heard, notice(FlagWarNotice::GateShut));

    let a = world.uid(ada).unwrap();
    let key = |world: &World| {
        let mut npcs = world.npcs();
        let key = npcs.find(|(_, npc)| npc.ref_id == KEY)?;
        Some(key.1.position)
    };
    let monsters: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    assert_eq!(monsters.len(), 20);
    let mut monsters = monsters.into_iter();
    let there = loop {
        if let Some(there) = key(&world) {
            break there;
        }
        let monster = monsters.next().expect("one had a key");
        assert!(slay(&mut world, Some(a), monster));
    };
    let a = go(&mut world, ada, there.x, there.z);
    let by = own(&mut world, a).name.clone();
    let everybody = [ada, bela, cleo];
    let told_to_all = |world: &mut World| everybody.map(|session| told(world, session));
    told_to_all(&mut world);
    click(&mut world, ada, KEY);
    let found = notice(FlagWarNotice::KeyFound {
        zone: 233,
        side: ArenaSide::A,
        by,
    });
    assert_eq!(told_to_all(&mut world), [found.clone(), found, vec![]]);
    assert_eq!(key(&world), None);
    assert_eq!(through(&mut world), (1_600.0, vec![]));
}

/// Nobody puts a cape on, and no guild declares war on another.
#[test]
fn nobody_changes_its_foes_in_a_round() {
    let (mut world, [first, _]) = two_against_two(refdata());
    let (session, _) = first[0];
    let cape = CapeRequest { cape: 1 };
    let war = GuildWarStartRequest {
        guild: String::from("Guild"),
        terms: GuildWarTerms {
            kind: 0,
            period: GuildWarTerms::lasting(0, 1, 0),
            goal: 0,
            stake: 0,
        },
    };
    let asked = [
        (Packet::from(cape), 0xB516, [2, 0x06, 0x80]),
        (war.into(), 0xB110, [2, 0x79, 0x4C]),
    ];
    for (request, opcode, refused) in asked {
        frames(&mut world, session);
        send(&mut world, session, request);
        assert!(frames(&mut world, session).contains(&(opcode, refused.to_vec())));
    }
}
