//! Declaring a war (0x7110). The master of the other guild, who stands by, is asked
//! through the 0x3080 popup, which shows it the terms. The checks, their order and their
//! codes are the original's [F OpenVSRO, e404152d5].

use packets::agent::guild::GuildUpdate;
use packets::agent::guild_war::{
    GuildWarStartAck, GuildWarStartRequest, GuildWarTerms, GUILD_WAR_GOALS, GUILD_WAR_MAX_STAKE,
};
use packets::agent::ingame::{InvitePetition, PETITION_GUILD_WAR};
use packets::Packet;

use super::{are_enemies, is_at_war, shown, tell_peace, wars, War, STAKE};
use crate::clock::unix_now;
use crate::features::guild::codes::*;
use crate::features::guild::master::mastered_by;
use crate::features::guild::roster::{guild, guild_of, named, player, tell, uid_of, Guilds};
use crate::features::inventory::api::tell_gold;
use crate::question::{self, End, Question};
use crate::registrar::{Phases, Registrar};
use crate::walk::distance;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(declare, Phases::GAME);
}

/// How far apart the two masters may stand, and how many wars a guild has at most.
const REACH: f32 = 300.0;
const MOST: usize = 50;

/// 0x7110. Only a refusal is answered.
fn declare(
    world: &mut World,
    session: SessionId,
    request: GuildWarStartRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if let Err(code) = ask(world, uid, request) {
        world.send(session, not_declared(code));
    }
    Ok(())
}

fn ask(world: &mut World, uid: u32, request: GuildWarStartRequest) -> Result<(), u16> {
    let GuildWarStartRequest { guild: name, terms } = request;
    let target = named(world, &name).ok_or(CANT_FIND_TARGET_GUILD)?;
    let master = master_near(world, uid, target).ok_or(MASTER_NOT_NEAR)?;
    let (number, place) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    if usize::from(terms.goal) >= GUILD_WAR_GOALS.len() || !terms.is_offered() {
        return Err(NO_SUCH_TERMS);
    }
    if target == number {
        return Err(WAR_ON_ONESELF);
    }
    if !guild(world, number).is_master(place) {
        return Err(PERMISSION_DENIED);
    }
    if player(world, uid).character.gold < u64::from(terms.stake) {
        return Err(CANT_LAY_DOWN_STAKE);
    }
    if terms.stake > GUILD_WAR_MAX_STAKE {
        return Err(STAKE_TOO_HIGH);
    }
    may_fight(world, number, target)?;
    let declared = GuildWarStartRequest {
        guild: guild(world, number).name.clone(),
        terms,
    };
    let petition = InvitePetition {
        war: Some(declared),
        ..InvitePetition::new(PETITION_GUILD_WAR, uid)
    };
    question::ask(world, master, petition, answered).map_err(|_| INVALID_TARGET)
}

/// The master of the guild `number`, if it is in the game and stands by the character
/// `uid`.
fn master_near(world: &World, uid: u32, number: u32) -> Option<u32> {
    let master = uid_of(world, guild(world, number).master().member_id)?;
    let at = |uid| player(world, uid).character.position;
    (distance(at(uid), at(master)) <= REACH).then_some(master)
}

fn may_fight(world: &World, number: u32, target: u32) -> Result<(), u16> {
    let is_full = |number| wars(world, number).count() >= MOST;
    let union = |number| guild(world, number).union;
    if is_full(number) {
        Err(TOO_MANY_WARS)
    } else if is_full(target) {
        Err(TARGET_HAS_TOO_MANY_WARS)
    } else if are_enemies(world, number, target) {
        Err(AT_WAR_ALREADY)
    } else if union(number).is_some() && union(number) == union(target) {
        Err(WAR_IN_THE_UNION)
    } else {
        Ok(())
    }
}

/// The end of the question. Only the answer byte 1 is a yes.
fn answered(world: &mut World, question: Question, end: End) {
    let begun = match end {
        End::Answer(1) => begin(world, &question),
        End::Answer(_) | End::Refusal(_) => Err(WAR_REFUSED),
        End::Expired => Err(TIMEOUT),
    };
    if let (Err(code), Some(session)) = (begun, world.session_of(question.asker())) {
        world.send(session, not_declared(code));
    }
}

/// What was checked before the question may be otherwise by the yes.
fn begin(world: &mut World, question: &Question) -> Result<(), u16> {
    let (asker, target) = (question.asker(), question.target);
    world.session_of(asker).ok_or(CANT_FIND_INVITER)?;
    let (declarer, _) = mastered_by(world, asker)?;
    let (defender, _) = mastered_by(world, target).map_err(|_| TARGET_PERMISSION_DENIED)?;
    may_fight(world, declarer, defender)?;
    let declared = question.petition.war.as_ref();
    let terms = declared.expect("it was asked about a war").terms.clone();
    let stake = u64::from(terms.stake);
    let has_stake = |uid| player(world, uid).character.gold >= stake;
    if !has_stake(target) {
        return Err(NOT_ENOUGH_GOLD);
    }
    if !has_stake(asker) {
        return Err(CANT_LAY_DOWN_STAKE);
    }
    for side in [(asker, declarer), (target, defender)] {
        lay_down(world, side, stake);
    }
    start(world, [declarer, defender], &terms);
    Ok(())
}

fn lay_down(world: &mut World, (uid, number): (u32, u32), stake: u64) {
    if stake == 0 {
        return;
    }
    let master = world.player_mut(uid).expect("it has the gold");
    master.character.gold -= stake;
    tell_gold(world, uid, 0);
    world.log_gold_of_guild(STAKE, (uid, number), stake);
}

/// The two guilds are at war from now on, and their members hear it.
fn start(world: &mut World, guilds: [u32; 2], terms: &GuildWarTerms) {
    let war = War {
        guilds,
        points: [0; 2],
        goal: terms.goal,
        prize: 2 * terms.stake,
        ends: terms.seconds().map(|lasts| unix_now() + u64::from(lasts)),
        given_up: None,
    };
    let first = guilds.map(|number| !is_at_war(world, number));
    let id = world.next_number("guild_war");
    world.state_mut::<Guilds>().wars.insert(id, war.clone());
    for (number, first) in guilds.into_iter().zip(first) {
        if first {
            tell_peace(world, number);
        }
    }
    for number in guilds {
        let war = shown(world, id, &war, number);
        tell(world, number, GuildUpdate::WarBegan { war });
    }
}

fn not_declared(code: u16) -> Packet {
    Packet::GuildWarStartAck(GuildWarStartAck::of(Err(code)))
}
