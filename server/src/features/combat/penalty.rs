//! What it costs a character that a monster, a foe of its job or an enemy in a guild war
//! kills it: EXP, and at worst a level [F OpenVSRO, e404152d5]. To a monster it was 3,235
//! EXP at level 17 (3 of 3), at levels 1 and 2 nothing (4 of 4) [V capture, peer vSRO].
//! What it may lose from its bag is in `features/loot`.
//!
//! This is not in `features/progress`, where a character rises: that one uses
//! the party and by way of it the fight, and the uses must not go round in a
//! circle (ADR 0016).

use std::collections::BTreeMap;

use packets::agent::ingame::{CharacterDied, ReceiveExperience};
use packets::Packet;
use sro_textdata::leveldata::LevelData;

use super::target;
use crate::registrar::Registrar;
use crate::values;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Lost>();
    r.on_leave(|world, uid| {
        world.state_mut::<Lost>().0.remove(&uid);
    });
}

/// The EXP that its death took from each of the dead, by uid.
#[derive(Default)]
struct Lost(BTreeMap<u32, u64>);

/// Up to this level a death by a monster or in a guild war costs nothing.
pub(crate) const SPARED_LEVEL: u8 = 10;

/// What a monster takes from a character of `level`: the EXP of 100 monsters of that level,
/// at least 1 and at most 2 % of what the level takes.
fn to_monster(levels: &LevelData, level: u8) -> Option<u64> {
    share(levels, level, 100, 0.02)
}

/// What an enemy in a guild war takes: a fifth of that.
fn to_enemy(levels: &LevelData, level: u8) -> Option<u64> {
    share(levels, level, 20, 0.004)
}

fn share(levels: &LevelData, level: u8, monsters: u64, most: f32) -> Option<u64> {
    let (need, mob_exp) = (levels.max_exp(level)?, levels.mob_exp(level)?);
    let most = (need as f64 * f64::from(most)) as u64;
    let loss = (monsters * u64::from(mob_exp)).max(1).min(most);
    (level > SPARED_LEVEL && loss > 0).then_some(loss)
}

/// The level and the EXP of a character of `level` with `exp` EXP after a `loss`. With less
/// than that it falls a level, and the rest comes off that one's EXP.
fn after(levels: &LevelData, loss: u64, level: u8, exp: u64) -> (u8, u64) {
    if let Some(exp) = exp.checked_sub(loss) {
        return (level, exp);
    }
    let exp = exp + levels.max_exp(level - 1).unwrap_or(0);
    (level - 1, exp.saturating_sub(loss))
}

/// Character `uid`, which `by` killed, loses EXP for the `cause` that 0x3011 names: to a
/// monster [`to_monster`], in a guild war [`to_enemy`], to a foe of its job that of 6
/// monsters of the lower level of the two, and in free battle none [F OpenVSRO, e404152d5]. Its client is sent the loss as a
/// negative gain from itself (0x3056), and after a fall the new values (0x303D).
pub(super) fn lose(world: &mut World, uid: u32, by: u32, cause: u8) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let (session, before, exp) = (player.session, player.character.level, player.character.exp);
    let levels = world.refdata().levels();
    let loss = match cause {
        CharacterDied::MONSTER => to_monster(levels, before),
        CharacterDied::GUILD_WAR => to_enemy(levels, before),
        CharacterDied::JOB => {
            let lower = target::level(world, by).min(before);
            levels.mob_exp(lower).map(|exp| 6 * u64::from(exp))
        }
        _ => None,
    };
    let Some(loss) = loss else {
        return;
    };
    let (level, exp) = after(levels, loss, before, exp);
    let c = &mut world.player_mut(uid).expect("looked up above").character;
    (c.level, c.exp) = (level, exp);
    world.state_mut::<Lost>().0.insert(uid, loss);
    let lost = ReceiveExperience {
        exp_origin: uid,
        experience: -(loss as i64),
        sp_exp: 0,
        flags: 0,
        cumulated: None,
        accumulated: None,
        stat_points: None,
    };
    world.send(session, Packet::ReceiveExperience(lost));
    if level < before {
        values::tell(world, uid);
    }
}

/// `percent` of the EXP that its death took from `uid`, rounded up. The original halves
/// that for a murderer [F OpenVSRO, e404152d5], which nobody is here yet.
pub(super) fn part(world: &World, uid: u32, percent: u32) -> u32 {
    let lost = world.state::<Lost>().0.get(&uid).copied().unwrap_or(0);
    let part = (lost * u64::from(percent)).div_ceil(100);
    u32::try_from(part).unwrap_or(u32::MAX)
}

/// `uid` stood up where it died, and gets `exp` EXP back.
pub(super) fn settle(world: &mut World, uid: u32, exp: u32) {
    world.state_mut::<Lost>().0.remove(&uid);
    if exp > 0 {
        world.regained(uid, exp);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// At level 17 a monster takes 2 % of 161,798; with less than that the
    /// character falls to level 16. At level 60 it takes 100 times a monster's
    /// EXP, which is less than 2 %, and at level 10 nothing. An enemy in a guild war
    /// takes 0.4 % and 20 times.
    #[test]
    fn a_death_costs_exp_and_at_worst_a_level() {
        let rows = ["10\t23500\t1\t0\t0\t235", "16\t127840\t1\t0\t0\t376"];
        let more = ["17\t161798\t1\t0\t0\t400", "60\t23760997\t1\t0\t0\t2863"];
        let levels = LevelData::parse(&[rows, more].concat().join("\r\n")).unwrap();
        assert_eq!(to_monster(&levels, 17), Some(3_235));
        assert_eq!(to_monster(&levels, 60), Some(286_300));
        assert_eq!(to_monster(&levels, 10), None);
        let to_enemy = [17, 60, 10].map(|level| to_enemy(&levels, level));
        assert_eq!(to_enemy, [Some(647), Some(57_260), None]);
        assert_eq!(after(&levels, 3_235, 17, 3_235), (17, 0));
        assert_eq!(after(&levels, 3_235, 17, 35), (16, 124_640));
    }
}
