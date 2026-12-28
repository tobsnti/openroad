//! How a war ends: one guild has the points that win it ([`super::fight`]), one gives up
//! (0x7112), or the time is up and one has more points than the other
//! [F OpenVSRO, e404152d5].

use std::cmp::Ordering;

use packets::agent::guild::GuildUpdate;
use packets::agent::guild_war::{GuildWarEndAck, GuildWarEndRequest};
use packets::Packet;

use super::{is_at_war, tell_peace, wars, War};
use crate::clock::unix_now;
use crate::features::guild::codes::*;
use crate::features::guild::roster::{guild, guild_mut, guild_of, tell, Guilds};
use crate::registrar::{Phases, Registrar};
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(give_up, Phases::GAME);
    r.timer(Stage::Timers, tend);
}

/// A guild that gave up is still at war for this long, 60 s, and as often the members
/// hear how long a war still lasts.
const MINUTE: u64 = 60 * STEPS_PER_SECOND;

/// 0x7112, wherever the master is. Only a refusal is answered.
fn give_up(
    world: &mut World,
    session: SessionId,
    request: GuildWarEndRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if let Err(code) = yields(world, uid, request.war_id) {
        let refused = GuildWarEndAck::of(Err(code));
        world.send(session, Packet::GuildWarEndAck(refused));
    }
    Ok(())
}

/// If both guilds give up, the one that did so first loses.
fn yields(world: &mut World, uid: u32, war_id: u32) -> Result<(), u16> {
    let (number, place) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    let war = wars(world, number).find(|(id, _)| *id == war_id);
    let (_, war) = war.ok_or(NO_SUCH_WAR)?;
    if !guild(world, number).is_master(place) {
        return Err(PERMISSION_DENIED);
    }
    let (enemy, over) = (war.enemy_of(number), world.steps() + MINUTE);
    let war = world.state_mut::<Guilds>().wars.get_mut(war_id);
    let given_up = &mut war.expect("it was found above").given_up;
    *given_up = given_up.or(Some((enemy, over)));
    tell(world, number, GuildUpdate::WarGivenUp { war_id });
    tell(world, enemy, GuildUpdate::WarYielded { war_id });
    Ok(())
}

/// Ends the wars that are over, and tells of the time that is left of the others.
fn tend(world: &mut World) {
    let step = world.steps();
    if !fires(step, STEPS_PER_SECOND) {
        return;
    }
    let now = unix_now();
    let all = world.state::<Guilds>().wars.iter();
    let won = all.filter_map(|(id, war)| Some((id, war.winner(now, step)?)));
    for (id, winner) in won.collect::<Vec<_>>() {
        over(world, id, winner);
    }
    if fires(step, MINUTE) {
        tell_time(world);
    }
}

fn tell_time(world: &mut World) {
    let all = world.state::<Guilds>().wars.iter();
    let left = all.filter_map(|(id, war)| Some((id, war.guilds, war.seconds_left()?)));
    let left: Vec<_> = left.filter(|(_, _, seconds)| *seconds > 0).collect();
    for (war_id, guilds, seconds_left) in left {
        for number in guilds {
            let time = GuildUpdate::WarTime {
                war_id,
                seconds_left,
            };
            tell(world, number, time);
        }
    }
}

impl War {
    /// Who wins if the war is over by `now`, in Unix time, and `step`. With as many
    /// points on both sides it goes on beyond its time.
    fn winner(&self, now: u64, step: u64) -> Option<u32> {
        if let Some((winner, _)) = self.given_up.filter(|(_, over)| *over <= step) {
            return Some(winner);
        }
        self.ends.filter(|ends| *ends <= now)?;
        let ([declarer, defender], [of_declarer, of_defender]) = (self.guilds, self.points);
        match of_declarer.cmp(&of_defender) {
            Ordering::Greater => Some(declarer),
            Ordering::Less => Some(defender),
            Ordering::Equal => None,
        }
    }
}

/// The guild `winner` wins the war `war_id`, which is no more.
pub(super) fn over(world: &mut World, war_id: u32, winner: u32) {
    let war = world.state_mut::<Guilds>().wars.remove(war_id);
    let war = war.expect("the war is not over yet");
    let prize = &mut guild_mut(world, winner).prize;
    *prize = prize.saturating_add(war.prize);
    for number in war.guilds {
        tell(world, number, GuildUpdate::WarOver { war_id, winner });
    }
    for number in war.guilds {
        if !is_at_war(world, number) {
            tell_peace(world, number);
        }
    }
}

/// The guild `number` is about to be no more, and loses all its wars.
pub(crate) fn lose_all(world: &mut World, number: u32) {
    let lost = wars(world, number).map(|(id, war)| (id, war.enemy_of(number)));
    for (id, winner) in lost.collect::<Vec<_>>() {
        over(world, id, winner);
    }
}
