//! What a character's EXP buys: levels, and the values that follow from them.
//!
//! A character rises a level when its EXP reaches what the user's leveldata
//! asks of its level, the table the client reckons with too, and the rest
//! carries over. Each level brings STR and INT +1 and three free stat points
//! (2 of 2 level-ups) [V capture, peer vSRO]. The original stops at level 110
//! [V original server]; there this server gives no more EXP, so the client
//! never counts a level the server did not grant [S].
//!
//! A gain within a level, or across one level, is one 0x3056, as on vSRO. A
//! gain across several levels goes out as one 0x3056 per level, each ending in
//! its level-up, because whether the client follows several crossings in one
//! frame is [U]. On a level-up the vSRO server rebuilds the values in 14 steps
//! and fills HP and MP to a maximum on the way; this server sends the end state
//! once (studio decision 0025 E1).

use packets::agent::ingame::{
    CharacterPointsUpdate, CharacterStatsUpdate, EntityBarsUpdate, EntityLevelUp,
    IncreaseIntRequest, IncreaseIntResponse, IncreaseStrRequest, IncreaseStrResponse,
    ReceiveExperience, BARS_FLAG_HP, BARS_FLAG_MP, BARS_SOURCE_LEVEL_UP,
};
use packets::Packet;
use sro_textdata::leveldata::{max_hp_or_mp, LevelData};

use crate::refdata::RefData;
use crate::registrar::{Phases, Registrar};
use crate::store::Character;
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(raise_strength, Phases::GAME);
    r.handle(raise_intellect, Phases::GAME);
}

/// The highest level: the original's 0x3056 builder compares the level with
/// 110 [V original server].
pub const MAX_LEVEL: u8 = 110;

/// Free stat points a level brings (0 to 3 at both captured level-ups)
/// [V capture, peer vSRO].
const STAT_POINTS_PER_LEVEL: u16 = 3;

/// SP-EXP per skill point (0x304E 2 followed exactly the 68 of 147 EXP frames
/// that took the SP-EXP past a multiple of 400) [V capture, peer vSRO].
const SP_EXP_PER_POINT: u32 = 400;

/// The original server's answer to a stat point when none is free (decision
/// 0005) [V original handler].
const NO_STAT_POINT: u16 = 0x7406;

/// A gain worked out: the EXP of each 0x3056 and whether it ends in a level-up,
/// and the level and EXP the character has afterwards.
#[derive(Debug, PartialEq)]
struct Rise {
    frames: Vec<(u32, bool)>,
    level: u8,
    exp: u64,
}

fn rise(levels: &LevelData, level: u8, exp: u64, gain: u32) -> Rise {
    let (mut level, mut exp, mut left) = (level, exp, gain);
    let mut frames = Vec::new();
    while level < MAX_LEVEL {
        let Some(need) = levels.max_exp(level) else {
            break;
        };
        let Ok(missing) = u32::try_from(need.saturating_sub(exp)) else {
            break;
        };
        if left < missing {
            break;
        }
        frames.push((missing, true));
        (level, exp, left) = (level + 1, 0, left - missing);
    }
    if level >= MAX_LEVEL {
        left = 0;
    }
    match frames.last_mut() {
        Some((amount, _)) => *amount += left,
        None => frames.push((left, false)),
    }
    Rise {
        frames,
        level,
        exp: exp + u64::from(left),
    }
}

/// Player `uid` gains `exp` EXP and `sp_exp` SP-EXP from `origin`. Its client
/// is sent the 0x3056 frames of the module. A frame that ends in a level-up
/// carries the free stat points, which the client takes as its own count
/// [V original handler], and is followed by 0x3054 to every client that knows
/// the character. A new skill point follows as 0x304E 2. A level-up ends with
/// the new values (0x303D) and HP and MP filled (0x3057). Whether the character
/// rose a level; `None` for no such player.
pub fn gain(world: &mut World, uid: u32, origin: u32, exp: u32, sp_exp: u32) -> Option<bool> {
    let player = world.player(uid)?;
    let (session, level, had, mut free) = (
        player.session,
        player.character.level,
        player.character.exp,
        player.character.stat_points,
    );
    let rise = rise(world.refdata().levels(), level, had, exp);
    let risen = u16::from(rise.level - level);
    let c = &mut world.player_mut(uid)?.character;
    (c.level, c.exp) = (rise.level, rise.exp);
    c.max_level = c.max_level.max(c.level);
    c.strength += risen;
    c.intellect += risen;
    c.stat_points += STAT_POINTS_PER_LEVEL * risen;
    if risen > 0 {
        (c.hp, c.mp) = maxima(c);
    }
    let sp_exp_now = c.skill_exp + sp_exp;
    let points = sp_exp_now / SP_EXP_PER_POINT;
    c.skill_exp = sp_exp_now % SP_EXP_PER_POINT;
    c.skill_points += points;
    let (skill_points, (hp, mp)) = (c.skill_points, (c.hp, c.mp));
    let values = values(&world.player(uid)?.character, world.refdata());
    let observers = world.observers(uid);
    for (at, (amount, level_up)) in rise.frames.into_iter().enumerate() {
        if level_up {
            free += STAT_POINTS_PER_LEVEL;
        }
        let gained = ReceiveExperience {
            exp_origin: origin,
            experience: i64::from(amount),
            sp_exp: if at == 0 { u64::from(sp_exp) } else { 0 },
            flags: 0,
            cumulated: None,
            accumulated: None,
            stat_points: level_up.then_some(free),
        };
        world.send(session, Packet::ReceiveExperience(gained));
        if level_up {
            let shown = EntityLevelUp { unique_id: uid };
            world.broadcast(&observers, Packet::EntityLevelUp(shown));
        }
    }
    if points > 0 {
        let sp = CharacterPointsUpdate::Sp {
            amount: skill_points,
            display: 0,
        };
        world.send(session, Packet::CharacterPointsUpdate(sp));
    }
    if risen > 0 {
        world.send(session, Packet::CharacterStatsUpdate(values));
        let filled = EntityBarsUpdate {
            unique_id: uid,
            source: BARS_SOURCE_LEVEL_UP,
            flag: BARS_FLAG_HP | BARS_FLAG_MP,
            hp: Some(hp),
            mp: Some(mp),
            unknown16: None,
            bad_status: None,
            bad_status_levels: Vec::new(),
        };
        world.send(session, Packet::EntityBarsUpdate(filled));
    }
    Some(risen > 0)
}

/// The bench's grant (admin `grant-exp`): `exp` for player `uid` the way a kill
/// gives it (decision 0025 E13), without SP-EXP. The character itself is the
/// origin, as in the death penalty, where the vSRO server names the dying
/// character (3 of 3) [V capture, peer vSRO]. Whether it rose a level, and its
/// level; `None` for no such player.
pub fn grant(world: &mut World, uid: u32, exp: u32) -> Option<(bool, u8)> {
    let risen = gain(world, uid, uid, exp, 0)?;
    Some((risen, world.player(uid)?.character.level))
}

/// 0x7050, a free stat point on STR ([`spend_point`]).
fn raise_strength(
    world: &mut World,
    session: SessionId,
    _: IncreaseStrRequest,
) -> Result<(), Reason> {
    let answer = match spend_point(world, session, |c| &mut c.strength)? {
        true => IncreaseStrResponse::Success,
        false => IncreaseStrResponse::Failure(NO_STAT_POINT),
    };
    world.send(session, Packet::IncreaseStrResponse(answer));
    Ok(())
}

/// 0x7051, a free stat point on INT ([`spend_point`]).
fn raise_intellect(
    world: &mut World,
    session: SessionId,
    _: IncreaseIntRequest,
) -> Result<(), Reason> {
    let answer = match spend_point(world, session, |c| &mut c.intellect)? {
        true => IncreaseIntResponse::Success,
        false => IncreaseIntResponse::Failure(NO_STAT_POINT),
    };
    world.send(session, Packet::IncreaseIntResponse(answer));
    Ok(())
}

/// Puts a free stat point on `stat`, if there is one. The vSRO server sends
/// the new values (0x303D) and then a bare `01`, 15 and 21 ms later (2 of 2,
/// both STR) [V capture, peer vSRO]. HP and MP stay where they are; only their
/// maximum grows. Without a free point the answer is `02` with 0x7406.
fn spend_point(
    world: &mut World,
    session: SessionId,
    stat: fn(&mut Character) -> &mut u16,
) -> Result<bool, Reason> {
    let uid = world.uid(session)?;
    let c = &mut world
        .player_mut(uid)
        .expect("a character in the game has a player")
        .character;
    if c.stat_points == 0 {
        return Ok(false);
    }
    c.stat_points -= 1;
    *stat(c) += 1;
    let c = &world.player(uid).expect("still in the game").character;
    let values = values(c, world.refdata());
    world.send(session, Packet::CharacterStatsUpdate(values));
    Ok(true)
}

/// The character's maximum HP and MP ([`max_hp_or_mp`]).
pub(crate) fn maxima(c: &Character) -> (u32, u32) {
    let max = |stat| max_hp_or_mp(c.level, stat);
    (max(c.strength), max(c.intellect))
}

/// The character's values (0x303D), which the vSRO server sends after the
/// entry (388 frames) [V capture, peer vSRO]; without them the original client
/// shows its HP and MP as 0/0. Attack, defence, hit and parry come from its
/// level, stats, masteries and items ([`crate::values`]).
pub(crate) fn values(c: &Character, refdata: &RefData) -> CharacterStatsUpdate {
    let (max_hp, max_mp) = maxima(c);
    let stats = (c.strength, c.intellect);
    let v = crate::values::of(c.level, stats, &c.masteries, &c.equipment, refdata);
    CharacterStatsUpdate {
        phys_attack_min: v.phy_attack.0 as u32,
        phys_attack_max: v.phy_attack.1 as u32,
        mag_attack_min: v.mag_attack.0,
        mag_attack_max: v.mag_attack.1,
        phys_defense: v.phy_defense,
        mag_defense: v.mag_defense,
        hit_rate: v.hit,
        parry_rate: v.parry,
        max_hp,
        max_mp,
        strength: c.strength,
        intelligence: c.intellect,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user's rows for levels 1, 2 and 109 (`leveldata.txt:1-2,109`).
    fn levels() -> LevelData {
        LevelData::parse("1\t118\t1\r\n2\t470\t1\r\n109\t3000000000\t1\r\n").unwrap()
    }

    /// The captured level-up (`packet_dump/0x3056.log`, 2026-08-12): at level
    /// 1 with 115 EXP, 23 more is one frame that ends in the level-up, and 20
    /// carry over.
    #[test]
    fn a_gain_across_one_level_is_one_frame() {
        let rise = rise(&levels(), 1, 115, 23);
        assert_eq!(
            rise,
            Rise {
                frames: vec![(23, true)],
                level: 2,
                exp: 20
            }
        );
        assert_eq!(super::rise(&levels(), 1, 0, 23).frames, [(23, false)]);
    }

    #[test]
    fn a_gain_across_two_levels_is_a_frame_per_level() {
        let rise = rise(&levels(), 1, 100, 18 + 470 + 5);
        assert_eq!(
            rise,
            Rise {
                frames: vec![(18, true), (475, true)],
                level: 3,
                exp: 5
            }
        );
    }

    /// At level 110 a gain brings no EXP; reaching it drops the rest.
    #[test]
    fn the_last_level_takes_no_more_exp() {
        let at_the_top = rise(&levels(), MAX_LEVEL, 0, 1000);
        assert_eq!(
            at_the_top,
            Rise {
                frames: vec![(0, false)],
                level: MAX_LEVEL,
                exp: 0
            }
        );
        let reaching = rise(&levels(), 109, 0, 3_000_000_100);
        assert_eq!(reaching.frames, [(3_000_000_000, true)]);
        assert_eq!((reaching.level, reaching.exp), (MAX_LEVEL, 0));
    }
}
