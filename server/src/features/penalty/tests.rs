//! What a penalty keeps an account from, what its client is told, and how long it lasts.

use packets::agent::inventory::InventoryOperationRequest;

use super::*;
use crate::features::testing::{
    character, empty_shard, frames, log_in, on_store, opcodes, send, shard, ticket, wire,
};
use crate::refdata::RefData;
use crate::world::{NotAdmitted, SessionId};

/// Ann's account.
const ANN: AccountId = AccountId(1);

/// Ann and Bela, side by side; their sessions and unique ids.
fn two() -> (World, [(SessionId, u32); 2]) {
    let bela = character("Bela", 979.0, 1419.0);
    let cast = vec![character("Ann", 969.0, 1419.0), bela];
    let (world, cast) = shard(RefData::default(), |_| {}, cast);
    (world, [cast[0], cast[1]])
}

fn punish_ann(world: &mut World, penalty: Penalty, minutes: u32) {
    world.act(|world| punish(world, ANN, penalty, minutes, "Spam".to_owned()));
}

/// What Ann's client is told of it.
fn told(world: &World, penalty: Penalty, kind: u8) -> (u16, Vec<u8>) {
    let ends = server_time(sentence(world, ANN, penalty).expect("a sentence").ends);
    wire(PenaltyNotice { kind, ends })
}

fn hello() -> ChatRequest {
    ChatRequest {
        chat_type: 1,
        chat_index: 0,
        receiver: None,
        message: "Hello".to_owned(),
    }
}

fn stall() -> StallCreateRequest {
    StallCreateRequest {
        title: "Come to my site".to_owned(),
    }
}

#[test]
fn who_may_not_speak_is_told_until_when_and_heard_by_nobody() {
    let (mut world, [(ann, _), (bela, _)]) = two();
    punish_ann(&mut world, Penalty::Speech, 60);
    let silence = told(&world, Penalty::Speech, penalty_kind::SPEECH);
    let letter = LetterSendRequest {
        receiver: "Bela".to_owned(),
        text: "Come to my site".to_owned(),
    };
    for request in [Packet::from(hello()), letter.into()] {
        send(&mut world, ann, request);
        assert_eq!(frames(&mut world, ann), [silence.clone()]);
        assert_eq!(frames(&mut world, bela), []);
    }

    punish_ann(&mut world, Penalty::Speech, 0);
    send(&mut world, ann, hello());
    assert_eq!(opcodes(&frames(&mut world, bela)), [0x3026]);
}

/// Her client waits for the answer to the use of an item, so it gets one there.
#[test]
fn who_may_not_speak_keeps_the_item_that_speaks_to_all_players() {
    let (mut world, [(ann, _), (bela, _)]) = two();
    punish_ann(&mut world, Penalty::Speech, 60);
    let silence = told(&world, Penalty::Speech, penalty_kind::SPEECH);
    let call = ItemUseRequest::WithName {
        slot: 13,
        type_id: 0x29EC,
        name: "Come to my site".to_owned(),
    };
    send(&mut world, ann, call);
    let kept = wire(ItemUseResponse::Error { code: NOT_SAID });
    assert_eq!(frames(&mut world, ann), [silence, kept]);
    assert_eq!(frames(&mut world, bela), []);
}

/// Her stall opens all the same, for she may trade.
#[test]
fn a_stall_of_who_may_not_speak_says_whose_it_is() {
    let (mut world, [(ann, uid), (bela, _)]) = two();
    punish_ann(&mut world, Penalty::Speech, 60);
    let silence = told(&world, Penalty::Speech, penalty_kind::SPEECH);
    send(&mut world, ann, stall());
    assert_eq!(frames(&mut world, ann)[0], silence);
    let shown = packets::agent::stall::EntityStallCreate {
        unique_id: uid,
        title: "Ann's Shop".to_owned(),
        decoration_id: 0,
    };
    assert_eq!(frames(&mut world, bela), [wire(shown)]);
}

/// Her client waits for the answer to a drop, so it gets one there.
#[test]
fn who_may_not_trade_neither_asks_nor_sells_nor_drops() {
    let (mut world, [(ann, _), (bela, unique_id)]) = two();
    punish_ann(&mut world, Penalty::Trade, 60);
    let embargo = told(&world, Penalty::Trade, penalty_kind::TRADE);
    let drop = InventoryOperationRequest::Drop(ItemDropRequest { slot: 13 });
    let no_drop = (0xB034, vec![2, 2, 0]);
    for (request, answer) in [
        (Packet::from(ExchangeInviteRequest { unique_id }), None),
        (stall().into(), None),
        (drop.into(), Some(no_drop)),
    ] {
        send(&mut world, ann, request);
        let seen = frames(&mut world, ann);
        assert_eq!((&seen[0], seen.get(1)), (&embargo, answer.as_ref()));
        assert_eq!(frames(&mut world, bela), []);
    }
    send(&mut world, ann, hello());
    assert_eq!(opcodes(&frames(&mut world, bela)), [0x3026]);
}

#[test]
fn who_may_not_log_in_is_thrown_out_and_kept_out_until_the_time_is_up() {
    let (mut world, [(ann, _), _]) = two();
    punish_ann(&mut world, Penalty::Login, 60);
    assert_eq!(world.phase(ann), Some(Phase::Closed));
    world.disconnect(ann);
    let banned = |world: &mut World| match world.admit(ANN, "Ann") {
        Err(NotAdmitted::Banned(ban)) => Some(ban.reason),
        _ => None,
    };
    assert_eq!(banned(&mut world).as_deref(), Some("Spam"));

    let mut world = on_store(world.take_store(), RefData::default(), |_| {});
    assert_eq!(banned(&mut world).as_deref(), Some("Spam"));
    let sentences = &mut world.state_mut::<Sentences>().0;
    let sentence = sentences.get_mut((ANN.0, Penalty::Login)).unwrap();
    sentence.ends = unix_now();
    assert_eq!(banned(&mut world), None);
}

/// The gateway gave Ann's client a ticket a moment before.
#[test]
fn a_ticket_is_no_way_around_a_ban() {
    let ann = character("Ann", 969.0, 1419.0);
    let mut world = empty_shard(RefData::default(), |_| {}, vec![ann]);
    let ticket = ticket(&mut world, "Ann");
    punish_ann(&mut world, Penalty::Login, 60);
    let session = log_in(&mut world, ticket, "Ann");
    assert_eq!(frames(&mut world, session), [(0xA103, vec![0x02, 0x01])]);
    assert_eq!(world.phase(session), Some(Phase::Closed));
}

/// The end of a ban is a `SYSTEMTIME`, whose week begins with a Sunday.
#[test]
fn a_ban_names_its_end_as_windows_does() {
    let ban = ban_info(&Sentence {
        // 2026-11-12 16:05:09 UTC, a Thursday.
        ends: 1_794_499_509,
        reason: String::new(),
    });
    let date = [
        ban.end_year,
        ban.end_month,
        ban.end_day_of_week,
        ban.end_day,
    ];
    let time = [ban.end_hour, ban.end_minute, ban.end_second];
    assert_eq!((date, time), ([2026, 11, 4, 12], [16, 5, 9]));
}
