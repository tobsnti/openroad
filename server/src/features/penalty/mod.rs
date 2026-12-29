//! What an account may not do for a while: log in, trade or speak. The operator of the server says
//! so, with `penalty` at the admin socket; the original has no command of a game master for it
//! either [F OpenVSRO, e404152d5].
//!
//! Idea: which requests a penalty bars stands here and nowhere else. The features that handle them
//! know nothing of it: the registrar asks this one first ([`Registrar::bars_request`]). Whoever
//! makes such a request is told until when it is barred (0x3405), and nothing comes of it.

pub(crate) mod api;
mod tables;
#[cfg(test)]
mod tests;

use packets::agent::ingame::TalkRequest;
use packets::agent::inventory::{ItemDropRequest, PetBagDropRequest};
use packets::agent::penalty::penalty_kind;
use packets::agent::prelude::{
    AcademyNoticeEditRequest, ChatRequest, ExchangeInviteRequest, GuildNoticeEditRequest,
    ItemUseRequest, ItemUseResponse, LetterGroupRequest, LetterSendRequest, PenaltyNotice,
    StallCreateRequest, StallNetworkBuyRequest, StallTalkRequest, TalkResponse,
};
use packets::login::BanInfo;
use packets::Packet;

use crate::clock::{civil_time, server_time, unix_now};
use crate::features::inventory::api::answer;
use crate::persist::Kept;
use crate::placed;
use crate::registrar::Registrar;
use crate::store::AccountId;
use crate::world::{Phase, World};

pub(crate) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_sentences.sql")];
    r.persist::<Sentences>("penalty", steps);
    r.bars_login(|world, account| sentence(world, account, Penalty::Login).map(ban_info));

    r.bars_request::<ChatRequest>(silent);
    r.bars_request::<LetterSendRequest>(silent);
    r.bars_request::<LetterGroupRequest>(silent);
    r.bars_request::<GuildNoticeEditRequest>(silent);
    r.bars_request::<AcademyNoticeEditRequest>(silent);
    r.bars_request::<ItemUseRequest>(no_global_chat);
    r.silences(silence);

    r.bars_request::<ExchangeInviteRequest>(no_trade);
    r.bars_request::<StallCreateRequest>(no_trade);
    r.bars_request::<StallTalkRequest>(no_trade);
    // The original has no such request to look at [S].
    r.bars_request::<StallNetworkBuyRequest>(no_trade);
    r.bars_request::<ItemDropRequest>(no_drop);
    r.bars_request::<PetBagDropRequest>(no_drop);
    r.bars_request::<TalkRequest>(no_consignment);
}

/// What an account is kept from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Penalty {
    Login,
    Trade,
    Speech,
}

/// By the account's id and what it is kept from.
struct Sentences(Kept<Sentence, (u32, Penalty)>);

#[derive(Clone)]
struct Sentence {
    /// In seconds since 1970-01-01 UTC.
    ends: u64,
    reason: String,
}

/// Thirty years, which stand for good: the years on the wire end with 2063.
const LONGEST: u32 = 30 * 365 * 24 * 60;

/// Keeps `account` from what `penalty` says for so many `minutes`, from now on, and notes the
/// `reason`; with 0 minutes it is kept from it no longer. Who may not log in is thrown out too,
/// which the original leaves to the operator [F OpenVSRO, e404152d5].
pub fn punish(
    world: &mut World,
    account: AccountId,
    penalty: Penalty,
    minutes: u32,
    reason: String,
) {
    let sentences = &mut world.state_mut::<Sentences>().0;
    let what = (account.0, penalty);
    if minutes == 0 {
        sentences.remove(what);
        return;
    }
    let ends = unix_now() + u64::from(minutes.min(LONGEST)) * 60;
    sentences.insert(what, Sentence { ends, reason });
    if penalty == Penalty::Login {
        if let Some(session) = world.session_on(account) {
            world.enter(session, Phase::Closed);
        }
    }
}

/// The sentence that keeps `account` from what `penalty` says, unless its time is up.
fn sentence(world: &World, account: AccountId, penalty: Penalty) -> Option<&Sentence> {
    let sentence = world.state::<Sentences>().0.get((account.0, penalty))?;
    (sentence.ends > unix_now()).then_some(sentence)
}

/// What the gateway says to a client whose account may not log in.
fn ban_info(Sentence { ends, reason }: &Sentence) -> BanInfo {
    let [year, month, day, hour, minute, second] = civil_time(*ends).map(|part| part as u16);
    // 1970-01-01 was a Thursday, and a week begins with day 0, a Sunday.
    let day_of_week = (ends / 86_400 + 4) % 7;
    BanInfo {
        reason: reason.clone(),
        end_year: year,
        end_month: month,
        end_day_of_week: day_of_week as u16,
        end_day: day,
        end_hour: hour,
        end_minute: minute,
        end_second: second,
        end_milliseconds: 0,
    }
}

/// 0x3405 for the character `uid`, if its account may not speak.
fn silence(world: &World, uid: u32) -> Option<Packet> {
    notice(world, uid, (Penalty::Speech, penalty_kind::SPEECH))
}

/// 0x3405 for the character `uid`, if its account may not trade.
fn embargo(world: &World, uid: u32) -> Option<Packet> {
    notice(world, uid, (Penalty::Trade, penalty_kind::TRADE))
}

fn notice(world: &World, uid: u32, (penalty, kind): (Penalty, u8)) -> Option<Packet> {
    let account = AccountId(world.jid(uid)?);
    let ends = server_time(sentence(world, account, penalty)?.ends);
    Some(Packet::PenaltyNotice(PenaltyNotice { kind, ends }))
}

/// For what other players would read.
fn silent<P>(world: &World, uid: u32, _: &P) -> Option<Vec<Packet>> {
    Some(vec![silence(world, uid)?])
}

/// What the client is told of the item with which it would speak to all players
/// [F OpenVSRO, e404152d5].
const NOT_SAID: u16 = 2;

/// Any other item may still be used.
fn no_global_chat(world: &World, uid: u32, request: &ItemUseRequest) -> Option<Vec<Packet>> {
    let ItemUseRequest::WithName { .. } = request else {
        return None;
    };
    let refusal = ItemUseResponse::Error { code: NOT_SAID };
    Some(vec![silence(world, uid)?, Packet::ItemUseResponse(refusal)])
}

/// For what passes goods on to another player, or could.
fn no_trade<P>(world: &World, uid: u32, _: &P) -> Option<Vec<Packet>> {
    Some(vec![embargo(world, uid)?])
}

/// What the client is told of the drop that it waits for [F OpenVSRO, e404152d5].
const NO_DROP: u16 = 2;

/// Gold may still be thrown away, as in the original [F OpenVSRO, e404152d5].
fn no_drop<P>(world: &World, uid: u32, _: &P) -> Option<Vec<Packet>> {
    Some(vec![embargo(world, uid)?, answer(Err(NO_DROP))])
}

/// The merchant does not deal with the character [F OpenVSRO, e404152d5].
const NO_DEAL: u16 = 0x7016;

/// Only the consignment's merchant is closed to it: selling to a store hurts nobody.
fn no_consignment(world: &World, uid: u32, talk: &TalkRequest) -> Option<Vec<Packet>> {
    if talk.talk_flag != placed::CONSIGNMENT {
        return None;
    }
    let refusal = TalkResponse::Failure(NO_DEAL);
    Some(vec![embargo(world, uid)?, refusal.into()])
}
