//! What skill points buy: a mastery's next level (0x70A2) and a skill
//! (0x70A1), by the rules of the original server as the re-team read them in
//! its GameServer [V original server] (studio decision 0025 E4, E5).

use packets::agent::ingame::{
    CharacterPointsUpdate, MasteryLearnRequest, MasteryLearnResponse, SkillLearnRequest,
    SkillLearnResponse,
};
use packets::Packet;
use sro_textdata::skilldata::SkillDataRow;

use crate::refdata::{RefData, EUROPE};
use crate::registrar::{Phases, Registrar};
use crate::store::Character;
use crate::values;
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(raise_mastery, Phases::GAME);
    r.handle(learn_skill, Phases::GAME);
}

/// The original's refusals of a mastery level [V original server].
const NO_SUCH_MASTERY: u16 = 0x3801;
const SP_SHORT_FOR_MASTERY: u16 = 0x3802;
const ABOVE_THE_LEVEL: u16 = 0x3804;
const ABOVE_THE_TOTAL: u16 = 0x3805;

/// The original's refusals of a skill [V original server].
const MASTERY_MISSING: u16 = 0x3401;
const MASTERY_TOO_LOW: u16 = 0x3402;
const STR_SHORT: u16 = 0x3403;
const INT_SHORT: u16 = 0x3404;
const OTHER_RACE: u16 = 0x3405;
const LEVEL_OUT_OF_TURN: u16 = 0x3406;
const PREREQUISITE_MISSING: u16 = 0x3407;
const NO_SUCH_SKILL: u16 = 0x3409;
const SP_SHORT_FOR_SKILL: u16 = 0x340A;
const LEARNED_ALREADY: u16 = 0x340C;

/// What a skill of both races says where the others say the country of whom they are for
/// (skilldata column 47).
const BOTH_RACES: u8 = 3;

/// The most all masteries of a character of `country` may add up to at `level`
/// [V original server].
fn mastery_total(country: Option<u8>, level: u8) -> u32 {
    if country == Some(EUROPE) {
        240.min(2 * u32::from(level))
    } else {
        330
    }
}

/// 0x70A2: one more level for a mastery of the character's. It must not pass
/// the character's level nor the total, and it costs leveldata column 2 of the
/// level it has; the first level is free [F OpenVSRO, e404152d5:
/// `CGCharSkillBlock::RaiseMastery`]. On success the client hears its SP left
/// if it paid any (0x304E 2), then `01` with the mastery and its new level, and
/// then its values (0x303D), which the weapon's mastery changes; a refusal
/// sends no values [V original server]. The original client asks for one level
/// (7 of 7) [V capture, peer original client]; a request for more is refused
/// unread, because the original raises one level for it and takes the SP of all
/// [V original server].
fn raise_mastery(
    world: &mut World,
    session: SessionId,
    request: MasteryLearnRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if request.amount != 1 {
        return Err(Reason::NotHandled);
    }
    let c = &world
        .player(uid)
        .expect("a character in the game has a player")
        .character;
    let id = request.mastery_id;
    let total: u32 = c.masteries.iter().map(|(_, level)| u32::from(*level)).sum();
    let most = mastery_total(world.refdata().country(c.ref_id), c.level);
    let raised = match c.masteries.iter().find(|(m, _)| *m == id) {
        None => Err(NO_SUCH_MASTERY),
        Some(_) if total >= most => Err(ABOVE_THE_TOTAL),
        Some((_, level)) if *level >= c.level => Err(ABOVE_THE_LEVEL),
        Some((_, level)) => match world.refdata().levels().mastery_sp_cost(*level) {
            Some(cost) if cost <= c.skill_points => Ok((level + 1, cost)),
            _ => Err(SP_SHORT_FOR_MASTERY),
        },
    };
    let answer = match raised {
        Ok((new_level, cost)) => {
            let c = &mut world
                .player_mut(uid)
                .expect("a character in the game has a player")
                .character;
            c.skill_points -= cost;
            if let Some(mastery) = c.masteries.iter_mut().find(|(m, _)| *m == id) {
                mastery.1 = new_level;
            }
            let sp = CharacterPointsUpdate::Sp {
                amount: c.skill_points,
                display: 0,
            };
            if cost > 0 {
                world.send(session, Packet::CharacterPointsUpdate(sp));
            }
            MasteryLearnResponse::Success {
                mastery_id: id,
                new_level,
            }
        }
        Err(code) => MasteryLearnResponse::Failure(code),
    };
    let ok = matches!(answer, MasteryLearnResponse::Success { .. });
    world.send(session, Packet::MasteryLearnResponse(answer));
    if ok {
        values::tell(world, uid);
    }
    Ok(())
}

/// 0x70A1: a skill, or the next level of one the character knows, which then
/// replaces it ([`check`]). On success the client hears its SP left (0x304E
/// 2), then `01` with the skill, and then its values (0x303D), which a passive skill
/// changes [F OpenVSRO, e404152d5].
fn learn_skill(
    world: &mut World,
    session: SessionId,
    request: SkillLearnRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let id = request.ref_skill_id;
    let c = &world
        .player(uid)
        .expect("a character in the game has a player")
        .character;
    let learned = match world.refdata().skill(id) {
        Some(row) => check(c, row, world.refdata()),
        None => Err(NO_SUCH_SKILL),
    };
    let answer = match learned {
        Ok((cost, replaced)) => {
            let c = &mut world
                .player_mut(uid)
                .expect("a character in the game has a player")
                .character;
            c.skill_points -= cost;
            c.skills.retain(|s| Some(*s) != replaced);
            c.skills.push(id);
            let sp = CharacterPointsUpdate::Sp {
                amount: c.skill_points,
                display: 0,
            };
            world.send(session, Packet::CharacterPointsUpdate(sp));
            SkillLearnResponse::Success { ref_skill_id: id }
        }
        Err(code) => SkillLearnResponse::Failure(code),
    };
    let ok = matches!(answer, SkillLearnResponse::Success { .. });
    world.send(session, Packet::SkillLearnResponse(answer));
    if ok {
        values::tell(world, uid);
    }
    Ok(())
}

/// Whether character `c` may learn skill `row`: what it costs and the skill of
/// the same group it replaces, or the original's refusal. The original checks the mastery and
/// its level, STR, INT, the race, that the level follows the known one, the
/// prerequisite skills and the SP, in this order [V original server]; the
/// second mastery column is empty in the user's data. The first level of a
/// skill already known is 0x340C, where the original disconnects the client;
/// this server only refuses, because a double click or a late answer should
/// not cost the session (decision 0025 E5).
fn check(c: &Character, row: &SkillDataRow, refdata: &RefData) -> Result<(u32, Option<u32>), u16> {
    // The character's skill of a group and its level, if it knows one.
    let known = |group: i32| {
        c.skills
            .iter()
            .filter_map(|s| Some((*s, refdata.skill(*s)?)))
            .find(|(_, row)| row.group_id() == group)
            .map(|(s, row)| (s, row.basic_level()))
    };
    if let Some((mastery, level)) = row.mastery_req() {
        match c.masteries.iter().find(|(m, _)| *m == mastery) {
            None => return Err(MASTERY_MISSING),
            Some((_, at)) if u32::from(*at) < level => return Err(MASTERY_TOO_LOW),
            Some(_) => {}
        }
    }
    let (strength, intellect) = row.stat_reqs();
    if u32::from(c.strength) < strength {
        return Err(STR_SHORT);
    }
    if u32::from(c.intellect) < intellect {
        return Err(INT_SHORT);
    }
    if row.race() != BOTH_RACES && Some(row.race()) != refdata.country(c.ref_id) {
        return Err(OTHER_RACE);
    }
    let rung = known(row.group_id());
    if row.basic_level() > 1 && rung.map(|(_, level)| level + 1) != Some(row.basic_level()) {
        return Err(LEVEL_OUT_OF_TURN);
    }
    let met = |(group, level): (i32, u8)| known(group).is_some_and(|(_, at)| at >= level);
    if !row.skill_prereqs().all(met) {
        return Err(PREREQUISITE_MISSING);
    }
    if c.skill_points < row.sp_cost() {
        return Err(SP_SHORT_FOR_SKILL);
    }
    match rung {
        Some(_) if row.basic_level() == 1 => Err(LEARNED_ALREADY),
        rung => Ok((row.sp_cost(), rung.map(|(id, _)| id))),
    }
}
