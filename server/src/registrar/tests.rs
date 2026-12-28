use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use packets::agent::entity_spawn::{parse_single_spawn, SpawnKind, SpawnedEntity};
use packets::agent::ingame::{
    LogoutRequest, LogoutResponse, LogoutSuccess, MovementAngleRequest, MovementRequest,
    TalkRequest, TalkResponse,
};
use packets::agent::inventory::{InventoryMoveRequest, InventoryOperationRequest};
use packets::agent::spawn_reader::GuildTag;
use packets::global::KeepAlive;

use super::*;
use crate::features::combat::api::{kill, strike};
use crate::features::testing;
use crate::features::testing::fight::{arena, armed, attack, MANGNYANG};
use crate::features::travel::api::start_teleport;
use crate::refdata::RefData;
use crate::store::{AccountId, MemoryStore};
use crate::tick::Stage;
use crate::world::{Event, Phase};

/// A world with these handlers alone, and a session on the title screen.
fn world_with(register: impl FnOnce(&mut Registrar)) -> (World, SessionId) {
    let mut registrar = Registrar::default();
    register(&mut registrar);
    let store = Arc::new(MemoryStore::default());
    let mut world = World::with(registrar, store, RefData::default(), 1);
    let session = world.connect();
    (world, session)
}

/// What one frame brings: the answers, and the reasons reported.
fn receive(
    world: &mut World,
    session: SessionId,
    opcode: u16,
    body: &[u8],
) -> (Vec<(u16, Vec<u8>)>, Vec<Reason>) {
    world.receive(session, opcode, Bytes::copy_from_slice(body));
    let frames = world.take_frames(session).into_iter();
    let events = world.take_events().into_iter();
    let reason = |event| match event {
        Event::Rejected { reason, .. } => reason,
        other => panic!("no frame here brings {other:?}"),
    };
    (
        frames.map(|f| (f.opcode, f.body.to_vec())).collect(),
        events.map(reason).collect(),
    )
}

/// Echoes the mode, but does not act on mode 0.
fn echo(world: &mut World, session: SessionId, request: LogoutRequest) -> Result<(), Reason> {
    if request.mode == 0 {
        return Err(Reason::NotHandled);
    }
    let answer = LogoutResponse {
        result: 1,
        countdown: Some(9),
        mode: Some(request.mode),
        error: None,
    };
    world.send(session, Packet::LogoutResponse(answer));
    Ok(())
}

#[test]
fn a_handler_answers_or_its_reason_is_reported() {
    let (mut world, s) = world_with(|r| r.handle(echo, Phases::TITLE));
    let echoed = (vec![(0xB005, vec![1, 9, 2])], vec![]);
    assert_eq!(receive(&mut world, s, 0x7005, &[2]), echoed);
    let refused = (vec![], vec![Reason::NotHandled]);
    assert_eq!(receive(&mut world, s, 0x7005, &[0]), refused);
    let unread = (vec![], vec![Reason::DecodeError]);
    assert_eq!(receive(&mut world, s, 0x7005, &[2, 2]), unread);
    world.enter(s, Phase::Lobby(AccountId(1)));
    assert_eq!(receive(&mut world, s, 0x7005, &[2]), refused);
}

#[test]
fn a_silent_request_is_acted_on_and_not_answered() {
    let mark = |world: &mut World, session, _: KeepAlive| world.select(session, 7);
    let (mut world, s) = world_with(|r| r.handle_silent(mark, Phases::LOBBY));
    let elsewhere = (vec![], vec![Reason::NotHandled]);
    assert_eq!(receive(&mut world, s, 0x2002, &[]), elsewhere);
    assert!(world.selecting(7).is_empty());
    world.enter(s, Phase::Lobby(AccountId(1)));
    assert_eq!(receive(&mut world, s, 0x2002, &[]), (vec![], vec![]));
    assert_eq!(world.selecting(7), [s]);
}

/// A locked request is answered once whatever becomes of it: with what its
/// handler returns, else with the refusal.
#[test]
fn a_locked_request_gets_exactly_one_answer() {
    let agree = |_: &mut World, _, request: TalkRequest| TalkResponse::Success {
        talk_id: request.talk_flag,
        extra: None,
    };
    let refuse = || TalkResponse::Failure(0x1C0B);
    let (mut world, s) = world_with(|r| r.handle_locked(agree, refuse, Phases::TITLE));
    let agreed = (vec![(0xB046, vec![1, 2])], vec![]);
    assert_eq!(receive(&mut world, s, 0x7046, &[9, 0, 0, 0, 2]), agreed);
    let refused = |reason| (vec![(0xB046, vec![2, 0x0B, 0x1C])], vec![reason]);
    let unread = refused(Reason::DecodeError);
    assert_eq!(receive(&mut world, s, 0x7046, &[9, 0, 0, 0]), unread);
    world.enter(s, Phase::Lobby(AccountId(1)));
    let elsewhere = refused(Reason::NotHandled);
    assert_eq!(receive(&mut world, s, 0x7046, &[9, 0, 0, 0, 2]), elsewhere);
}

#[test]
fn a_frame_without_a_handler_is_reported_as_known_unread_or_unknown() {
    let (mut world, s) = world_with(|_| {});
    let mut reported = |opcode, body| receive(&mut world, s, opcode, body);
    let reason = |reason| (vec![], vec![reason]);
    assert_eq!(reported(0x7005, &[2]), reason(Reason::NotHandled));
    assert_eq!(reported(0x7005, &[]), reason(Reason::DecodeError));
    assert_eq!(reported(0xFFFF, &[]), reason(Reason::UnknownOpcode));
}

/// Sub-kind `KIND` of 0x7034 with one byte behind it, as the drop (7) has.
#[derive(Clone)]
struct OneByte<const KIND: u8>(u8);

impl<const KIND: u8> SubKind for OneByte<KIND> {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = KIND;
}

impl<const KIND: u8> TryFrom<Bytes> for OneByte<KIND> {
    type Error = ();

    fn try_from(body: Bytes) -> Result<Self, ()> {
        body.first().map(|byte| OneByte(*byte)).ok_or(())
    }
}

impl<const KIND: u8> From<OneByte<KIND>> for Bytes {
    fn from(request: OneByte<KIND>) -> Bytes {
        Bytes::copy_from_slice(&[request.0])
    }
}

type Noted = Vec<(u8, u8)>;

fn note<const KIND: u8>(
    world: &mut World,
    _: SessionId,
    request: OneByte<KIND>,
) -> Result<(), Reason> {
    world.state_mut::<Noted>().push((KIND, request.0));
    Ok(())
}

#[test]
fn a_shared_request_reaches_the_handler_of_its_sub_kind() {
    let (mut world, s) = world_with(|r| {
        r.state::<Noted>();
        r.handle_sub(note::<7>, Phases::TITLE);
        r.handle_sub(note::<200>, Phases::TITLE);
    });
    let acted_on = (vec![], vec![]);
    assert_eq!(receive(&mut world, s, 0x7034, &[200, 13]), acted_on);
    assert_eq!(receive(&mut world, s, 0x7034, &[7, 14]), acted_on);
    assert_eq!(world.state::<Noted>(), &[(200, 13), (7, 14)]);
    let mut reported = |body| receive(&mut world, s, 0x7034, body).1;
    // A move (0) is known, but nobody handles it; 201 is not known.
    assert_eq!(reported(&[0, 13, 14, 1, 0]), [Reason::NotHandled]);
    assert_eq!(reported(&[201, 13]), [Reason::DecodeError]);
    assert_eq!(reported(&[7]), [Reason::DecodeError]);
    assert_eq!(reported(&[7, 14, 14]), [Reason::DecodeError]);
    assert_eq!(reported(&[]), [Reason::DecodeError]);
}

#[test]
fn two_handlers_for_one_request_panic_at_the_start() {
    fn whole(_: &mut World, _: SessionId, _: InventoryOperationRequest) -> Result<(), Reason> {
        Ok(())
    }
    let clashes: [&dyn Fn(&mut Registrar); 4] = [
        &|r| {
            r.handle(whole, Phases::GAME);
            r.handle(whole, Phases::TITLE);
        },
        &|r| {
            r.handle_sub(note::<7>, Phases::GAME);
            r.handle_sub(note::<7>, Phases::TITLE);
        },
        &|r| {
            r.handle(whole, Phases::GAME);
            r.handle_sub(note::<7>, Phases::GAME);
        },
        &|r| {
            r.handle_sub(note::<7>, Phases::GAME);
            r.handle(whole, Phases::GAME);
        },
    ];
    for clash in clashes {
        let register = AssertUnwindSafe(|| clash(&mut Registrar::default()));
        assert!(catch_unwind(register).is_err());
    }
}

/// A dead character at a stall: each dimension is asked, and one refusal is
/// enough. The answer is the opcode's, also for a locked request, and not that
/// of its handler.
#[test]
fn a_request_the_state_forbids_does_not_reach_its_handler() {
    let agree = |_: &mut World, _, request: TalkRequest| TalkResponse::Success {
        talk_id: request.talk_flag,
        extra: None,
    };
    let refuse = || TalkResponse::Failure(0);
    let (mut world, s) = world_with(|r| {
        r.dimension("life", |_, _| 2);
        r.dimension("occupation", |_, _| 2);
        r.state::<Noted>();
        r.handle_sub(note::<7>, Phases::GAME);
        r.handle(echo, Phases::GAME);
        r.handle(|_, _, _: MovementRequest| Ok(()), Phases::GAME);
        r.handle_locked(agree, refuse, Phases::GAME);
        r.handle_silent(|_, _, _: KeepAlive| {}, Phases::GAME);
    });
    let account = AccountId(1);
    world.enter(s, Phase::Game { account, uid: 2 });
    // The dead may log out and use their bag, and a stall forbids neither.
    let echoed = (vec![(0xB005, vec![1, 9, 2])], vec![]);
    assert_eq!(receive(&mut world, s, 0x7005, &[2]), echoed);
    let nothing = (vec![], vec![]);
    assert_eq!(receive(&mut world, s, 0x7034, &[7, 13]), nothing);
    assert_eq!(world.state::<Noted>(), &[(7, 13)]);
    // A heartbeat is not checked.
    assert_eq!(receive(&mut world, s, 0x2002, &[]), nothing);
    let forbidden = |answers| (answers, vec![Reason::Forbidden]);
    let talk = receive(&mut world, s, 0x7046, &[9, 0, 0, 0, 2]);
    assert_eq!(talk, forbidden(vec![(0xB046, vec![2, 0x0B, 0x1C])]));
    let turn = receive(&mut world, s, 0x7021, &[0, 1, 0, 0]);
    assert_eq!(turn, forbidden(vec![]));
}

/// The order of the stages is a contract: this list changes only together with
/// it. The timers are registered the other way round.
#[test]
fn a_step_runs_the_timers_stage_by_stage() {
    const CONTRACT: [Stage; 6] = [
        Stage::Movement,
        Stage::Combat,
        Stage::World,
        Stage::Timers,
        Stage::Ai,
        Stage::Deadlines,
    ];
    #[derive(Default)]
    struct Ran(Vec<Stage>);
    fn note<const AT: usize>(world: &mut World) {
        world.state_mut::<Ran>().0.push(CONTRACT[AT]);
    }
    let (mut world, _) = world_with(|r| {
        r.state::<Ran>();
        r.timer(CONTRACT[5], note::<5>);
        r.timer(CONTRACT[4], note::<4>);
        r.timer(CONTRACT[3], note::<3>);
        r.timer(CONTRACT[2], note::<2>);
        r.timer(CONTRACT[1], note::<1>);
        r.timer(CONTRACT[0], note::<0>);
    });
    world.step();
    assert_eq!(world.state::<Ran>().0, CONTRACT);
    world.step();
    assert_eq!(world.state::<Ran>().0, [CONTRACT, CONTRACT].concat());
}

/// What a hook saw of each character that left: its unique id, its `id`, and
/// its session where it goes to another place.
#[derive(Default)]
struct Left(Vec<(u32, u32, Option<SessionId>)>);

fn note_left(world: &mut World, uid: u32) {
    let player = world.player_mut(uid).expect("the character is still there");
    player.character.gold += 1;
    let (id, session) = (player.character.id, world.session_of(uid));
    if let Some(session) = session {
        world.send(session, Packet::LogoutSuccess(LogoutSuccess));
    }
    world.state_mut::<Left>().0.push((uid, id, session));
}

/// The unique id and the `id` of each character a hook saw come into the game.
#[derive(Default)]
struct Entered(Vec<(u32, u32)>);

fn note_entered(world: &mut World, uid: u32) {
    let id = world.player(uid).expect("it came").character.id;
    let session = world.session_of(uid).expect("it is in the game");
    world.send(session, Packet::LogoutSuccess(LogoutSuccess));
    world.state_mut::<Entered>().0.push((uid, id));
}

/// Ada, in the game, whose coming and leaving is noted.
fn ada() -> (World, SessionId, u32) {
    let extra = |r: &mut Registrar| {
        r.state::<Entered>();
        r.on_enter(note_entered);
        r.state::<Left>();
        r.on_leave(note_left);
    };
    let ada = testing::character("Ada", 969.0, 1419.0);
    let (world, entered) = testing::shard(RefData::default(), extra, vec![ada]);
    (world, entered[0].0, entered[0].1)
}

/// A character comes into the game with its login, and under another unique id
/// after a teleport. Its client gets what the hook sends behind its values
/// (0x303D).
#[test]
fn a_login_and_the_end_of_a_teleport_are_a_coming() {
    let (mut world, s, uid) = ada();
    let after = testing::teleport(&mut world, s, 100.0, 100.0);
    assert_eq!(world.state::<Entered>().0, [(uid, 1), (after, 1)]);
    let sent = testing::opcodes(&testing::frames(&mut world, s));
    let values = sent.iter().position(|op| *op == 0x303D).unwrap();
    assert!(sent[values..].contains(&0x300A));
}

/// A teleport: the character has its session, and its client gets what the
/// hook sends before it is told to reset its world (0x34B5). It comes back
/// under another unique id.
#[test]
fn a_teleport_is_a_leaving_with_a_session() {
    let (mut world, s, uid) = ada();
    let after = testing::teleport(&mut world, s, 100.0, 100.0);
    assert_ne!(after, uid);
    assert_eq!(world.state::<Left>().0, [(uid, 1, Some(s))]);
    let sent = testing::frames(&mut world, s);
    let at = |opcode| sent.iter().position(|f| f.0 == opcode).unwrap();
    assert!(at(0x300A) < at(0x34B5));
}

/// The end of a session: the character has none any more, and what the hook
/// changes of it is stored.
#[test]
fn a_session_that_ends_is_a_leaving_without_one() {
    let (mut world, s, uid) = ada();
    world.disconnect(s);
    assert_eq!(world.state::<Left>().0, [(uid, 1, None)]);
    assert!(world.player(uid).is_none());
    let stored = world.take_store().characters(AccountId(1)).unwrap();
    assert_eq!(stored[0].gold, 1);
}

/// A session that ends while its character is under way is told once more: for
/// the unique id it left under, or for the new one that never was in the game.
#[test]
fn a_session_that_ends_on_the_way_is_told_too() {
    let (mut world, s, uid) = ada();
    let there = world.player(uid).unwrap().character.position;
    assert!(start_teleport(&mut world, uid, there));
    world.disconnect(s);
    assert_eq!(world.state::<Left>().0, [(uid, 1, Some(s)), (uid, 1, None)]);

    let (mut world, s, uid) = ada();
    assert!(start_teleport(&mut world, uid, there));
    world.receive(s, 0x34B6, Bytes::new());
    world.disconnect(s);
    assert_eq!(
        world.state::<Left>().0,
        [(uid, 1, Some(s)), (uid + 1, 1, None)]
    );
}

/// Who was interrupted.
#[derive(Default)]
struct Interrupted(Vec<u32>);

/// A character that asks to log out or dies is interrupted, once each time, and
/// is still in the game then.
#[test]
fn a_logout_and_a_death_interrupt_a_character() {
    let extra = |r: &mut Registrar| {
        r.state::<Interrupted>();
        r.on_interrupt(|world, uid| {
            assert!(world.session_of(uid).is_some());
            world.state_mut::<Interrupted>().0.push(uid);
        });
    };
    let ada = testing::character("Ada", 969.0, 1419.0);
    let (mut world, entered) = testing::shard(RefData::default(), extra, vec![ada]);
    let (s, uid) = entered[0];
    world.receive(s, 0x7005, Bytes::from_static(&[1]));
    assert_eq!(world.state::<Interrupted>().0, [uid]);
    assert!(kill(&mut world, uid));
    assert!(!kill(&mut world, uid));
    assert_eq!(world.state::<Interrupted>().0, [uid, uid]);
}

#[derive(Default)]
struct Stirred(Vec<u32>);

/// A character stirs when it sets out, moves an item or asks for an action, even
/// for one that is refused, and with each hit it gives or takes; not when it turns.
#[test]
fn a_character_stirs_with_all_it_does() {
    let extra = |r: &mut Registrar| {
        r.state::<Stirred>();
        r.on_stir(|world, uid| world.state_mut::<Stirred>().0.push(uid));
    };
    let ada = armed(testing::character("Ada", 969.0, 1419.0));
    let (mut world, entered) = testing::shard(arena(MANGNYANG), extra, vec![ada]);
    let (s, uid) = entered[0];
    let monster = world.monsters().next().expect("it is placed").0;
    let stirred = |world: &mut World| std::mem::take(&mut world.state_mut::<Stirred>().0);

    testing::send(&mut world, s, MovementAngleRequest { angle: 9 });
    assert!(stirred(&mut world).is_empty());
    let goal = MovementRequest::ToLocation {
        region: testing::REGION,
        x: 970,
        y: 0,
        z: 1419,
    };
    testing::send(&mut world, s, goal);
    assert_eq!(stirred(&mut world), [uid]);
    let nothing = InventoryMoveRequest {
        source: 14,
        target: 15,
        amount: 0,
    };
    testing::send(&mut world, s, InventoryOperationRequest::Move(nothing));
    assert_eq!(stirred(&mut world), [uid]);
    testing::send(&mut world, s, attack(0));
    assert_eq!(stirred(&mut world), [uid]);
    world.act(|world| strike(world, monster, uid, Default::default()));
    assert_eq!(stirred(&mut world), [uid]);
    testing::send(&mut world, s, attack(monster));
    assert_eq!(stirred(&mut world), [uid]);
    testing::steps(&mut world, 90);
    assert!(!stirred(&mut world).is_empty(), "its blows stir it too");
}

fn is_ada(world: &World, uid: u32) -> bool {
    let player = world.player(uid);
    player.is_some_and(|p| p.character.name == "Ada")
}

/// Each occupation is another module's; the one a character has counts. So it
/// is with the states of its body.
#[test]
fn a_character_has_the_occupation_and_the_body_state_a_module_gives_it() {
    let extra = |r: &mut Registrar| {
        r.dimension("occupation", |_, _| 0);
        r.dimension("occupation", |world, uid| u8::from(is_ada(world, uid)));
        r.dimension("body", |_, _| 0);
        r.dimension("body", |world, uid| 2 * u8::from(is_ada(world, uid)));
    };
    let cast = ["Ada", "Bela"].map(|name| testing::character(name, 969.0, 1419.0));
    let (world, entered) = testing::shard(RefData::default(), extra, cast.to_vec());
    let uids = entered.iter().map(|(_, uid)| *uid);
    let given = uids.map(|uid| (world.occupation(uid), world.body_state(uid)));
    assert_eq!(given.collect::<Vec<_>>(), [(1, 2), (0, 0)]);
}

/// The record others are shown of a character has what each module knows of it.
#[test]
fn the_modules_complete_the_look_of_a_character() {
    fn guild(world: &World, uid: u32, shown: &mut SpawnedEntity) {
        let name = &world.player(uid).unwrap().character.name;
        shown.guild = Some(GuildTag {
            name: format!("{name}'s own"),
            granted_nick: String::new(),
        });
    }
    fn number(_: &World, uid: u32, shown: &mut SpawnedEntity) {
        if let SpawnKind::Player {
            guild_after_name, ..
        } = &mut shown.kind
        {
            *guild_after_name = uid;
        }
    }
    let looks = |r: &mut Registrar| {
        r.look(guild);
        r.look(number);
    };
    let cast = ["Ada", "Bela"].map(|name| testing::character(name, 100.0, 100.0));
    let mut world = testing::empty_shard(RefData::default(), looks, cast.to_vec());
    let (ada, _) = testing::enter(&mut world, "Ada");
    world.take_frames(ada);
    let (_, bela) = testing::enter(&mut world, "Bela");

    let seen = testing::frames(&mut world, ada);
    let record = seen.iter().find(|(opcode, _)| *opcode == 0x3015);
    let tables = world.refdata().spawn_tables();
    let (shown, _) = parse_single_spawn(&record.expect("Bela is shown").1, &tables).unwrap();
    assert_eq!(shown.guild.unwrap().name, "Bela's own");
    let SpawnKind::Player {
        guild_after_name, ..
    } = shown.kind
    else {
        panic!("a character is a player");
    };
    assert_eq!(guild_after_name, bela);
}

/// The record a character's own client is sent has what each module keeps of it.
#[test]
fn the_modules_complete_a_characters_own_record() {
    let parts = |r: &mut Registrar| {
        r.record(
            |record| Some(&mut record.extras.as_mut()?.auto_hp),
            |_, character| 100 + character.id as u16,
        );
        let finished = |_: &World, character: &Character| vec![character.id];
        r.record(|record| record.completed_quests.as_mut(), finished);
    };
    let cast = ["Ada", "Bela"].map(|name| testing::character(name, 100.0, 100.0));
    let mut world = testing::empty_shard(RefData::default(), parts, cast.to_vec());
    testing::enter(&mut world, "Ada");
    let bela = testing::loading(&mut world, "Bela");
    let sent = testing::frames(&mut world, bela);
    let record = testing::own_record(&world, &sent);
    assert_eq!(record.extras.unwrap().auto_hp, 102);
    assert_eq!(record.completed_quests, Some(vec![2]));
}

#[test]
#[should_panic(expected = "two states of")]
fn two_states_of_one_type_panic_at_the_start() {
    world_with(|r| {
        r.state::<u8>();
        r.state::<u8>();
    });
}

#[test]
fn a_phase_is_in_its_own_set_and_in_any() {
    let account = AccountId(1);
    let uid = 2;
    let each = [
        (Phases::TITLE, Phase::Title),
        (Phases::LOADING, Phase::Loading(account)),
        (Phases::LOBBY, Phase::Lobby(account)),
        (Phases::JOINING, Phase::Joining { account, uid }),
        (Phases::TELEPORTING, Phase::Teleporting { account, uid }),
        (Phases::GAME, Phase::Game { account, uid }),
    ];
    for (own, phase) in each {
        let sets = each.map(|(set, _)| set).into_iter();
        let holding: Vec<Phases> = sets.filter(|set| set.contain(phase)).collect();
        assert_eq!(holding, [own]);
        assert!(Phases::ANY.contain(phase));
    }
    assert!(!Phases::ANY.contain(Phase::Closed));
}
