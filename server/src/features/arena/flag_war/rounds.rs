//! When there is a flag war, who registers for it, and what everybody is told of it.

use packets::agent::barena::ArenaKind;
use packets::agent::flagwar::{FlagWarNotice, FlagWarOffer, FlagWarRequest, FlagWarUpdate};
use packets::Packet;

use super::{game, notify};
use crate::clock::unix_now;
use crate::features::arena::battle::{draw, highest, may_come};
use crate::registrar::Registrar;
use crate::tick::{self, Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Rounds>();
    r.timer(Stage::Timers, tick);
}

/// How many seconds there are from one round to the next, and from midnight to the first one of
/// a day [V Shard, _Schedule].
const EVERY: u64 = 7_200;
const FIRST: u64 = 6_600;

/// So many seconds after a round opens nobody may register for it any more, everybody is
/// called for the last time, and the teams come in.
const SHUTS: u64 = 600;
const LAST_CALL: u64 = 840;
const STARTS: u64 = 900;
/// Then they fight, for twenty minutes, and who won has one more to leave. By the plan of the
/// original the round is over after fifteen, long before its own clock has run down, so that
/// nobody ever wins there [V Shard, _Schedule].
const FIGHTS: u64 = 910;
const OVER: u64 = 2_110;
const ENDS: u64 = 2_170;
/// So often who fights is told how long already.
const CLOCK: u64 = 10;

/// The highest level that a character ever had has to be this.
const LEVEL: u8 = 20;

#[derive(Default)]
pub(super) struct Rounds {
    on: Option<Round>,
    /// The moment at which the next one opens, in seconds since 1970.
    pub(super) next: Option<u64>,
}

struct Round {
    /// The step at which the teams come in.
    starts: u64,
    /// Who registered, by the ids in the store.
    entries: Vec<u32>,
}

/// The first moment after `now` at which a round opens.
fn following(now: u64) -> u64 {
    (now + EVERY - FIRST) / EVERY * EVERY + FIRST
}

/// Players may register for a round from now on. Whether they may: there is one at a time, and
/// none without its world in the user's data.
pub fn open(world: &mut World) -> bool {
    let starts = world.steps() + STARTS * STEPS_PER_SECOND;
    let has_world = game::has_world(world);
    let on = &mut world.state_mut::<Rounds>().on;
    if on.is_some() || !has_world {
        return false;
    }
    let entries = vec![];
    *on = Some(Round { starts, entries });
    tell_everybody(world, FlagWarUpdate::Opens);
    true
}

/// The teams come in a minute from now, whatever the plan says. Whether there is a round that
/// would have taken longer.
pub fn hurry(world: &mut World) -> bool {
    let next = world.steps() + 1;
    let soon = next + (STARTS - LAST_CALL) * STEPS_PER_SECOND;
    let round = world.state_mut::<Rounds>().on.as_mut();
    let Some(round) = round.filter(|round| round.starts > soon) else {
        return false;
    };
    let was_open = round.starts > next + (STARTS - SHUTS) * STEPS_PER_SECOND;
    round.starts = soon;
    if was_open {
        tell_everybody(world, FlagWarUpdate::Shuts);
    }
    true
}

/// What the character `uid` can ask for at the NPC `npc`.
pub(super) fn offer(world: &World, uid: u32, npc: u32) -> Option<FlagWarOffer> {
    /// `NPC_CH_EVENT_KISAENG1`, of which each town has one.
    const HOST: u32 = 3_861;
    let is_host = world.npc(npc)?.ref_id == HOST;
    let id = world.player(uid)?.character.id;
    let round = world.state::<Rounds>().on.as_ref();
    let is_registered = round.is_some_and(|round| round.entries.contains(&id));
    let offer = match is_registered {
        true => FlagWarOffer::Withdraw,
        false => FlagWarOffer::Register,
    };
    (is_host && game::has_world(world)).then_some(offer)
}

/// 0x74B2: the character registers, or takes that back.
pub(super) fn request(
    world: &mut World,
    session: SessionId,
    _: FlagWarRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let c = &world
        .player(uid)
        .expect("who asks is in the game")
        .character;
    let (id, level) = (c.id, c.max_level);
    let is_free = may_come(world, uid, ArenaKind::Random).is_ok();
    let shuts = world.steps() + (STARTS - SHUTS) * STEPS_PER_SECOND;
    let mut round = world.state_mut::<Rounds>().on.as_mut();
    let entries = round.as_mut().map(|round| &mut round.entries);
    let entry = entries.and_then(|its| Some((its.iter().position(|entry| *entry == id)?, its)));
    let notice = if let Some((at, entries)) = entry {
        entries.remove(at);
        FlagWarNotice::Done
    } else if level < LEVEL {
        FlagWarNotice::LevelTooLow
    } else if !is_free {
        FlagWarNotice::CannotRegister
    } else if let Some(round) = round.filter(|round| shuts < round.starts) {
        round.entries.push(id);
        FlagWarNotice::Done
    } else {
        FlagWarNotice::Shut
    };
    notify(world, uid, notice);
    Ok(())
}

fn tick(world: &mut World) {
    let steps = world.steps();
    if tick::fires(steps, STEPS_PER_SECOND) {
        let now = unix_now();
        let next = &mut world.state_mut::<Rounds>().next;
        let is_due = next.is_some_and(|next| next <= now);
        if is_due || next.is_none() {
            *next = Some(following(now));
        }
        if is_due {
            open(world);
        }
    }
    let round = world.state::<Rounds>().on.as_ref();
    let age = round.map(|round| steps + STARTS * STEPS_PER_SECOND - round.starts);
    if let Some(age) = age.filter(|age| tick::fires(*age, STEPS_PER_SECOND)) {
        second(world, age / STEPS_PER_SECOND);
    }
}

/// The round is so many seconds old.
fn second(world: &mut World, age: u64) {
    match age {
        SHUTS => {
            tell_everybody(world, FlagWarUpdate::Shuts);
            tell_everybody(world, FlagWarUpdate::InFiveMinutes);
        }
        LAST_CALL => tell_everybody(world, FlagWarUpdate::InOneMinute),
        STARTS => start(world),
        FIGHTS => {
            let of = game::WORLD;
            tell_everybody(world, FlagWarUpdate::Fights { world: of });
            game::fight(world);
        }
        OVER => {
            tell_everybody(world, FlagWarUpdate::Over);
            game::finish(world);
        }
        ENDS => {
            world.state_mut::<Rounds>().on = None;
            tell_everybody(world, FlagWarUpdate::Ends);
            game::end(world);
        }
        _ if age > FIGHTS && age < OVER && age % CLOCK == 0 => {
            let elapsed_ms = 1_000 * (age - FIGHTS) as u32;
            game::tell(world, FlagWarNotice::Clock { elapsed_ms });
        }
        _ => {}
    }
}

/// The teams come in. Who may not come any more is told so, and who is not in the game is left
/// out. Without a match the round is over.
fn start(world: &mut World) {
    let round = world.state_mut::<Rounds>().on.as_mut();
    let entries = std::mem::take(&mut round.expect("it starts").entries);
    let mut players = vec![];
    for id in entries {
        let Some((uid, player)) = world.player_of(id) else {
            continue;
        };
        let level = player.character.max_level;
        if may_come(world, uid, ArenaKind::Random).is_ok() {
            players.push((id, level));
        } else {
            notify(world, uid, FlagWarNotice::CannotCome);
        }
    }
    let (matches, left) = draw(players, highest, world.chance());
    for id in left {
        let (uid, _) = world.player_of(id).expect("it was just there");
        notify(world, uid, FlagWarNotice::TooFew);
    }
    let in_steps = |seconds: u64| world.steps() + (seconds - STARTS) * STEPS_PER_SECOND;
    let fights = in_steps(FIGHTS)..in_steps(OVER);
    if matches.is_empty() {
        world.state_mut::<Rounds>().on = None;
        return;
    }
    for teams in matches {
        game::begin(world, teams, fights.clone());
    }
    tell_everybody(world, FlagWarUpdate::Gathers);
}

fn tell_everybody(world: &mut World, update: FlagWarUpdate) {
    let everyone: Vec<SessionId> = world.players().map(|(_, p)| p.session).collect();
    world.broadcast(&everyone, Packet::FlagWarUpdate(update));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timetable::{time_of_day, DAY};

    #[test]
    fn a_round_opens_ten_minutes_before_every_even_hour() {
        let at = |day: u64, time| day * DAY + time_of_day(time);
        assert_eq!(following(at(9, "00:00")), at(9, "01:50"));
        assert_eq!(following(at(9, "01:50") - 1), at(9, "01:50"));
        assert_eq!(following(at(9, "01:50")), at(9, "03:50"));
        assert_eq!(following(at(9, "23:50")), at(10, "01:50"));
    }
}
