//! Logging out (0x7005) and its cancel (0x7006) [F OpenVSRO, 3fd41c714]:
//! the request starts a countdown of five beats of the character's own
//! one-second timer ([`Player::beat`]); on the fifth its client is sent the
//! empty 0x300A and the session closes. So the countdown takes 4 to 5 s, by
//! where in its second the request falls: the vSRO server answered 52 of 52
//! captured requests `01 05 <mode>` and sent 0x300A 4.04 to 5.15 s after 51
//! of them (`packet_dump/0xb005.log`, `0x300a.log`) [V capture, peer vSRO].
//! A working return scroll refuses the request with the original's code for
//! a character in a teleport.

use packets::agent::ingame::{
    LogoutCancelRequest, LogoutCancelResponse, LogoutRequest, LogoutResponse, LogoutSuccess,
    LOGOUT_ERROR_IN_TELEPORT,
};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::tick::{fires, STEPS_PER_SECOND};
use crate::world::{Phase, Player, Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(request, Phases::GAME);
    r.handle(cancel, Phases::GAME);
}

/// The beats a logout counts down.
const COUNTDOWN: u8 = 5;

/// 0x7005: the countdown starts, and the answer echoes the request's mode. A
/// second request while it counts is not acted on: the original lets only
/// the cancel, chat and item use through then.
fn request(world: &mut World, session: SessionId, request: LogoutRequest) -> Result<(), Reason> {
    let player = in_game(world, session)?;
    if player.logout.is_some() {
        return Err(Reason::NotHandled);
    }
    let answer = if player.scroll_due.is_some() {
        LogoutResponse {
            result: 2,
            countdown: None,
            mode: None,
            error: Some(LOGOUT_ERROR_IN_TELEPORT),
        }
    } else {
        player.logout = Some(COUNTDOWN);
        LogoutResponse {
            result: 1,
            countdown: Some(COUNTDOWN),
            mode: Some(request.mode),
            error: None,
        }
    };
    world.send(session, Packet::LogoutResponse(answer));
    Ok(())
}

/// 0x7006: a running countdown stops, `01`; without one the answer is
/// `02 00 00`.
fn cancel(world: &mut World, session: SessionId, _: LogoutCancelRequest) -> Result<(), Reason> {
    let answer = match in_game(world, session)?.logout.take() {
        Some(_) => LogoutCancelResponse {
            result: 1,
            error: None,
        },
        None => LogoutCancelResponse {
            result: 2,
            error: Some(0),
        },
    };
    world.send(session, Packet::LogoutCancelResponse(answer));
    Ok(())
}

/// One beat less for each character counting down on its beat, dead or
/// alive; at none left, 0x300A and the session closes.
pub(crate) fn tend(world: &mut World) {
    let now = world.steps();
    let beating: Vec<u32> = world
        .players()
        .filter(|(_, p)| p.logout.is_some() && fires(now - p.beat, STEPS_PER_SECOND))
        .map(|(uid, _)| uid)
        .collect();
    for uid in beating {
        let player = world.player_mut(uid).expect("listed above");
        let left = player.logout.expect("listed above") - 1;
        player.logout = (left > 0).then_some(left);
        if left == 0 {
            let session = player.session;
            world.send(session, Packet::LogoutSuccess(LogoutSuccess));
            world.enter(session, Phase::Closed);
        }
    }
}

fn in_game(world: &mut World, session: SessionId) -> Result<&mut Player, Reason> {
    let uid = world.uid(session)?;
    Ok(world
        .player_mut(uid)
        .expect("a character in the game has a player"))
}
