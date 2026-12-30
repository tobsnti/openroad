//! A call: who is asked, and who comes.

use packets::agent::recall::RecallAnswer;

use super::super::recall::{call, may_call};
use crate::features::murder::testing::guilty;
use crate::features::testing::{
    arrive, character, frames, of, opcodes, send, shard, steps, teleport, REGION,
};
use crate::features::travel::api::{start_scroll, Destination};
use crate::layer::Layer;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// What everybody is busy with.
#[derive(Default)]
struct Occupation(u8);

/// Ada, and Bela and Cleo 1700 units from her.
fn three() -> (World, [(SessionId, u32); 3]) {
    let extra = |r: &mut Registrar| {
        r.state::<Occupation>();
        r.dimension("occupation", |world, _| world.state::<Occupation>().0);
    };
    let cast = [("Ada", 1800.0), ("Bela", 100.0), ("Cleo", 100.0)];
    let cast = cast.map(|(name, x)| character(name, x, 1419.0)).to_vec();
    let mut refdata = RefData::default();
    refdata
        .add_regions(&format!("{}\t0\t0\tx\tx\t1\t1\t-1\n", REGION + 1))
        .unwrap();
    let (world, who) = shard(refdata, extra, cast);
    (world, who.try_into().expect("three came in"))
}

/// Ada has called the other two.
fn called() -> (World, [(SessionId, u32); 3]) {
    let (mut world, who) = three();
    let [(a, ada), (b, bela), (c, cleo)] = who;
    call(&mut world, ada, &[bela, cleo], 30);
    let question = (0x7030, vec![1, 0, 0, 0, 1, 0, 0, 0, 30, 0, 0, 0]);
    for asked in [b, c] {
        assert_eq!(frames(&mut world, asked), [question.clone()]);
    }
    assert_eq!(frames(&mut world, a), []);
    (world, who)
}

/// The client of `session` answers the call; what it is told.
fn answer(world: &mut World, session: SessionId, accept: u8) -> Vec<(u16, Vec<u8>)> {
    frames(world, session);
    let (call_id, caller_id) = (1, 1);
    let answer = RecallAnswer {
        call_id,
        caller_id,
        accept,
    };
    send(world, session, answer);
    frames(world, session)
}

/// How many times the client of `session` is told within `n` steps to load another place.
fn leaves(world: &mut World, session: SessionId, n: u64) -> usize {
    steps(world, n);
    let sent = opcodes(&frames(world, session));
    sent.iter().filter(|opcode| **opcode == 0x34B5).count()
}

/// The answer has come.
fn heard() -> (u16, Vec<u8>) {
    (0xB031, vec![1])
}

/// Ada is elsewhere by then. The way back that a teleporter knows leads to where Bela was.
#[test]
fn who_says_yes_comes_to_where_the_call_was_made() {
    let (mut world, [(a, ada), (b, bela), _]) = called();
    let [there, before] = [ada, bela].map(|uid| world.player(uid).unwrap().character.position);
    teleport(&mut world, a, 900.0, 900.0);
    let on_its_way = (0x30BF, of(bela, &[11, 1]));
    let told = answer(&mut world, b, 1);
    assert_eq!(told, [heard(), on_its_way]);
    assert_eq!(leaves(&mut world, b, 2), 0);
    assert_eq!(leaves(&mut world, b, 1), 1);
    let bela = arrive(&mut world, b);
    let character = &world.player(bela).unwrap().character;
    assert_eq!(character.position, there);
    assert_eq!(character.returned_from, Some(before));
}

/// Bela teleports before she answers, and is still the one who was called.
#[test]
fn everybody_answers_once_and_for_itself() {
    let (mut world, [_, (b, _), (c, _)]) = called();
    teleport(&mut world, b, 200.0, 200.0);
    assert_eq!(answer(&mut world, b, 0), [heard()]);
    assert_eq!(answer(&mut world, b, 1), [heard()]);
    assert_eq!(leaves(&mut world, b, 30), 0);
    answer(&mut world, c, 1);
    assert_eq!(leaves(&mut world, c, 30), 1);
}

/// 6 is who has the menu of an NPC open. The question of a trade, 1, holds nobody.
#[test]
fn who_is_busy_does_not_come_and_may_still() {
    let (mut world, [_, (b, _), _]) = called();
    world.state_mut::<Occupation>().0 = 6;
    assert_eq!(answer(&mut world, b, 1), [(0xB031, vec![2, 0xC1, 0x18])]);
    assert_eq!(leaves(&mut world, b, 30), 0);
    world.state_mut::<Occupation>().0 = 1;
    answer(&mut world, b, 1);
    assert_eq!(leaves(&mut world, b, 30), 1);
}

#[test]
fn a_murderer_does_not_come() {
    let (mut world, [_, (b, bela), (c, _)]) = called();
    guilty(&mut world, bela, 10);
    assert_eq!(answer(&mut world, b, 1), [(0xB031, vec![2, 0xC1, 0x18])]);
    assert_eq!(answer(&mut world, c, 1)[0], heard());
    assert_eq!(
        [b, c].map(|session| leaves(&mut world, session, 30)),
        [0, 1]
    );
}

#[test]
fn an_answer_after_180_s_leads_nowhere() {
    let (mut world, [_, (b, _), (c, _)]) = called();
    steps(&mut world, 180 * STEPS_PER_SECOND - 1);
    answer(&mut world, b, 1);
    assert_eq!(leaves(&mut world, b, 3), 1);
    answer(&mut world, c, 1);
    assert_eq!(leaves(&mut world, c, 30), 0);
}

#[test]
fn who_is_on_its_way_elsewhere_is_not_asked() {
    let (mut world, [(_, ada), (b, bela), (c, cleo)]) = three();
    start_scroll(&mut world, bela, 60_000, Destination::ReturnPoint);
    for beside_her in [b, c] {
        assert_eq!(opcodes(&frames(&mut world, beside_her)), [0x30BF]);
    }
    call(&mut world, ada, &[bela, cleo], 30);
    assert_eq!(frames(&mut world, b), []);
    assert_eq!(opcodes(&frames(&mut world, c)), [0x7030]);
}

/// In turn: a copy of a world, a region where all may fight, and the thieves' den.
#[test]
fn some_places_nobody_is_called_to() {
    let (mut world, [(_, ada), ..]) = three();
    let mut may_call = |region: u16, layer| {
        let position = &mut world.player_mut(ada).unwrap().character.position;
        (position.region, position.layer) = (region, layer);
        may_call(&world, ada)
    };
    assert_eq!(may_call(REGION, Layer::SHARED), Ok(()));
    assert_eq!(may_call(REGION, Layer::copy(63, 1)), Err(0x18C1));
    assert_eq!(may_call(REGION + 1, Layer::SHARED), Err(0x18C2));
    assert_eq!(may_call(24758, Layer::SHARED), Err(0x18C7));
}
