//! Rounds of the Battle Arena, from the first word of one to the way home. No capture has a
//! fight: what is expected of one is the original's [F OpenVSRO, e404152d5].

use packets::agent::barena::{
    ArenaGame, ArenaKind, ArenaNotice, ArenaOffer, ArenaOutcome, ArenaRank, ArenaRegistration,
    ArenaRequest, ArenaSide, ArenaUpdate,
};
use packets::agent::guild::GuildCreateRequest;
use packets::agent::ingame::{CharacterDied, GetUpRequest, ObjectActionRequest};
use packets::agent::party::PartySetup;
use packets::Packet;

use super::entry::may_come;
use super::rounds::{hurry, open, Rounds};
use crate::arena::{Arena, ArenaMonsters};
use crate::features::combat::api::slay;
use crate::features::jobs::goes_by;
use crate::features::testing::client::select;
use crate::features::testing::fight::{
    self, armed, attack, learn_one, over, refused, untouchable_for,
};
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{
    arrive, character, enter, found_party, frames, npc, npc_row, opcodes, own_record, row, send,
    shard, steps, REGION,
};
use crate::gameworld::GameWorld;
use crate::layer::Layer;
use crate::nest::Tactics;
use crate::outfit::SUIT_SLOT;
use crate::refdata::RefData;
use crate::store::{Character, Item, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

mod bars;

type Cast = Vec<(SessionId, u32)>;

const GAME: ArenaGame = ArenaGame::Score;
const GENERAL: u32 = 2021;
const MANAGER: u32 = 24_642;
/// The region of the arena.
const PIT: u16 = 24_000;
/// Between the two gates, which are 5 units apart.
const BETWEEN: f32 = 102.5;

/// An arena with one Mangnyang, for teams of eight at most, and in the town its manager and a
/// general, who is there for guilds.
fn refdata() -> RefData {
    let mut refdata = fight::arena("");
    let general = npc_row(GENERAL, "NPC_CH_GENARAL_SP");
    refdata.add_characters(&general).unwrap();
    let manager = npc_row(MANAGER, "NPC_BATTLE_ARENA_MANAGER");
    refdata.add_characters(&manager).unwrap();
    let there = [GENERAL, MANAGER].map(|npc| format!("{npc}\t25000\t990.0\t0.0\t1419.0\r\n"));
    refdata.add_npcs(&there.concat()).unwrap();
    add_suits(&mut refdata);
    let coin = [
        (1, "25834"),
        (2, "ITEM_ETC_ARENA_COIN"),
        (9, "3"),
        (10, "3"),
        (11, "5"),
        (12, "1"),
        (57, "200"),
    ];
    refdata.add_items(&row(161, &coin)).unwrap();
    refdata.add_levels("20\t282000\t53\t0\t0\t470").unwrap();
    let regions = format!("{PIT}\t0\t0\tx\tx\t1\t1\t-1\n");
    refdata.add_regions(&regions).unwrap();
    let gate = |id, x| format!("1\t{id}\tGATE\t0\tx\t{PIT}\t{x}\t0\t100\t0\t0\t0\t1\n");
    let gates = gate(21, 100) + &gate(22, 105);
    refdata.add_teleports([&gates, "", ""]).unwrap();
    let world = GameWorld {
        copies: 2,
        players: 16,
        ..GameWorld::default()
    };
    refdata.worlds.insert(48, world);
    let monsters = ArenaMonsters {
        ref_id: 1933,
        rarity: 0,
        tactics: Tactics::default(),
        around: Position::at(PIT, 110.0, 0.0, 100.0),
        radius: 0.0,
        levels: 1,
        count: 1,
        delay: 20,
        points: 1,
    };
    let arena = Arena {
        world: 48,
        gates: [21, 22],
        rewards: [15.0, 3.0, 5.0],
        monsters: vec![monsters],
        poles: vec![],
    };
    refdata.arenas.insert((GAME, 8), arena);
    refdata
}

/// The arena is one for flags: two are in the middle, and the flagpole of each team has none.
/// All of them are within reach of who has just come in.
fn with_flags() -> RefData {
    let mut refdata = refdata();
    for id in 26_840..=26_846 {
        refdata.add_characters(&npc_row(id, "NPC")).unwrap();
    }
    let buff = "31202 919 1 1 0 0 0 0 0 bbuf dura 60000";
    learn_one(&mut refdata, buff, false);
    let arena = refdata.arenas.remove(&(GAME, 8)).unwrap();
    let pole = |side, flies, z| (side, flies, Position::at(PIT, BETWEEN, 0.0, z));
    let arena = Arena {
        monsters: vec![],
        poles: vec![
            pole(None, true, 95.0),
            pole(None, true, 105.0),
            pole(Some(ArenaSide::A), false, 90.0),
            pole(Some(ArenaSide::B), false, 110.0),
        ],
        ..arena
    };
    refdata.arenas.insert((ArenaGame::Flag, 8), arena);
    refdata
}

/// `count` characters of level 20 in a town, No0, No1 and so on, whose ids in the store are 1,
/// 2 and so on. No round begins by itself.
fn town(count: usize) -> (World, Cast) {
    town_of(refdata(), count)
}

fn town_of(refdata: RefData, count: usize) -> (World, Cast) {
    let cast = (0..count).map(|at| Character {
        level: 20,
        max_level: 20,
        gold: 600_000,
        ..armed(character(&format!("No{at}"), 980.0, 1419.0))
    });
    let (mut world, cast) = shard(refdata, |_| {}, cast.collect());
    world.state_mut::<Rounds>().plan.clear();
    (world, cast)
}

fn seconds(world: &mut World, n: u64) {
    steps(world, n * STEPS_PER_SECOND);
}

fn own(world: &mut World, uid: u32) -> &mut Character {
    &mut world.player_mut(uid).unwrap().character
}

/// The region of the character `uid`, how far east it is there, and its layer.
fn place(world: &World, uid: u32) -> (u16, f32, Layer) {
    let at = world.player(uid).unwrap().character.position;
    (at.region, at.x, at.layer)
}

/// What the client of `session` was told of the arena since the last call, but for the time
/// that is left.
fn told(world: &mut World, session: SessionId) -> Vec<ArenaUpdate> {
    let sent = world.take_frames(session).into_iter();
    let read = sent.map(|frame| Packet::deserialize(frame.opcode, frame.body).unwrap());
    let updates = read.filter_map(|packet| match packet {
        Packet::ArenaUpdate(ArenaUpdate::Notice {
            notice: ArenaNotice::Clock { .. },
        }) => None,
        Packet::ArenaUpdate(update) => Some(update),
        _ => None,
    });
    updates.collect()
}

/// The answer to `request` from the client of `session`.
fn ask(world: &mut World, session: SessionId, request: ArenaRequest) -> ArenaNotice {
    told(world, session);
    send(world, session, request);
    match &told(world, session)[..] {
        [ArenaUpdate::Notice { notice }] => notice.clone(),
        other => panic!("one answer, not {other:?}"),
    }
}

fn register(kind: ArenaKind, members: &[u32]) -> ArenaRequest {
    ArenaRequest::Register {
        kind,
        game: GAME,
        members: members.to_vec(),
    }
}

/// A round of `kind` for which each of `by` registers, for those with the ids `named` too.
fn round(world: &mut World, kind: ArenaKind, by: &[(SessionId, u32)], named: &[u32]) {
    let change = ArenaRegistration::Registered { kind };
    assert!(open(world, kind));
    for (session, _) in by {
        let answer = ask(world, *session, register(kind, named));
        let change = change.clone();
        assert_eq!(answer, ArenaNotice::Registration { change });
    }
}

/// The teams of the round of `kind` come in, as in [`arrivals`]. A second of the round is over
/// then.
fn come_in(world: &mut World, kind: ArenaKind, cast: &[(SessionId, u32)]) -> [Cast; 2] {
    assert!(hurry(world, kind));
    seconds(world, 61);
    arrivals(world, cast)
}

/// The clients of the teams load the arena: who of `cast` is in which of the two, with their new
/// unique ids.
fn arrivals(world: &mut World, cast: &[(SessionId, u32)]) -> [Cast; 2] {
    let mut teams = [vec![], vec![]];
    for (session, _) in cast {
        if opcodes(&frames(world, *session)).contains(&0x34B5) {
            let uid = arrive(world, *session);
            let (region, x, layer) = place(world, uid);
            assert_eq!((region, layer), (PIT, Layer::copy(48, 1)));
            teams[usize::from(x > BETWEEN)].push((*session, uid));
        }
    }
    teams
}

/// Two against two who registered alone. A second of the round is over.
fn two_against_two() -> (World, [Cast; 2]) {
    let (mut world, cast) = town(4);
    round(&mut world, ArenaKind::Random, &cast, &[]);
    let teams = come_in(&mut world, ArenaKind::Random, &cast);
    assert_eq!(teams.each_ref().map(Vec::len), [2, 2]);
    (world, teams)
}

/// The character of `session` strikes the character `target`, whom one blow is enough for,
/// until it falls.
fn kills(world: &mut World, session: SessionId, target: u32) {
    own(world, target).hp = 1;
    send(world, session, attack(target));
    for _ in 0..10 * STEPS_PER_SECOND {
        if world.player(target).unwrap().dead {
            return;
        }
        world.step();
    }
    panic!("it lives");
}

/// The monster of the arena, if it lives.
fn monster(world: &World) -> Option<u32> {
    let (uid, _) = world.monsters().find(|(_, monster)| monster.hp > 0)?;
    Some(uid)
}

/// The score, with who has most of it: its team, its name and its points.
fn score(a: u32, b: u32, best: &[(usize, String, u32)]) -> ArenaUpdate {
    let best = best.iter().map(|(team, name, points)| ArenaRank {
        team: *team as u8,
        name: name.clone(),
        points: *points,
    });
    let best = best.collect();
    let notice = ArenaNotice::Score { a, b, best };
    ArenaUpdate::Notice { notice }
}

/// No1 registers alone and is too few.
#[test]
fn everybody_is_told_how_a_round_goes_by() {
    let (mut world, cast) = town(2);
    let (kind, game, unused) = (ArenaKind::Random, GAME, 0);
    round(&mut world, kind, &cast[1..], &[]);
    assert!(!open(&mut world, kind), "there is one");
    let seen = over(&mut world, cast[0].0, 901 * STEPS_PER_SECOND);
    let seen = seen.into_iter().filter_map(|(step, packet)| match packet {
        Packet::ArenaUpdate(update) => Some((step / STEPS_PER_SECOND, update)),
        _ => None,
    });
    let games = game.bit();
    let expected = [
        (0, ArenaUpdate::Opens { kind, games }),
        (300, ArenaUpdate::Shuts { kind, unused }),
        (300, ArenaUpdate::InFiveMinutes { kind, unused }),
        (540, ArenaUpdate::InOneMinute { kind, unused }),
        (600, ArenaUpdate::Gathers { kind, game }),
        (900, ArenaUpdate::Ends { kind }),
    ];
    assert_eq!(seen.collect::<Vec<_>>(), expected);
    let notice = ArenaNotice::TooFew;
    assert!(told(&mut world, cast[1].0).contains(&ArenaUpdate::Notice { notice }));
}

/// Of several reasons the one that comes first in the original is told.
#[test]
fn who_may_not_register_is_told_why() {
    let (mut world, cast) = town(2);
    let [(ada, a), (bela, _)] = cast[..] else {
        panic!("two came in");
    };
    let alone = |kind| register(kind, &[]);
    let [random, party, guild, job] = [
        ArenaKind::Random,
        ArenaKind::Party,
        ArenaKind::Guild,
        ArenaKind::Job,
    ];
    world.player_mut(a).unwrap().dead = true;
    assert_eq!(may_come(&world, a, job), Err(ArenaNotice::Busy));
    world.player_mut(a).unwrap().dead = false;
    own(&mut world, a).max_level = 19;
    let answer = ask(&mut world, ada, alone(party));
    assert_eq!(answer, ArenaNotice::LevelTooLow);
    own(&mut world, a).max_level = 20;
    assert_eq!(ask(&mut world, ada, alone(party)), ArenaNotice::Shut);
    for kind in [random, party, guild, job] {
        assert!(open(&mut world, kind));
    }
    assert_eq!(ask(&mut world, ada, alone(party)), ArenaNotice::NoLeader);
    assert_eq!(ask(&mut world, ada, alone(guild)), ArenaNotice::NoMaster);
    assert_eq!(ask(&mut world, ada, alone(job)), ArenaNotice::WrongSuit);
    let flags = ArenaRequest::Register {
        kind: random,
        game: ArenaGame::Flag,
        members: vec![],
    };
    let answer = ask(&mut world, ada, flags);
    assert_eq!(answer, ArenaNotice::Shut, "there is no such arena");

    founds(&mut world, ada, "Reds");
    let named = register(guild, &[1, 2]);
    assert_eq!(ask(&mut world, ada, named), ArenaNotice::GuildTooSmall);
    found_party(&mut world, &cast, PartySetup::EXP_SHARED);
    let answer = ask(&mut world, ada, alone(party));
    assert_eq!(answer, ArenaNotice::PartyTooSmall);
    assert_eq!(ask(&mut world, bela, alone(party)), ArenaNotice::NoLeader);

    let suit = Item::one(SUIT_SLOT, SUITS[0]);
    own(&mut world, a).equipment.push(suit);
    let answer = ask(&mut world, ada, alone(random));
    assert_eq!(answer, ArenaNotice::WrongSuit);
    let change = ArenaRegistration::Registered { kind: job };
    let answer = ask(&mut world, ada, alone(job));
    assert_eq!(answer, ArenaNotice::Registration { change });
    let answer = ask(&mut world, ada, alone(job));
    assert_eq!(answer, ArenaNotice::AlreadyRegistered);
    let change = ArenaRegistration::Canceled { kind: job };
    let answer = ask(&mut world, ada, ArenaRequest::Cancel);
    assert_eq!(answer, ArenaNotice::Registration { change });
    let answer = ask(&mut world, ada, ArenaRequest::Cancel);
    assert_eq!(answer, ArenaNotice::Refused);
    assert!(hurry(&mut world, job));
    assert_eq!(ask(&mut world, ada, alone(job)), ArenaNotice::Shut);
}

/// Of two rounds at a time the one is named that shuts first, and who has registered hears that
/// alone. Of any other NPC nobody hears of them.
#[test]
fn the_manager_says_what_one_can_register_for() {
    let (mut world, cast) = town(1);
    let session = cast[0].0;
    let says = |world: &mut World, model: u32| {
        frames(world, session);
        let npc = npc(world, model);
        select(world, session, npc);
        let sent = world.take_frames(session).into_iter();
        let read = sent.map(|frame| Packet::deserialize(frame.opcode, frame.body).unwrap());
        let mut answers = read.filter_map(|packet| match packet {
            Packet::SelectEntityResponse(answer) => Some(answer.arena()),
            _ => None,
        });
        answers.next().expect("an answer")
    };
    let offer = |kind| {
        let games = GAME.bit();
        Some(ArenaOffer::Open { kind, games })
    };
    assert_eq!(says(&mut world, MANAGER), Some(ArenaOffer::None));
    open(&mut world, ArenaKind::Job);
    open(&mut world, ArenaKind::Random);
    assert_eq!(says(&mut world, MANAGER), offer(ArenaKind::Random));
    assert_eq!(says(&mut world, GENERAL), None);
    seconds(&mut world, 300);
    assert_eq!(says(&mut world, MANAGER), offer(ArenaKind::Job));
    let suit = Item::one(SUIT_SLOT, SUITS[0]);
    own(&mut world, cast[0].1).equipment.push(suit);
    ask(&mut world, session, register(ArenaKind::Job, &[]));
    assert_eq!(says(&mut world, MANAGER), Some(ArenaOffer::Registered));
}

/// Everybody is safe until the fight begins, and nobody ever strikes one of its own team.
#[test]
fn the_teams_fight_for_so_long_and_no_longer() {
    let (mut world, [first, second]) = two_against_two();
    let [(ada, a), (_, friend)] = first[..] else {
        panic!("two in a team");
    };
    let foe = second[0].1;
    let beside = own(&mut world, a).position;
    own(&mut world, foe).position = beside;
    let mob = monster(&world).unwrap();
    let strikes = |world: &mut World, target| {
        let refusal = refused(world, ada, attack(target));
        send(world, ada, ObjectActionRequest::Cancel);
        refusal
    };
    assert_eq!(strikes(&mut world, foe), Some(0x3006));
    assert_eq!(strikes(&mut world, mob), Some(0x3006));
    seconds(&mut world, 11);
    assert_eq!(strikes(&mut world, foe), Some(0x3006));
    told(&mut world, ada);
    seconds(&mut world, 3);
    let begins = ArenaUpdate::Fights { length_ms: 300_000 };
    assert_eq!(told(&mut world, ada), [begins]);
    assert_eq!(strikes(&mut world, friend), Some(0x3006));
    assert_eq!(strikes(&mut world, foe), None);
    seconds(&mut world, 268);
    assert_eq!(strikes(&mut world, foe), None);
    seconds(&mut world, 2);
    assert_eq!(strikes(&mut world, foe), Some(0x3006));
    assert_eq!(strikes(&mut world, mob), Some(0x3006));
}

/// One of the first team kills the monster, for which another comes, and one of the second one
/// of the first, who stays dead. At the end all get what that brings, and are where they came
/// from, alive.
#[test]
fn a_team_gets_points_for_whom_its_members_kill() {
    let (mut world, [first, second]) = two_against_two();
    let [(ada, a), (bela, b)] = first[..] else {
        panic!("two in a team");
    };
    let (cleo, c) = second[0];
    let [name_a, name_c] = [a, c].map(|uid| own(&mut world, uid).name.clone());
    seconds(&mut world, 15);
    let all = [ada, bela, cleo, second[1].0];
    let told_to_all = |world: &mut World| all.map(|session| told(world, session));
    told_to_all(&mut world);

    let mob = monster(&world).unwrap();
    assert!(slay(&mut world, Some(a), mob));
    seconds(&mut world, 1);
    let one = score(1, 0, &[(0, name_a.clone(), 1)]);
    let got = |points| ArenaUpdate::Notice {
        notice: ArenaNotice::Points { points },
    };
    let of_others = vec![one.clone()];
    let expected = [
        vec![got(1), one],
        of_others.clone(),
        of_others.clone(),
        of_others,
    ];
    assert_eq!(told_to_all(&mut world), expected);

    kills(&mut world, cleo, b);
    let fell = (0x3011, vec![CharacterDied::FREE_BATTLE]);
    assert!(frames(&mut world, bela).contains(&fell));
    seconds(&mut world, 3);
    let both = score(1, 6, &[(1, name_c, 6), (0, name_a, 1)]);
    assert_eq!(told(&mut world, ada), [both.clone()]);
    assert_eq!(told(&mut world, cleo), [got(6), both]);

    assert_eq!(monster(&world), None);
    seconds(&mut world, 20);
    assert!(monster(&world).is_some());

    told_to_all(&mut world);
    seconds(&mut world, 300 - 15 - 39);
    let kind = ArenaKind::Random;
    let brings = |outcome, coins, skill_exp| ArenaUpdate::Rewards {
        kind,
        outcome,
        coins,
        skill_exp,
    };
    let lost = brings(ArenaOutcome::Lost, 1, 3 * 470);
    let won = brings(ArenaOutcome::Won, 5, 15 * 470);
    let expected = [&lost, &lost, &won, &won].map(|brings| vec![brings.clone()]);
    assert_eq!(told_to_all(&mut world), expected);
    let coins = [a, b, c].map(|uid| own(&mut world, uid).bag[0]);
    let coins = coins.map(|item| (item.ref_id, item.count));
    assert_eq!(coins, [(25_834, 1), (25_834, 1), (25_834, 5)]);

    seconds(&mut world, 15);
    let ends = ArenaUpdate::Ends { kind };
    assert_eq!(
        told_to_all(&mut world),
        [(); 4].map(|()| vec![ends.clone()])
    );
    for session in all {
        let uid = arrive(&mut world, session);
        assert_eq!(place(&world, uid), (REGION, 980.0, Layer::SHARED));
        assert!(!world.player(uid).unwrap().dead);
    }
}

/// One of the first team brings a flag from the middle to its flagpole, and one of the second
/// kills another. A flag counts more than that.
#[test]
fn the_team_with_more_flags_wins() {
    /// A flagpole in the middle with its flag, and that of the first team without one.
    const FLAG: u32 = 26_845;
    const OWN: u32 = 26_842;
    let (mut world, cast) = town_of(with_flags(), 4);
    let (kind, game) = (ArenaKind::Random, ArenaGame::Flag);
    assert!(open(&mut world, kind));
    for (session, _) in &cast {
        let members = vec![];
        let request = ArenaRequest::Register {
            kind,
            game,
            members,
        };
        send(&mut world, *session, request);
    }
    let [first, second] = come_in(&mut world, kind, &cast);
    let [(ada, a), (bela, b)] = first[..] else {
        panic!("two in a team");
    };
    let all = [ada, bela, second[0].0, second[1].0];
    let told_to_all = |world: &mut World| all.map(|session| told(world, session));
    let click = |world: &mut World, model| {
        let pole = npc(world, model);
        select(world, ada, pole);
    };
    let hears = |notice| ArenaUpdate::Notice { notice };
    let by = own(&mut world, a).name.clone();
    seconds(&mut world, 15);
    told_to_all(&mut world);

    click(&mut world, FLAG);
    let begins = vec![hears(ArenaNotice::AtFlagpole)];
    let expected = [begins, vec![], vec![], vec![]];
    assert_eq!(told_to_all(&mut world), expected);
    seconds(&mut world, 6);
    assert!(opcodes(&frames(&mut world, ada)).contains(&0xB0BD));
    let ours = vec![hears(ArenaNotice::FlagTaken { by: by.clone() })];
    let theirs = vec![hears(ArenaNotice::FoeTookFlag)];
    let expected = [vec![], ours, theirs.clone(), theirs];
    assert_eq!(told_to_all(&mut world), expected);
    click(&mut world, FLAG);
    assert_eq!(told(&mut world, ada), [hears(ArenaNotice::HasFlag)]);

    click(&mut world, OWN);
    told_to_all(&mut world);
    seconds(&mut world, 6);
    let side = ArenaSide::A;
    let placed = hears(ArenaNotice::FlagPlaced { side, by });
    let score = |a, b| hears(ArenaNotice::FlagScore { a, b });
    let expected = [(); 4].map(|()| vec![placed.clone(), score(1_000, 0)]);
    assert_eq!(told_to_all(&mut world), expected);
    kills(&mut world, second[0].0, b);
    seconds(&mut world, 3);
    let expected = [(); 4].map(|()| vec![score(1_000, 1)]);
    assert_eq!(told_to_all(&mut world), expected);

    seconds(&mut world, 255);
    let brings = |outcome, coins, skill_exp| {
        vec![ArenaUpdate::Rewards {
            kind,
            outcome,
            coins,
            skill_exp,
        }]
    };
    let won = brings(ArenaOutcome::Won, 5, 15 * 470);
    let lost = brings(ArenaOutcome::Lost, 1, 3 * 470);
    let expected = [won.clone(), won, lost.clone(), lost];
    assert_eq!(told_to_all(&mut world), expected);
}

/// Who fell asks twice for the way back, which it is told once, and is safe for a moment then.
/// So short before the end nobody is told so.
#[test]
fn who_falls_comes_back_at_its_gate() {
    let (mut world, [first, second]) = two_against_two();
    let ada = first[0].0;
    let (bela, b) = second[0];
    let gate = place(&world, b);
    let back = |world: &mut World| {
        seconds(world, 1);
        told(world, bela);
        for _ in 0..2 {
            send(world, bela, GetUpRequest::return_to_town());
        }
        told(world, bela)
    };
    seconds(&mut world, 15);
    kills(&mut world, ada, b);
    let notice = ArenaNotice::BackToGate;
    assert_eq!(back(&mut world), [ArenaUpdate::Notice { notice }]);
    own(&mut world, b).position.x += 50.0;
    seconds(&mut world, 9);
    assert!(world.player(b).unwrap().dead);
    seconds(&mut world, 2);
    assert_eq!(untouchable_for(&mut world, bela), 186);
    let b = world.uid(bela).unwrap();
    assert_eq!(place(&world, b), gate);
    assert!(!world.player(b).unwrap().dead);

    seconds(&mut world, 300 - 25 - 16 - 13 - 6);
    kills(&mut world, ada, b);
    assert_eq!(back(&mut world), []);
}

/// It comes back into the world where it was before the round. The score of its team stays, and
/// nobody reads its name any more.
#[test]
fn who_logs_out_is_in_no_team_any_more() {
    let (mut world, [first, second]) = two_against_two();
    let [(ada, a), (bela, b)] = first[..] else {
        panic!("two in a team");
    };
    let [gone, stays] = [a, b].map(|uid| own(&mut world, uid).name.clone());
    seconds(&mut world, 15);
    let mob = monster(&world).unwrap();
    assert!(slay(&mut world, Some(a), mob));
    world.disconnect(ada);
    kills(&mut world, bela, second[0].1);
    seconds(&mut world, 3);
    let last = told(&mut world, bela).pop();
    assert_eq!(last, Some(score(7, 0, &[(0, stays, 6)])));

    let (ada, a) = enter(&mut world, &gone);
    let entered = frames(&mut world, ada);
    assert_eq!(own_record(&world, &entered).extras.unwrap().team, 0xFF);
    assert_eq!(place(&world, a), (REGION, 980.0, Layer::SHARED));
}

/// The leaders register, and who is dead stays outside. The rest stay in their parties, and
/// their clients are told their teams.
#[test]
fn two_parties_meet_as_they_are() {
    let (mut world, cast) = town(10);
    for party in cast.chunks(5) {
        found_party(&mut world, party, PartySetup::EXP_SHARED);
    }
    let kind = ArenaKind::Party;
    round(&mut world, kind, &[cast[0], cast[5]], &[]);
    world.player_mut(cast[9].1).unwrap().dead = true;
    let teams = come_in(&mut world, kind, &cast);
    let sessions = teams.each_ref().map(|team| {
        let sessions = team.iter().map(|(session, _)| *session);
        sessions.collect::<Vec<_>>()
    });
    let of = |range: std::ops::Range<usize>| {
        let sessions = cast[range].iter().map(|(session, _)| *session);
        sessions.collect::<Vec<_>>()
    };
    let as_they_are = [of(0..5), of(5..9)];
    let mut sorted = sessions.clone();
    sorted.sort_by_key(|team| team[0] != cast[0].0);
    assert_eq!(sorted, as_they_are);
    for (side, team) in teams.iter().enumerate() {
        let (session, uid) = team[0];
        assert_eq!(world.comrades(uid).len(), 5);
        let entered = frames(&mut world, session);
        let extras = own_record(&world, &entered).extras.unwrap();
        assert_eq!(usize::from(extras.team), side);
    }
}

/// The master of each guild names who comes: only who is in it does, and here nobody else is.
#[test]
fn two_guilds_send_whom_their_masters_name() {
    let (mut world, cast) = town(3);
    for ((session, _), guild) in cast.iter().zip(["Reds", "Blues"]) {
        founds(&mut world, *session, guild);
    }
    let kind = ArenaKind::Guild;
    let named: Vec<u32> = (1..=10).collect();
    round(&mut world, kind, &cast[..2], &named);
    let teams = come_in(&mut world, kind, &cast);
    assert_eq!(teams.each_ref().map(Vec::len), [1, 1]);
    assert!(!teams.concat().iter().any(|(who, _)| *who == cast[2].0));
}

/// A trader and a hunter against two thieves. The others read their aliases, and what they get
/// is that of a round of guilds.
#[test]
fn the_two_sides_of_the_jobs_meet() {
    let (mut world, cast) = town(4);
    let [trader, thief, hunter] = SUITS;
    for ((_, uid), suit) in cast.iter().zip([trader, thief, hunter, thief]) {
        let suit = Item::one(SUIT_SLOT, suit);
        own(&mut world, *uid).equipment.push(suit);
        goes_by(
            &mut world,
            *uid,
            &format!("Alias{suit}", suit = suit.ref_id),
        );
    }
    let kind = ArenaKind::Job;
    round(&mut world, kind, &cast, &[]);
    let teams = come_in(&mut world, kind, &cast);
    let thieves = [cast[1].0, cast[3].0];
    let side = usize::from(teams[0][0].0 != cast[0].0);
    let of = |side: usize| [0, 1].map(|at| teams[side][at].0);
    assert_eq!([of(side), of(1 - side)], [[cast[0].0, cast[2].0], thieves]);

    seconds(&mut world, 15);
    let (session, uid) = teams[side][0];
    let mob = monster(&world).unwrap();
    assert!(slay(&mut world, Some(uid), mob));
    seconds(&mut world, 1);
    let points = [1 - side as u32, side as u32];
    let best = [(side, String::from("Alias201"), 1)];
    let last = told(&mut world, session).pop();
    assert_eq!(last, Some(score(points[0], points[1], &best)));
}

/// The character of `session`, by the general, founds the guild `name`.
fn founds(world: &mut World, session: SessionId, name: &str) {
    let npc_unique_id = npc(world, GENERAL);
    select(world, session, npc_unique_id);
    let name = name.to_owned();
    let request = GuildCreateRequest {
        npc_unique_id,
        name,
    };
    send(world, session, request);
    let uid = world.uid(session).unwrap();
    assert!(world.guild_of(uid).is_some());
}
