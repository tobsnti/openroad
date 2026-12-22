//! What skill points buy: a mastery's next level (0x70A2) and a skill
//! (0x70A1), by the rules of the original server as the re-team read them in
//! its GameServer [V original server] (studio decision 0025 E4, E5).

use packets::agent::ingame::{CharacterPointsUpdate, MasteryLearnResponse, SkillLearnResponse};
use packets::Packet;
use sro_textdata::skilldata::SkillDataRow;

use crate::progress;
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{Phase, Reason, SessionId, World};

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

/// Who may learn a skill (skilldata column 47): the user's player models are
/// all Chinese (26 of 26, country 0), and a skill of both races is 3.
const CHINESE: u8 = 0;
const BOTH_RACES: u8 = 3;

/// The most all masteries of a Chinese character may add up to
/// [V original server]. The user's data has only Chinese player models (26 of
/// 26, country 0), so the European cap (240, and twice the level) is not here.
const MASTERY_TOTAL: u32 = 330;

/// 0x70A2: one more level for a mastery of the character's. It must not pass
/// the character's level nor the total, and it costs leveldata column 2 of the
/// new level [F aegiscore, 076c63663]. On success the client hears its SP left
/// (0x304E 2), then `01` with the mastery and its new level, and then its
/// values (0x303D), which the weapon's mastery changes; a refusal sends no
/// values [V original server]. The original
/// client asks for one level (7 of 7) [V capture, peer original client]; a
/// request for more is refused unread, because the original raises one level
/// for it and takes the SP of all [V original server].
pub(crate) fn raise_mastery(
    world: &mut World,
    session: SessionId,
    packet: Packet,
) -> Result<(), Reason> {
    let Packet::MasteryLearnRequest(request) = packet else {
        unreachable!("0x70A2 decodes to MasteryLearnRequest");
    };
    let Some(Phase::Game { uid, .. }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    if request.amount != 1 {
        return Err(Reason::NotHandled);
    }
    let c = &world
        .player(uid)
        .expect("a character in the game has a player")
        .character;
    let id = request.mastery_id;
    let total: u32 = c.masteries.iter().map(|(_, level)| u32::from(*level)).sum();
    let raised = match c.masteries.iter().find(|(m, _)| *m == id) {
        None => Err(NO_SUCH_MASTERY),
        Some(_) if total + 1 > MASTERY_TOTAL => Err(ABOVE_THE_TOTAL),
        Some((_, level)) if *level >= c.level => Err(ABOVE_THE_LEVEL),
        Some((_, level)) => {
            let next = level + 1;
            match world.refdata().levels().mastery_sp_cost(next) {
                Some(cost) if cost <= c.skill_points => Ok((next, cost)),
                _ => Err(SP_SHORT_FOR_MASTERY),
            }
        }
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
            world.send(session, Packet::CharacterPointsUpdate(sp));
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
        let c = &world.player(uid).expect("still in the game").character;
        let values = progress::values(c, world.refdata());
        world.send(session, Packet::CharacterStatsUpdate(values));
    }
    Ok(())
}

/// 0x70A1: a skill, or the next level of one the character knows, which then
/// replaces it ([`check`]). On success the client hears its SP left (0x304E
/// 2), then `01` with the skill.
pub(crate) fn learn_skill(
    world: &mut World,
    session: SessionId,
    packet: Packet,
) -> Result<(), Reason> {
    let Packet::SkillLearnRequest(request) = packet else {
        unreachable!("0x70A1 decodes to SkillLearnRequest");
    };
    let Some(Phase::Game { uid, .. }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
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
    world.send(session, Packet::SkillLearnResponse(answer));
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
    if ![CHINESE, BOTH_RACES].contains(&row.race()) {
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
