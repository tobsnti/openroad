//! A party in a part of the Forgotten World: whom its leader can call, and who comes.

use packets::agent::cape::CapeRequest;
use packets::agent::party_call::{
    Callable, CallableMember, PartyCallAnswer, PartyCallAnswerAck, PartyCallFailure,
    PartyCallListRequest, PartyCallListResponse, PartyCallQuestion, PartyCallRequest,
};

use super::super::copies::{close, open};
use super::super::entry::{Visit, Visits};
use super::copies::go_in;
use crate::clock::unix_now;
use crate::features::testing::client::select;
use crate::features::testing::{
    arrive, character, found_party, frames, npc, npc_row, of, opcodes, send, shard, steps,
    teleport, wire, REGION,
};
use crate::gameworld::{Entry, GameWorld, Lock};
use crate::layer::Layer;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::Character;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

type Who = (SessionId, u32);

/// The NPC, as the user's data has it.
const CALLS: u32 = 36033;

/// The accounts of the others.
const BELA: u32 = 2;
const CLEO: u32 = 3;
const DORA: u32 = 4;

/// What everybody is busy with.
#[derive(Default)]
struct Occupation(u8);

/// World 63 takes three characters from level 10 on, and the NPC stands where one comes in. In
/// the region beside that of the characters all may fight.
fn refdata() -> RefData {
    let mut refdata = RefData::default();
    let model = npc_row(CALLS, "NPC_FWORLD_RECALL_PARTY");
    refdata.add_characters(&model).unwrap();
    let there = format!("{CALLS}\t25000\t969.0\t0.0\t1419.0\r\n");
    refdata.add_npcs(&there).unwrap();
    let nests = std::mem::take(&mut refdata.nests);
    let entry = Entry {
        least_level: 10,
        ..Entry::default()
    };
    let lock = Lock {
        group: 1,
        seconds: 5 * 60 * 60,
    };
    let world = GameWorld {
        copies: 1,
        players: 3,
        start: Some(nests[0].position),
        entry,
        lock: Some(lock),
        nests,
        ..GameWorld::default()
    };
    refdata.worlds.insert(63, world);
    let all_may_fight = format!("{}\t0\t0\tx\tx\t1\t1\t-1\n", REGION + 1);
    refdata.add_regions(&all_may_fight).unwrap();
    refdata
}

/// Ada leads Cleo and Bela, and is in the copy alone. Dora is in no party.
fn party() -> (World, Layer, [Who; 4]) {
    const HOUR: u32 = 60 * 60 * 1000;
    let extra = |r: &mut Registrar| {
        r.state::<Occupation>();
        r.dimension("occupation", |world, _| world.state::<Occupation>().0);
    };
    let cast = ["Ada", "Bela", "Cleo", "Dora"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, who) = shard(refdata(), extra, cast.to_vec());
    let [ada, bela, cleo, dora]: [Who; 4] = who.try_into().expect("four came in");
    found_party(&mut world, &[ada, cleo, bela], 7);
    let copy = open(&mut world, 63, HOUR, HOUR).expect("none is open yet");
    let ada = enters(&mut world, ada, copy);
    (world, copy, [ada, bela, cleo, dora])
}

fn enters(world: &mut World, (session, uid): Who, copy: Layer) -> Who {
    go_in(world, uid, copy);
    (session, arrive(world, session))
}

fn her(world: &mut World, uid: u32) -> &mut Character {
    &mut world.player_mut(uid).unwrap().character
}

/// The character `uid` was in `copy`, or in one that is gone, and waits for `seconds`.
fn waits(world: &mut World, uid: u32, seconds: u64, copy: Option<Layer>) {
    let id = her(world, uid).id;
    let ends = unix_now() + seconds;
    let visits = &mut world.state_mut::<Visits>().0;
    visits.insert((id, 1), Visit { ends, copy });
}

/// What the client of `session` is told when it asks the NPC who can come.
fn lists(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let npc_unique_id = npc(world, CALLS);
    select(world, session, npc_unique_id);
    frames(world, session);
    send(world, session, PartyCallListRequest { npc_unique_id });
    frames(world, session)
}

/// What the client of `session` is told when it calls the account `member_id`.
fn calls(world: &mut World, session: SessionId, member_id: u32) -> Vec<(u16, Vec<u8>)> {
    frames(world, session);
    send(world, session, PartyCallRequest { member_id });
    frames(world, session)
}

fn refused(code: u16) -> Vec<(u16, Vec<u8>)> {
    let failure = PartyCallFailure {
        result: 2,
        error_code: Some(code),
    };
    vec![wire(failure)]
}

/// What the client of `session` is told when it answers a call of Ada's.
fn answers(world: &mut World, session: SessionId, call_id: u32, yes: bool) -> Vec<(u16, Vec<u8>)> {
    frames(world, session);
    let answer = PartyCallAnswer {
        call_id,
        member_id: BELA,
        accept: yes.into(),
    };
    send(world, session, answer);
    frames(world, session)
}

/// Their accounts go up. How long Bela waits is shown beside that she can come.
#[test]
fn the_leader_is_shown_who_can_come() {
    let (mut world, copy, [ada, bela, cleo, dora]) = party();
    let cleo = enters(&mut world, cleo, copy);
    // Half a minute more, for the time that the test takes.
    waits(&mut world, bela.1, 90 * 60 + 30, None);
    waits(&mut world, cleo.1, 299 * 60 + 30, Some(copy));
    let member = |member_id, state, minutes| CallableMember {
        member_id,
        state,
        level: 10,
        minutes,
    };
    for (dead, can_come) in [(false, Callable::Yes), (true, Callable::No)] {
        world.player_mut(bela.1).unwrap().dead = dead;
        let members = vec![
            member(BELA, can_come, 90),
            member(CLEO, Callable::IsHere, 299),
        ];
        let list = PartyCallListResponse::Members { members };
        assert_eq!(lists(&mut world, ada.0), [wire(list)]);
    }
    let dora = enters(&mut world, dora, copy);
    for (who, code) in [(cleo, 0x1C34), (dora, 0x1C33)] {
        let refused = PartyCallListResponse::Refused { code };
        assert_eq!(lists(&mut world, who.0), [wire(refused)]);
    }
}

/// Nobody else says yes for her, and Ada is told nothing.
#[test]
fn a_member_that_says_yes_comes_five_seconds_later() {
    let (mut world, copy, [ada, bela, cleo, _]) = party();
    frames(&mut world, bela.0);
    assert_eq!(calls(&mut world, ada.0, BELA), []);
    let question = PartyCallQuestion {
        call_id: 1,
        caller_id: 1,
        seconds: 5,
        caller_name: "Ada".into(),
    };
    assert_eq!(frames(&mut world, bela.0), [wire(question)]);
    assert_eq!(answers(&mut world, cleo.0, 1, true), []);
    let on_its_way = (0x30BF, of(bela.1, &[11, 1]));
    let told = answers(&mut world, bela.0, 1, true);
    assert_eq!(told, [on_its_way, wire(PartyCallAnswerAck::Goes)]);
    steps(&mut world, 5 * STEPS_PER_SECOND - 1);
    assert!(!opcodes(&frames(&mut world, bela.0)).contains(&0x34B5));
    steps(&mut world, 1);
    assert!(opcodes(&frames(&mut world, bela.0)).contains(&0x34B5));
    let bela = arrive(&mut world, bela.0);
    assert_eq!(her(&mut world, bela).position.layer, copy);
}

/// Nobody is told of a no, nor that the 20 seconds are over. After either Ada calls again.
#[test]
fn a_leader_has_one_call_open() {
    let (mut world, _, [ada, bela, cleo, _]) = party();
    assert_eq!(calls(&mut world, ada.0, BELA), []);
    assert_eq!(calls(&mut world, ada.0, CLEO), refused(0x1C3A));
    assert_eq!(answers(&mut world, bela.0, 1, false), []);
    assert_eq!(calls(&mut world, ada.0, CLEO), []);
    steps(&mut world, 20 * STEPS_PER_SECOND - 1);
    assert_eq!(calls(&mut world, ada.0, BELA), refused(0x1C3A));
    steps(&mut world, 1);
    assert_eq!(answers(&mut world, cleo.0, 2, true), []);
    assert_eq!(calls(&mut world, ada.0, BELA), []);
}

/// All of it is in Bela's way at first, and then less and less. What the original looks at after
/// her cape is in Cleo's, who wears none.
#[test]
fn what_is_in_the_way_is_told_in_the_originals_order() {
    let (mut world, copy, [ada, bela, cleo, dora]) = party();
    send(&mut world, bela.0, CapeRequest { cape: 1 });
    steps(&mut world, 10 * STEPS_PER_SECOND);
    let inside = [cleo, dora].map(|who| enters(&mut world, who, copy));
    assert_eq!(calls(&mut world, inside[1].0, BELA), refused(0x1C33));
    assert_eq!(calls(&mut world, inside[0].0, BELA), refused(0x1C34));
    assert_eq!(calls(&mut world, ada.0, DORA), refused(3));
    assert_eq!(calls(&mut world, ada.0, CLEO), refused(0x1C35));

    let elsewhere = Layer::copy(64, 1);
    waits(&mut world, bela.1, 60, None);
    world.player_mut(bela.1).unwrap().dead = true;
    let character = her(&mut world, bela.1);
    character.level = 9;
    character.position.region = REGION + 1;
    character.position.layer = elsewhere;
    let told = |world: &mut World| calls(world, ada.0, BELA);
    assert_eq!(told(&mut world), refused(0x1C32));
    waits(&mut world, bela.1, 0, None);
    assert_eq!(told(&mut world), refused(0x1C37));
    her(&mut world, bela.1).position.region = REGION;
    assert_eq!(told(&mut world), refused(0x1C25));
    let [cleo, _] = inside.map(|(session, _)| teleport(&mut world, session, 969.0, 1419.0));
    assert_eq!(told(&mut world), refused(0x1C2C));
    her(&mut world, bela.1).level = 10;
    assert_eq!(told(&mut world), refused(0x1C38));

    her(&mut world, cleo).position.layer = elsewhere;
    world.player_mut(cleo).unwrap().dead = true;
    world.state_mut::<Occupation>().0 = 6;
    let told = |world: &mut World| calls(world, ada.0, CLEO);
    assert_eq!(told(&mut world), refused(0x1C37));
    her(&mut world, cleo).position.layer = Layer::SHARED;
    assert_eq!(told(&mut world), refused(0x1C36));
    world.player_mut(cleo).unwrap().dead = false;
    assert_eq!(told(&mut world), refused(0x1C0B));
    world.state_mut::<Occupation>().0 = 0;
    assert_eq!(told(&mut world), []);
}

/// Bela has the menu of an NPC open when she says yes, and then the copy is closed.
#[test]
fn a_yes_can_come_too_late() {
    let (mut world, copy, [ada, bela, ..]) = party();
    let refused = |code| [wire(PartyCallAnswerAck::Refused { code })];
    calls(&mut world, ada.0, BELA);
    world.state_mut::<Occupation>().0 = 6;
    assert_eq!(answers(&mut world, bela.0, 1, true), refused(0x1C0B));
    world.state_mut::<Occupation>().0 = 0;
    calls(&mut world, ada.0, BELA);
    close(&mut world, copy);
    assert_eq!(answers(&mut world, bela.0, 2, true), refused(3));
}

/// Whoever sees Bela is told that nothing works on her any more.
#[test]
fn who_is_called_stays_if_the_copy_closes_in_the_five_seconds() {
    let (mut world, copy, [ada, bela, ..]) = party();
    calls(&mut world, ada.0, BELA);
    answers(&mut world, bela.0, 1, true);
    close(&mut world, copy);
    steps(&mut world, 5 * STEPS_PER_SECOND);
    let told = frames(&mut world, bela.0);
    assert!(told.contains(&(0x30BF, of(bela.1, &[11, 0]))));
    assert!(!opcodes(&told).contains(&0x34B5));
}
