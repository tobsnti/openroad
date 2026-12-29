//! Logging out (0x7005) and its cancel (0x7006) [F OpenVSRO, 3fd41c714]:
//! the request starts a countdown of five beats of the character's own
//! one-second timer ([`World::beat_after`]); on the fifth its client is sent
//! the empty 0x300A and the session closes. So the countdown takes 4 to 5 s,
//! by where in its second the request falls: the vSRO server answered 52 of
//! 52 captured requests `01 05 <mode>` and sent 0x300A 4.04 to 5.15 s after
//! 51 of them (`packet_dump/0xb005.log`, `0x300a.log`) [V capture, peer vSRO].
//! Whose transport carries trade goods waits for a minute, in which it can be
//! robbed [F OpenVSRO, e404152d5].
//! A working return scroll refuses the request with the original's code for
//! a character in a teleport, a fight does for a murderer and in the suit of a job, and a
//! module may with its own code ([`Registrar::bars_logout`]).
//!
//! Who loses its client in the game stands there as long, so that nobody pulls the plug to
//! save itself or its goods; who could not have logged out for a fight stands there for 20
//! beats [F OpenVSRO, e404152d5]. Only then is its account free for another login.

use std::collections::BTreeMap;

use packets::agent::ingame::{
    LogoutCancelRequest, LogoutCancelResponse, LogoutRequest, LogoutResponse, LogoutSuccess,
    LOGOUT_ERROR_IN_BATTLE, LOGOUT_ERROR_IN_TELEPORT,
};
use packets::agent::murder::Mark;
use packets::Packet;

use crate::features::combat::api::{break_off, fights};
use crate::features::movement::api::halt;
use crate::features::travel::api::scroll_works;
use crate::outfit::job_of;
use crate::registrar::{Phases, Registrar, COUNTS_DOWN};
use crate::tick::Stage;
use crate::world::{Phase, Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Countdowns>();
    r.handle(request, Phases::GAME);
    r.handle(cancel, Phases::GAME);
    r.timer(Stage::Timers, tend);
    r.on_hang_up(|world, uid| {
        let held = is_held(world, uid);
        count_down(world, uid, if held { COUNTDOWN_HELD } else { COUNTDOWN });
    });
    r.dimension("logout", |world, uid| {
        let counts = world.state::<Countdowns>().0.contains_key(&uid);
        if counts {
            COUNTS_DOWN
        } else {
            IN_WORLD
        }
    });
}

/// The beats a logout counts down.
const COUNTDOWN: u8 = 5;
/// The same for who loses its client in a fight that would not have let it log out.
const COUNTDOWN_HELD: u8 = 20;
/// The same with trade goods in the transport.
const COUNTDOWN_WITH_GOODS: u8 = 60;

/// The value of the dimension `logout` in the world (`server/data/msgfilter.tsv`).
const IN_WORLD: u8 = 1;

/// The step on which each countdown ends, by the character's uid.
#[derive(Default)]
struct Countdowns(BTreeMap<u32, u64>);

/// 0x7005: the countdown starts, and the answer echoes the request's mode.
/// While it counts, only the cancel, chat and item use come through. An open
/// trade is over before the answer (both clients of 2026-08-20 got 0x3088
/// `2b18` first) [V capture, peer vSRO].
fn request(world: &mut World, session: SessionId, request: LogoutRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let held = is_held(world, uid).then_some(LOGOUT_ERROR_IN_BATTLE);
    let teleports = scroll_works(world, uid).then_some(LOGOUT_ERROR_IN_TELEPORT);
    let error = held.or(world.logout_barred(uid)).or(teleports);
    let answer = if error.is_some() {
        LogoutResponse {
            result: 2,
            countdown: None,
            mode: None,
            error,
        }
    } else {
        let countdown = count_down(world, uid, COUNTDOWN);
        LogoutResponse {
            result: 1,
            countdown: Some(countdown),
            mode: Some(request.mode),
            error: None,
        }
    };
    world.send(session, Packet::LogoutResponse(answer));
    Ok(())
}

/// Whether the character `uid` is in a fight it does not get out of by logging out: one it
/// has as a murderer, as who hit somebody that was no foe, or in the suit of a job
/// [F OpenVSRO, e404152d5].
fn is_held(world: &World, uid: u32) -> bool {
    let answers_for_it = world.guilt(uid).mark != Mark::None || job_of(world, uid).is_some();
    answers_for_it && fights(world, uid)
}

/// The character `uid` drops what it is at. It is out of the game in `countdown` beats, or in
/// a minute if it has trade goods with it. How many it is.
fn count_down(world: &mut World, uid: u32, countdown: u8) -> u8 {
    break_off(world, uid);
    halt(world, uid);
    world.interrupt(uid);
    let has_goods = world.cargo(uid).is_some_and(|cargo| cargo.scale > 0);
    let countdown = if has_goods {
        COUNTDOWN_WITH_GOODS
    } else {
        countdown
    };
    let end = world.beat_after(uid, countdown);
    world.state_mut::<Countdowns>().0.insert(uid, end);
    countdown
}

/// 0x7006: a running countdown stops, `01`; without one the answer is
/// `02 00 00`.
fn cancel(world: &mut World, session: SessionId, _: LogoutCancelRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match world.state_mut::<Countdowns>().0.remove(&uid) {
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

/// A countdown that ends, its character dead or alive, brings 0x300A and
/// closes the session. Nothing ends for a character that left the game
/// before, by a teleport.
fn tend(world: &mut World) {
    let now = world.steps();
    let countdowns = &mut world.state_mut::<Countdowns>().0;
    let ended: Vec<u32> = countdowns
        .extract_if(.., |_, end| *end <= now)
        .map(|(uid, _)| uid)
        .collect();
    for uid in ended {
        if let Some(session) = world.session_of(uid) {
            world.send(session, Packet::LogoutSuccess(LogoutSuccess));
            world.enter(session, Phase::Closed);
        }
    }
}
